//! One session, two runs at once. While a run holds a session's provider work, every other entry
//! for that session (a turn, a Retry, Builder work, compaction) is refused at once with the busy
//! refusal and calls nothing on the owner, and the first run then completes as if alone.
//!
//! The owner runs each model-bound command as its own task and keeps no reservation of its own,
//! so this admission is the only thing that keeps two such commands for one session apart.

mod common;

use common::Recorded;
use serde_json::{json, Value as J};
use std::sync::{Arc, Mutex};
use sylvia_agent::provider_turn::TurnFailure;
use sylvia_agent::session_loop::campaign::{
    BuilderPersist, CampaignSessionLoop, LoopHooks, NarrationStream, RetryNarrator, RetryRequest,
};
use sylvia_agent::session_loop::{
    SessionEvents, SessionFailure, SessionProvider, SessionProviderError, SessionProviderInput,
    SessionRunRequest,
};
use sylvia_domain::authority::RetryNarrationInput;
use sylvia_provider::BoxFuture;
use tokio::sync::oneshot;

const BUSY: &str = "Agent session already has active provider work";
const SESSION: &str = "session-x";

/// The first run's provider: it says when it has started, then holds the session until it is
/// released, and ends normally.
struct Holding {
    started: Mutex<Option<oneshot::Sender<()>>>,
    release: Mutex<Option<oneshot::Receiver<()>>>,
}

impl SessionProvider for Holding {
    fn run<'a>(
        &'a self,
        _input: SessionProviderInput,
        _events: &'a mut dyn SessionEvents,
    ) -> BoxFuture<'a, Result<(), SessionProviderError>> {
        let started = self.started.lock().unwrap().take().expect("the first run starts once");
        let release = self.release.lock().unwrap().take().expect("the first run starts once");
        Box::pin(async move {
            started.send(()).unwrap();
            release.await.unwrap();
            Ok(())
        })
    }
}

/// A provider and narrator a refused run never reaches.
struct Unreached;

impl SessionProvider for Unreached {
    fn run<'a>(
        &'a self,
        _input: SessionProviderInput,
        _events: &'a mut dyn SessionEvents,
    ) -> BoxFuture<'a, Result<(), SessionProviderError>> {
        panic!("a refused run never reaches its provider")
    }
}

impl RetryNarrator for Unreached {
    fn narrate<'a>(
        &'a self,
        _input: RetryNarrationInput,
        _stream: &'a mut dyn NarrationStream,
    ) -> BoxFuture<'a, Result<(), SessionFailure>> {
        panic!("a refused Retry never reaches its narrator")
    }
}

fn refusal<T: std::fmt::Debug>(outcome: Result<T, SessionFailure>) -> String {
    match outcome {
        Err(SessionFailure::Turn(TurnFailure::Coded(error))) => error.message,
        other => panic!("the second run must be refused, not {other:?}"),
    }
}

/// The session as the owner answers it, and the compaction's two evidence messages.
fn owner_calls() -> Vec<J> {
    let session = json!({
        "session": {"session_id": SESSION, "campaign_id": "campaign-x", "role": "dm"},
        "messages": [],
    });
    let append = |sequence: i64, message_id: &str, content: J| {
        json!({
            "name": "append_agent_message",
            "args": [SESSION, message_id, "evidence", content],
            "result": {
                "session_id": SESSION, "sequence": sequence, "message_id": message_id,
                "kind": "evidence", "content": content,
            },
        })
    };
    vec![
        json!({"name": "session_context", "args": [SESSION], "result": session}),
        json!({"name": "agent_session_work", "args": [SESSION], "result": session}),
        append(
            1,
            "compact-request-compact-1",
            json!({"kind": "context_compaction_requested", "attempt_id": "compact-1"}),
        ),
        append(
            2,
            "compact-terminal-compact-1",
            json!({"kind": "context_compaction_terminal", "attempt_id": "compact-1", "status": "completed"}),
        ),
    ]
}

#[tokio::test]
async fn a_second_run_for_a_busy_session_is_refused_and_the_first_completes() {
    let owner = Arc::new(Recorded::from_reads(owner_calls()));
    let session_loop = Arc::new(CampaignSessionLoop::new(owner.clone(), LoopHooks::default()));
    let (started_tx, started_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    let holding: Arc<dyn SessionProvider> =
        Arc::new(Holding { started: Mutex::new(Some(started_tx)), release: Mutex::new(Some(release_rx)) });
    let first = tokio::spawn({
        let session_loop = Arc::clone(&session_loop);
        async move { session_loop.run_compaction(SESSION, "compact-1", holding).await }
    });
    started_rx.await.expect("the first run reaches its provider");

    let unreached: Arc<dyn SessionProvider> = Arc::new(Unreached);
    let request = || SessionRunRequest::new(SESSION, "turn-2", "attempt-2", "message-2", "Look around");
    assert_eq!(refusal(session_loop.run(request(), Arc::clone(&unreached)).await), BUSY);
    let retry = RetryRequest {
        retry_id: "retry-2".into(),
        interruption_id: Some("interruption-1".into()),
        narrator: Arc::new(Unreached),
        provider_factory: None,
        cancel: Arc::new(|| {}),
        control: None,
    };
    assert_eq!(refusal(session_loop.retry(SESSION, retry).await), BUSY);
    let persist: BuilderPersist =
        Box::new(|| -> BoxFuture<'static, _> { panic!("a refused Builder run persists nothing") });
    assert_eq!(refusal(session_loop.run_builder(request(), Arc::clone(&unreached), persist).await), BUSY);
    assert_eq!(refusal(session_loop.run_compaction(SESSION, "compact-2", unreached).await), BUSY);
    assert!(session_loop.assert_idle(SESSION).is_err(), "the first run still holds the session");

    release_tx.send(()).unwrap();
    first.await.unwrap().expect("the first run completes normally");
    session_loop.assert_idle(SESSION).expect("nothing is held afterwards");
    owner.check("a_second_run_for_a_busy_session_is_refused_and_the_first_completes");
}
