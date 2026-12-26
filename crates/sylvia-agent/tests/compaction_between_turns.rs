//! Compaction between turns: it runs while the player reads and types, and the player's next
//! input never waits for it. A new turn cancels it at once, a cancelled compaction saves no
//! checkpoint, and below its line it calls no model at all.

mod common;

use common::Recorded;
use serde_json::{json, Value as J};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use sylvia_agent::provider_turn::TurnFailure;
use sylvia_agent::session_loop::campaign::{CampaignSessionLoop, LoopHooks};
use sylvia_agent::session_loop::{
    SessionEvents, SessionFailure, SessionProvider, SessionProviderError, SessionProviderInput,
    SessionRunRequest,
};
use sylvia_agent::working_context::{compact_ahead_provider, CompactMessages};
use sylvia_base::JsonMap;
use sylvia_provider::error::ProviderResult;
use sylvia_provider::types::{ModelInfo, ProviderResponse};
use sylvia_provider::{BoxFuture, ChunkStream, Provider, ProviderRequest};
use tokio::sync::oneshot;

const SESSION: &str = "session-x";
const BUSY: &str = "Agent session already has active provider work";
/// Long enough for a test that would otherwise hang on a compaction the turn waited for.
const PROMPT: Duration = Duration::from_secs(5);

/// The session as the owner answers it.
fn session() -> J {
    json!({
        "session": {"session_id": SESSION, "campaign_id": "campaign-x", "role": "dm"},
        "messages": [],
    })
}

fn held_session() -> J {
    json!({"name": "agent_session_work", "args": [SESSION], "result": session()})
}

/// The turn's own read of the session, refused as a transient storage error: the turn has been
/// admitted, and its refusal is the owner's, never the busy refusal.
fn refused_turn_read() -> J {
    json!({
        "name": "agent_session_work",
        "args": [SESSION],
        "raised": {"class": "CommandRejected", "code": "internal_error", "message": "database is locked"},
    })
}

fn refusal<T: std::fmt::Debug>(outcome: Result<T, SessionFailure>) -> String {
    match outcome {
        Err(SessionFailure::Turn(TurnFailure::Coded(error))) => error.message,
        other => panic!("the turn must reach the owner's read, not {other:?}"),
    }
}

fn player_turn() -> SessionRunRequest {
    SessionRunRequest::new(SESSION, "turn-2", "attempt-2", "message-2", "I open the door")
}

/// A compaction that never finishes by itself: it says when it has started, then waits.
struct Endless {
    started: Mutex<Option<oneshot::Sender<()>>>,
}

impl SessionProvider for Endless {
    fn run<'a>(
        &'a self,
        _input: SessionProviderInput,
        _events: &'a mut dyn SessionEvents,
    ) -> BoxFuture<'a, Result<(), SessionProviderError>> {
        let started = self.started.lock().unwrap().take().expect("the compaction starts once");
        Box::pin(async move {
            started.send(()).unwrap();
            std::future::pending::<()>().await;
            Ok(())
        })
    }
}

#[tokio::test]
async fn the_players_next_turn_cancels_a_compaction_between_turns_at_once() {
    let owner = Arc::new(Recorded::from_reads(vec![held_session(), refused_turn_read()]));
    let session_loop = Arc::new(CampaignSessionLoop::new(owner.clone(), LoopHooks::default()));
    let (started_tx, started_rx) = oneshot::channel();
    let endless: Arc<dyn SessionProvider> = Arc::new(Endless { started: Mutex::new(Some(started_tx)) });
    let compaction = tokio::spawn({
        let session_loop = Arc::clone(&session_loop);
        async move { session_loop.run_maintenance(SESSION, "ahead-1", endless, None).await }
    });
    started_rx.await.expect("the compaction reaches its provider");
    assert!(session_loop.maintenance_running(SESSION));
    assert_eq!(session_loop.run_state(SESSION), json!("idle"), "the player is never shown it as busy");

    let unreached: Arc<dyn SessionProvider> = Arc::new(Endless { started: Mutex::new(None) });
    let turn = tokio::time::timeout(PROMPT, session_loop.run(player_turn(), unreached))
        .await
        .expect("the turn does not wait for the compaction");
    let message = refusal(turn);
    assert_ne!(message, BUSY);
    assert_eq!(message, "database is locked");

    let ran = compaction.await.unwrap().expect("a cancelled compaction is not a failure");
    assert!(!ran, "the compaction was cancelled, not finished");
    assert!(!session_loop.maintenance_running(SESSION));
    session_loop.assert_idle(SESSION).expect("nothing is held afterwards");
    owner.check("the_players_next_turn_cancels_a_compaction_between_turns_at_once");
}

