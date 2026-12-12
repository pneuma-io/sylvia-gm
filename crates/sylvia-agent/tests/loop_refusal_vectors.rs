//! Compare the session loop with Python's when a started hook refuses the admitted work (#537).
//!
//! Regenerate with `tests/vectors/generate_loop_refusal_vectors.py`: Python's
//! `CampaignSessionLoop` over a small owner that keeps one session's messages, with the
//! supervisor's two refusals (an update reserving the owner, `update_in_progress`, and owner
//! shutdown, `command_rejected`) raised by the started hook at each of the four sites: a
//! narration turn, a Retry (with and without a retryable interruption after it), Builder work and
//! compaction. Rust is answered the owner calls Python made, in order, and must make each as
//! Python did. The lifecycle hook calls and the refusal the run ends with, its class, code and
//! message unchanged, must be Python's:
//!
//! - **Narration:** the input and its interrupted terminal are saved; `on_narration_finished`
//!   fires, as Python sets `narration_started` before its hook.
//! - **Retry:** the terminal is saved when the owner has a retryable interruption; finished does
//!   not fire, as Python sets the flag after its hook.
//! - **Builder work:** the input and its interrupted terminal are saved; finished does not fire.
//! - **Compaction:** the `context_compaction_terminal` is still saved, `interrupted`; finished
//!   does not fire.

mod common;

use common::Recorded;
use serde_json::Value as J;
use std::sync::{Arc, Mutex};
use sylvia_agent::provider_turn::TurnFailure;
use sylvia_agent::session_loop::campaign::{
    CampaignSessionLoop, LifecycleFinished, LifecycleStarted, LoopHooks, NarrationStream, RetryNarrator,
    RetryRequest,
};
use sylvia_agent::session_loop::{
    SessionEvents, SessionFailure, SessionProvider, SessionProviderError, SessionProviderInput,
    SessionRunRequest,
};
use sylvia_base::testing::assert_same_json;
use sylvia_base::CodedError;
use sylvia_domain::authority::RetryNarrationInput;
use sylvia_provider::BoxFuture;

/// A provider the refused run never reaches.
struct Unreached;

impl SessionProvider for Unreached {
    fn run<'a>(
        &'a self,
        _input: SessionProviderInput,
        _events: &'a mut dyn SessionEvents,
    ) -> BoxFuture<'a, Result<(), SessionProviderError>> {
        panic!("the started hook refuses before the provider runs")
    }
}

impl RetryNarrator for Unreached {
    fn narrate<'a>(
        &'a self,
        _input: RetryNarrationInput,
        _stream: &'a mut dyn NarrationStream,
    ) -> BoxFuture<'a, Result<(), SessionFailure>> {
        panic!("the started hook refuses before the narrator runs")
    }
}

/// The four lifecycle hooks, logging each call; the started hook named `refusing` refuses.
fn hooks(case: &J, log: &Arc<Mutex<Vec<J>>>) -> LoopHooks {
    let started = |name: &'static str| -> LifecycleStarted {
        let log = Arc::clone(log);
        let refusing = case["refusing_hook"] == name;
        let message = case["refusal_message"].as_str().unwrap().to_owned();
        let code = case["refusal_code"].as_str().unwrap().to_owned();
        Arc::new(move |campaign_id: &str, attempt_id: &str, _cancel| {
            log.lock().unwrap().push(serde_json::json!([name, campaign_id, attempt_id]));
            if refusing {
                return Err(
                    CodedError::new(code.as_str(), message.as_str()).with_error_type("CommandRejected")
                );
            }
            Ok(())
        })
    };
    let finished = |name: &'static str| -> LifecycleFinished {
        let log = Arc::clone(log);
        Arc::new(move |campaign_id: &str, attempt_id: &str| {
            log.lock().unwrap().push(serde_json::json!([name, campaign_id, attempt_id]));
        })
    };
    LoopHooks {
        on_narration_started: Some(started("narration_started")),
        on_narration_finished: Some(finished("narration_finished")),
        on_provider_work_started: Some(started("provider_work_started")),
        on_provider_work_finished: Some(finished("provider_work_finished")),
    }
}

/// Python's `{class, message, code}` for the refusal a run ended with; any other failure is
/// the refusal lost.
fn raised<T: std::fmt::Debug>(name: &str, outcome: Result<T, SessionFailure>) -> J {
    match outcome {
        Err(SessionFailure::Turn(TurnFailure::Coded(error))) => serde_json::json!({
            "class": error.error_type.unwrap_or("CommandRejected"),
            "message": error.message,
            "code": error.code,
        }),
        other => panic!("{name}: the run must end with the hook's refusal, not {other:?}"),
    }
}

