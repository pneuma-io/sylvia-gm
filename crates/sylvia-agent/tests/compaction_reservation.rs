//! `/compact` after a failed role read (#496; differences.md row 60): the session's reservation is
//! released, so the next compaction, run, Builder run and settings change are not refused as busy.
//! Python read the role before its `try` and left the session busy until the owner restarted.

mod common;

use common::Recorded;
use serde_json::{json, Value as J};
use std::sync::Arc;
use sylvia_agent::provider_turn::TurnFailure;
use sylvia_agent::session_loop::campaign::{CampaignSessionLoop, LoopHooks};
use sylvia_agent::session_loop::{
    SessionEvents, SessionFailure, SessionProvider, SessionProviderError, SessionProviderInput,
    SessionRunRequest,
};
use sylvia_provider::BoxFuture;

const BUSY: &str = "Agent session already has active provider work";

/// A provider no run reaches: each owner read before it fails.
struct Unreached;

impl SessionProvider for Unreached {
    fn run<'a>(
        &'a self,
        _input: SessionProviderInput,
        _events: &'a mut dyn SessionEvents,
    ) -> BoxFuture<'a, Result<(), SessionProviderError>> {
        panic!("the owner's read fails before the provider runs")
    }
}

/// An owner read that fails as a transient storage error does.
fn failed_read(name: &str) -> J {
    json!({
        "name": name,
        "args": ["session-x"],
        "raised": {"class": "CommandRejected", "code": "internal_error", "message": "database is locked"},
    })
}

/// The refusal's message, which must be the owner's own and never the busy refusal.
fn message<T: std::fmt::Debug>(outcome: Result<T, SessionFailure>) -> String {
    match outcome {
        Err(SessionFailure::Turn(TurnFailure::Coded(error))) => error.message,
        other => panic!("the run must end with the owner's refusal, not {other:?}"),
    }
}

#[tokio::test]
async fn a_failed_role_read_releases_the_session() {
    let owner = Arc::new(Recorded::from_reads(vec![
        failed_read("session_context"),
        failed_read("session_context"),
        failed_read("agent_session_work"),
        failed_read("builder_session_work"),
    ]));
    let session_loop = CampaignSessionLoop::new(owner.clone(), LoopHooks::default());
    let provider: Arc<dyn SessionProvider> = Arc::new(Unreached);

    let first = session_loop.run_compaction("session-x", "compact-1", Arc::clone(&provider)).await;
    assert_eq!(message(first), "database is locked");
    session_loop.assert_idle("session-x").expect("settings can change after the failed read");

    let again = session_loop.run_compaction("session-x", "compact-2", Arc::clone(&provider)).await;
    assert_eq!(message(again), "database is locked", "the next compaction reads the owner again");

    let request = || SessionRunRequest::new("session-x", "turn-1", "attempt-1", "message-1", "Look around");
    let run = message(session_loop.run(request(), Arc::clone(&provider)).await);
    assert_ne!(run, BUSY);
    let persist = Box::new(|| -> BoxFuture<'static, _> { panic!("a refused Builder run persists nothing") });
    let builder = message(session_loop.run_builder(request(), provider, persist).await);
    assert_ne!(builder, BUSY);

    session_loop.assert_idle("session-x").expect("nothing is held afterwards");
    owner.check("a_failed_role_read_releases_the_session");
}