/// A model with a 32,768-token window that answers the first summary piece, then says when the
/// second has started and never answers it.
struct Pieces {
    model: ModelInfo,
    calls: AtomicUsize,
    second: Mutex<Option<oneshot::Sender<()>>>,
}

impl Pieces {
    fn new(second: Option<oneshot::Sender<()>>) -> Self {
        let mut model = ModelInfo::new("test-model", "Test model", "Test", "test", "api");
        model.context_window = Some(32_768);
        model.max_output_tokens = Some(1_024);
        Self { model, calls: AtomicUsize::new(0), second: Mutex::new(second) }
    }
}

impl Provider for Pieces {
    fn model_info(&self) -> Option<&ModelInfo> {
        Some(&self.model)
    }

    fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst);
        if call == 0 {
            return Box::pin(async {
                Ok(ProviderResponse {
                    content: Some("The party rested at the inn.".into()),
                    ..Default::default()
                })
            });
        }
        let second = self.second.lock().unwrap().take();
        Box::pin(async move {
            second.expect("a second piece is asked for once").send(()).unwrap();
            std::future::pending::<()>().await;
            unreachable!()
        })
    }

    fn generate_stream(&self, _request: ProviderRequest) -> ChunkStream<'_> {
        panic!("compaction asks for whole summaries")
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// A saved conversation of `exchanges` player and GM exchanges, each about 3,000 characters.
fn conversation(exchanges: usize) -> CompactMessages {
    let mut messages: Vec<J> = vec![json!({"role": "system", "content": "You are the GM."})];
    for index in 0..exchanges {
        let words = format!("Exchange {index}: the road winds on past the mill. ").repeat(60);
        messages.push(json!({"role": "user", "content": format!("I walk on. {index}")}));
        messages.push(json!({"role": "assistant", "content": words}));
    }
    let messages: Vec<JsonMap> =
        messages.into_iter().map(|message| message.as_object().cloned().unwrap()).collect();
    Arc::new(move |_input| {
        let messages = messages.clone();
        Box::pin(async move { Ok(messages) })
    })
}

#[tokio::test]
async fn a_cancelled_compaction_between_turns_saves_no_checkpoint() {
    // Only the session reads are answered: a checkpoint append would be an unrecorded call.
    let owner = Arc::new(Recorded::from_reads(vec![held_session(), refused_turn_read()]));
    let session_loop = Arc::new(CampaignSessionLoop::new(owner.clone(), LoopHooks::default()));
    let (second_tx, second_rx) = oneshot::channel();
    let model = Arc::new(Pieces::new(Some(second_tx)));
    let compact = compact_ahead_provider(model.clone(), conversation(24));
    let compaction = tokio::spawn({
        let session_loop = Arc::clone(&session_loop);
        async move { session_loop.run_maintenance(SESSION, "ahead-1", compact, None).await }
    });
    second_rx.await.expect("the history needs a second summary piece");

    let unreached: Arc<dyn SessionProvider> = Arc::new(Endless { started: Mutex::new(None) });
    let turn = tokio::time::timeout(PROMPT, session_loop.run(player_turn(), unreached))
        .await
        .expect("the turn does not wait for the second piece");
    assert_eq!(refusal(turn), "database is locked");

    assert!(!compaction.await.unwrap().expect("a cancelled compaction is not a failure"));
    assert_eq!(model.calls.load(Ordering::SeqCst), 2, "the first piece's note stayed in memory");
    owner.check("a_cancelled_compaction_between_turns_saves_no_checkpoint");
}

#[tokio::test]
async fn below_its_line_a_compaction_between_turns_calls_no_model() {
    let owner = Arc::new(Recorded::from_reads(vec![held_session()]));
    let session_loop = CampaignSessionLoop::new(owner.clone(), LoopHooks::default());
    let model = Arc::new(Pieces::new(None));
    let compact = compact_ahead_provider(model.clone(), conversation(3));
    let ran = session_loop.run_maintenance(SESSION, "ahead-1", compact, None).await.expect("it runs");
    assert!(ran);
    assert_eq!(model.calls.load(Ordering::SeqCst), 0, "a short history is left as it is");
    session_loop.assert_idle(SESSION).expect("nothing is held afterwards");
    owner.check("below_its_line_a_compaction_between_turns_calls_no_model");
}