#[tokio::test]
async fn refused_starts_match_python() {
    let vectors: J = serde_json::from_str(include_str!("vectors/loop_refusal_vectors.json"))
        .expect("vector file is valid JSON");
    let cases = vectors["cases"].as_array().expect("cases");
    assert_eq!(cases.len(), 10);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let owner = Arc::new(Recorded::with_fixed_timing(case["calls"].as_array().unwrap()));
        let log = Arc::new(Mutex::new(Vec::new()));
        let session_loop = CampaignSessionLoop::new(owner.clone(), hooks(case, &log));
        let request = SessionRunRequest::new("session-1", "turn-1", "attempt-1", "message-1", "Look around");
        let provider: Arc<dyn SessionProvider> = Arc::new(Unreached);
        let found = match case["site"].as_str().unwrap() {
            "narration" => raised(name, session_loop.run(request, provider).await),
            "retry" | "retry_no_interruption" => {
                let retry = RetryRequest {
                    retry_id: "retry-1".into(),
                    interruption_id: Some("interruption-attempt-0".into()),
                    narrator: Arc::new(Unreached),
                    provider_factory: None,
                    cancel: Arc::new(|| {}),
                    control: None,
                };
                raised(name, session_loop.retry("session-1", retry).await)
            }
            "builder" => {
                let persist =
                    Box::new(|| -> BoxFuture<'static, _> { panic!("refused Builder work persists nothing") });
                raised(name, session_loop.run_builder(request, provider, persist).await)
            }
            "compaction" => {
                raised(name, session_loop.run_compaction("session-1", "compact-1", provider).await)
            }
            other => panic!("unknown site {other}"),
        };
        // The calls first: a different call explains a different outcome.
        owner.check(name);
        assert_same_json(&found, &case["raised"], name);
        // The refusal is the hook's own, unchanged.
        assert_eq!(found["code"], case["refusal_code"], "{name}");
        assert_eq!(found["class"], "CommandRejected", "{name}");
        let hook_calls = J::Array(log.lock().unwrap().clone());
        assert_same_json(&hook_calls, &case["hooks"], format!("{name} hooks"));
        // The loop holds nothing for the session afterwards.
        session_loop.assert_idle("session-1").unwrap_or_else(|error| panic!("{name}: {error:?}"));
    }
}

/// A repeat of a failed Retry's identity keeps the first run's terminal, whose timing differs,
/// and ends with its own refusal: the case `retry_update` with that terminal already saved, so
/// its append is not made.
#[tokio::test]
async fn a_repeated_retry_keeps_the_first_terminal() {
    let vectors: J = serde_json::from_str(include_str!("vectors/loop_refusal_vectors.json"))
        .expect("vector file is valid JSON");
    let case =
        vectors["cases"].as_array().unwrap().iter().find(|case| case["name"] == "retry_update").unwrap();
    let mut calls = case["calls"].as_array().unwrap().clone();
    let append = calls
        .iter()
        .position(|call| call["name"] == "append_agent_message" && call["args"][1] == "terminal-retry-1")
        .expect("the first run saves its terminal");
    let mut first = calls.remove(append)["result"].clone();
    first["content"]["activity_timing"]["elapsed_ms"] = 1234.into();
    for call in &mut calls {
        if matches!(call["name"].as_str(), Some("agent_session_work" | "session_context")) {
            call["result"]["messages"].as_array_mut().unwrap().push(first.clone());
        }
    }
    let owner = Arc::new(Recorded::with_fixed_timing(&calls));
    let log = Arc::new(Mutex::new(Vec::new()));
    let session_loop = CampaignSessionLoop::new(owner.clone(), hooks(case, &log));
    let retry = RetryRequest {
        retry_id: "retry-1".into(),
        interruption_id: Some("interruption-attempt-0".into()),
        narrator: Arc::new(Unreached),
        provider_factory: None,
        cancel: Arc::new(|| {}),
        control: None,
    };
    let found = raised("repeat", session_loop.retry("session-1", retry).await);
    owner.check("repeat");
    assert_same_json(&found, &case["raised"], "repeat");
    session_loop.assert_idle("session-1").unwrap();
}
