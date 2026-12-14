//! The Python test-suite audit: the session-loop calls Python's own tests make, replayed through
//! Rust's `CampaignSessionLoop`.
//!
//! Regenerate with `tests/vectors/generate_test_turn_vectors.py`, naming the Python test files:
//! `trace_session_loops.py` numbers every `CampaignSessionLoop` a passing test builds and records,
//! in `tests/vectors/audit/<file>.loops.json.gz`, each call made on it (`run`, `run_builder`,
//! `run_compaction`, `retry`, Stop, steering, the live reads), every call the loop made on its
//! owner, its lifecycle hooks, the `uuid4` values its mechanics drew and, for each run, the
//! provider's timeline: the events it yielded, the rejection the loop wrote back to an action,
//! what it did to its control (cancel, progress, steering), the loop calls made from inside it
//! (a Stop from the provider, a progress read while it waits) and how it ended.
//!
//! Rust's loop is built over an owner answering the recorded calls in order ([`Recorded`]); each
//! recorded call is made again, with a provider that plays its timeline back. Rust must make
//! Python's owner calls with Python's arguments, call the hooks as Python did, write back the
//! same rejections, close the provider where Python's loop closed it, and answer every call as
//! Python's did (or refuse with its class, code and message). Timing durations are compared
//! as 0 ms, as the recording fixes them.
//!
//! A loop call Python made from another thread while a run was outside its provider (a test that
//! pauses the loop itself, through a Python seam), or a `cancel` the owner invoked outside its own
//! calls, cannot be placed in Rust's run; such a case is listed as not replayable, and its
//! situation needs its own evidence. So is a case whose provider yields an event Rust's types
//! cannot hold (a TALK without text, an action without a command): Python's loop refuses those
//! with a `TypeError`, and Rust's `ProviderEvent` rules them out when the provider builds them.

mod common;

use common::replay;
use common::{canonical_event_json, opt, recorded_command, session_message, Recorded};
use serde_json::{json, Value as J};
use std::collections::VecDeque;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex, Weak};
use sylvia_agent::provider_turn::TurnFailure;
use sylvia_agent::session_loop::campaign::{
    BuilderPersist, CampaignSessionLoop, LifecycleFinished, LifecycleStarted, LoopHooks, NarrationStream,
    ProviderFactory, RetryNarrator, RetryRequest,
};
use sylvia_agent::session_loop::{
    ProviderActionFeedback, ProviderControl, ProviderEvent, SessionEvents, SessionFailure, SessionInputKind,
    SessionProvider, SessionProviderError, SessionProviderInput, SessionRunRequest,
};
use sylvia_base::testing::assert_same_json;
use sylvia_base::CodedError;
use sylvia_domain::authority::{NarrationInterruption, ProseChannel, RetryNarrationInput};
use sylvia_provider::error::{ErrorKind, ProviderError};
use sylvia_provider::BoxFuture;

/// Python's value without the tracer's `__class__` markers, enums already their values.
fn unclassed(value: &J) -> J {
    common::unmarked(value)
}

fn interruption_json(value: &NarrationInterruption) -> J {
    json!({
        "campaign_id": value.campaign_id, "interruption_id": value.interruption_id, "turn_id": value.turn_id,
        "last_action_id": value.last_action_id, "failed_attempt_id": value.failed_attempt_id,
        "retryable": value.retryable, "resolving_retry_id": value.resolving_retry_id,
        "resolved_sequence": value.resolved_sequence,
    })
}

fn message_json(message: &sylvia_domain::session::SessionMessage) -> J {
    json!({
        "session_id": message.session_id(), "sequence": message.sequence(), "message_id": message.message_id(),
        "kind": message.kind().as_str(), "content": message.content(), "canonical_sequence": message.canonical_sequence(),
    })
}

/// The refusal a call ended with, as Python's `{class, message, code}`.
fn failure_json(error: &SessionFailure) -> J {
    match error {
        SessionFailure::Turn(TurnFailure::Coded(error)) => json!({
            "class": error.error_type.unwrap_or("CommandRejected"), "message": error.message, "code": error.code,
        }),
        SessionFailure::Turn(TurnFailure::Provider(error)) => json!({
            "class": error.kind.class_name(), "message": error.message, "code": null,
        }),
        SessionFailure::AgentLoop { message, .. } => {
            json!({"class": "AgentLoopError", "message": message, "code": null})
        }
    }
}

fn coded_json(error: &CodedError) -> J {
    json!({"class": error.error_type.unwrap_or("CommandRejected"), "message": error.message, "code": error.code})
}

/// Python's raised value as the replay compares it: class and message, and the code where the
/// class carries one.
fn expected_raise(row: &J) -> J {
    let raised = &row["raised"];
    // An exception without a code (Python's `KeyError`, `TypeError`) is an internal error to the
    // owner; Rust's refusal carries that code with Python's class.
    let code = if raised["code"].is_null()
        && raised["class"] != "ProviderError"
        && !provider_class(&raised["class"])
    {
        J::from("internal_error")
    } else {
        raised["code"].clone()
    };
    json!({"class": raised["class"], "message": raised["message"], "code": code})
}

/// Whether `class` is one of the provider's own error classes (they carry no code).
fn provider_class(class: &J) -> bool {
    class.as_str().is_some_and(|class| ErrorKind::ALL.into_iter().any(|kind| kind.class_name() == class))
}

/// What a provider (or narrator) ended with, rebuilt in its class.
fn provider_failure(row: &J) -> SessionProviderError {
    let class = row["class"].as_str().unwrap();
    let message = row["message"].as_str().unwrap();
    let fields = &row["fields"];
    // `raise error from loop_error`: the loop records the cause's reason in its terminal.
    let cause = row["cause_reason"].as_str().map(str::to_owned);
    if let Some(kind) = ErrorKind::ALL.into_iter().find(|kind| kind.class_name() == class) {
        let mut error = ProviderError::new(kind, message);
        error.retry_after = fields["retry_after"].as_f64();
        return SessionProviderError {
            error: SessionFailure::Turn(TurnFailure::Provider(error)),
            loop_reason: cause,
        };
    }
    if class == "AgentLoopError" {
        let reason = fields["reason"].as_str().unwrap_or_default().to_owned();
        return SessionProviderError::agent_loop(reason, message);
    }
    let code = row["code"].as_str().unwrap_or("internal_error");
    let error = CodedError::new(code, message).with_error_type(leak(class));
    SessionProviderError { error: SessionFailure::Turn(TurnFailure::Coded(error)), loop_reason: cause }
}

/// A recorded class name as the `&'static str` [`CodedError`] carries.
fn leak(class: &str) -> &'static str {
    Box::leak(class.to_owned().into_boxed_str())
}

/// A recorded `ProviderEvent`.
fn provider_event(value: &J) -> ProviderEvent {
    let text = || value["text"].as_str().unwrap_or_default().to_owned();
    match value["kind"].as_str().unwrap() {
        "private_reasoning" => {
            ProviderEvent::PrivateReasoning { text: text(), response_id: opt(&value["response_id"]) }
        }
        "private_continuation" => ProviderEvent::PrivateContinuation {
            text: text(),
            response_id: value["response_id"].as_str().unwrap().to_owned(),
        },
        "safe_think" => ProviderEvent::SafeThink { text: text() },
        "talk" => ProviderEvent::Talk {
            text: text(),
            response_blocks: value["response_blocks"]
                .as_array()
                .map(|blocks| blocks.iter().map(|block| block.as_object().unwrap().clone()).collect()),
            response_id: opt(&value["response_id"]),
        },
        "action" => ProviderEvent::Action {
            command: recorded_command(&value["action_command"]),
            feedback: (!value["action_feedback"].is_null()).then(ProviderActionFeedback::new),
        },
        "evidence" => ProviderEvent::Evidence {
            message_id: value["message_id"].as_str().unwrap().to_owned(),
            payload: value["evidence"].as_object().unwrap().clone(),
        },
        "prose_complete" => ProviderEvent::ProseComplete,
        other => panic!("no provider event kind {other}"),
    }
}

/// The timeline rows a provider (or narrator) plays back, shared by every provider of one call.
type Timeline = Arc<Mutex<VecDeque<J>>>;

const TIMELINE: &[&str] = &[
    "provider_call",
    "provider_event",
    "provider_feedback",
    "provider_return",
    "provider_raise",
    "provider_closed",
    "control",
    "narrator_call",
    "narrator_emit",
    "persist",
    "provider_callback",
];

fn next_row(timeline: &Timeline, name: &str) -> J {
    timeline
        .lock()
        .unwrap()
        .pop_front()
        .unwrap_or_else(|| panic!("{name}: Rust's run went past Python's timeline"))
}

fn peek(timeline: &Timeline) -> Option<J> {
    timeline.lock().unwrap().front().cloned()
}

/// Plays one call's provider timeline back to Rust's loop.
struct Player {
    name: String,
    timeline: Timeline,
    probes: Probes,
}

impl Player {
    /// Apply the provider's own operations and probes that come next, then answer the next row
    /// of another kind.
    async fn step(&self, control: &ProviderControl) -> J {
        loop {
            let row = next_row(&self.timeline, &self.name);
            match row["event"].as_str().unwrap() {
                // An operation another one made inside itself is logged just before it; Rust's
                // outer operation makes the inner one again.
                "control" if nested_control(&row, peek(&self.timeline).as_ref()) => {}
                "control" => apply_control(&self.name, control, &row).await,
                "loop_start" => self.probes.run(&self.name, &row, &self.timeline).await,
                _ => return row,
            }
        }
    }
}

/// `row` is an operation the next control row made inside itself:
/// - the progress update of a `set_status_hint`: `update("compacting" if text else "working")`,
///   one argument;
/// - the `take_steering` of a `wait_for_steering` that found steering (the same result).
fn nested_control(row: &J, next: Option<&J>) -> bool {
    let Some(next) = next else { return false };
    if next["event"] != "control" || next["target"] != "ProviderControl" {
        return false;
    }
    match (row["target"].as_str(), row["op"].as_str(), next["op"].as_str()) {
        (Some("AttemptProgress"), Some("update"), Some("set_status_hint")) => {
            let hinted = next["args"][0].as_str().is_some_and(|text| !text.is_empty());
            row["args"].as_array().map(Vec::len) == Some(1)
                && row["args"][0] == if hinted { "compacting" } else { "working" }
        }
        (Some("ProviderControl"), Some("take_steering"), Some("wait_for_steering")) => {
            row["result"] == next["result"]
        }
        _ => false,
    }
}

async fn apply_control(name: &str, control: &ProviderControl, row: &J) {
    let args = &row["args"];
    let text = |index: usize| args[index].as_str().map(str::to_owned);
    match (row["target"].as_str().unwrap(), row["op"].as_str().unwrap()) {
        ("ProviderControl", "cancel") => {
            control.cancel().map(|_| ()).unwrap_or_else(|error| panic!("{name}: {error:?}"))
        }
        ("ProviderControl", "set_status_hint") => control.set_status_hint(text(0).as_deref()).unwrap(),
        ("ProviderControl", "take_steering") => {
            let taken = control.take_steering().await;
            assert_same_json(&json!(taken), &unclassed(&row["result"]), format!("{name}: take_steering"));
        }
        ("ProviderControl", "wait_for_steering") => {
            let timeout = args[0]
                .as_f64()
                .or_else(|| row["kwargs"]["timeout"].as_f64())
                .map(std::time::Duration::from_secs_f64);
            let taken = control.wait_for_steering(timeout).await;
            assert_same_json(&json!(taken), &unclassed(&row["result"]), format!("{name}: wait_for_steering"));
        }
        ("ProviderControl", "take_steering_or_close") => {
            let taken = control.take_steering_or_close().await;
            assert_same_json(
                &json!(taken),
                &unclassed(&row["result"]),
                format!("{name}: take_steering_or_close"),
            );
        }
        ("AttemptProgress", "update") => {
            let tool = row["kwargs"]["tool"].as_str().or_else(|| args[1].as_str());
            let _ = control.progress.update(args[0].as_str().unwrap(), tool);
        }
        ("AttemptProgress", "observe") => control.progress.observe(),
        ("AttemptProgress", "expect_correction") => control.progress.expect_correction(),
        (target, op) => panic!("{name}: no control operation {target}.{op}"),
    }
}

/// The calls a provider made on the loop while it ran (a Stop, a progress read).
#[derive(Clone)]
struct Probes {
    session_loop: Weak<CampaignSessionLoop>,
    owner: Arc<Recorded>,
}

impl Probes {
    async fn run(&self, name: &str, start: &J, timeline: &Timeline) {
        assert!(start["probe"].as_bool().unwrap(), "{name}: a top-level call inside a run");
        let session_loop = self.session_loop.upgrade().expect("the loop runs");
        let outer = self.owner.actor.lock().unwrap().replace(start["call"].clone());
        let found = call(&session_loop, &self.owner, start, None).await;
        *self.owner.actor.lock().unwrap() = outer;
        // What the probe did to the run's control (a Stop cancels it): Rust's probe did the same
        // itself. Recordings name the call that made each operation (`by`), which can land after
        // more of the run (the provider's return on its own thread); older ones logged them
        // right after the probe's start.
        let mut rows = timeline.lock().unwrap();
        let end = rows.iter().position(|row| row["event"] == "loop_end" && row["call"] == start["call"]);
        let mut at = 0;
        while at < end.unwrap_or(rows.len()).min(rows.len()) {
            if rows[at]["event"] == "control" && rows[at]["by"] == start["call"] {
                rows.remove(at);
            } else {
                at += 1;
            }
        }
        while rows.front().is_some_and(|row| row["event"] == "control" && row.get("by").is_none()) {
            rows.pop_front();
        }
        // The probe ends where Python's did: perhaps after more of the run, or after the run.
        let position = rows
            .iter()
            .position(|row| row["event"] == "loop_end" && row["call"] == start["call"])
            .unwrap_or_else(|| panic!("{name}: the probe's end"));
        let end = rows.remove(position).unwrap();
        drop(rows);
        assert_same_json(&found, &expected(start, &end), format!("{name}: probe {}", start["method"]));
    }
}

/// `activity_progress` with its wall-clock durations as the recordings hold them. `elapsed_ms`
/// and `quiet_ms` are real time, so on a busy machine a probe can read a millisecond or more where
/// the recording has 0. Each must be a whole, non-negative number of milliseconds with the quiet
/// time inside the elapsed time; their values are not compared.
fn durations_as_recorded(mut progress: sylvia_base::JsonMap) -> sylvia_base::JsonMap {
    let read = |key: &str| {
        progress
            .get(key)
            .and_then(J::as_i64)
            .unwrap_or_else(|| panic!("activity_progress has no whole {key}"))
    };
    let (elapsed, quiet) = (read("elapsed_ms"), read("quiet_ms"));
    assert!(0 <= quiet && quiet <= elapsed, "activity_progress: quiet_ms {quiet}, elapsed_ms {elapsed}");
    for key in ["elapsed_ms", "quiet_ms"] {
        progress.insert(key.into(), J::from(0));
    }
    progress
}

#[test]
fn activity_durations_are_checked_not_compared() {
    let progress = |elapsed: i64, quiet: i64| {
        json!({"phase": "provider", "elapsed_ms": elapsed, "quiet_ms": quiet, "revision": 2})
            .as_object()
            .unwrap()
            .clone()
    };
    let recorded = progress(0, 0);
    assert_eq!(durations_as_recorded(progress(0, 0)), recorded);
    assert_eq!(durations_as_recorded(progress(1, 0)), recorded, "a busy machine's millisecond");
    assert_eq!(durations_as_recorded(progress(250, 250)), recorded);
    for (elapsed, quiet) in [(0, 1), (-1, -1)] {
        let refused = std::panic::catch_unwind(|| durations_as_recorded(progress(elapsed, quiet)));
        assert!(refused.is_err(), "elapsed {elapsed} ms, quiet {quiet} ms");
    }
}

/// A run's provider: answers `run` with its timeline.
struct ReplayProvider(Player);

impl SessionProvider for ReplayProvider {
    fn run<'a>(
        &'a self,
        input: SessionProviderInput,
        events: &'a mut dyn SessionEvents,
    ) -> BoxFuture<'a, Result<(), SessionProviderError>> {
        Box::pin(async move {
            let player = &self.0;
            let name = &player.name;
            let call = player.step(&input.control).await;
            assert_eq!(call["event"], "provider_call", "{name}: the provider's call");
            assert_eq!(
                J::from(input.basis_message_id.clone()),
                call["basis_message_id"],
                "{name}: the basis"
            );
            assert_eq!(
                J::from(input.recovery_kind.clone()),
                call["recovery_kind"],
                "{name}: the recovery kind"
            );
            let history: Vec<&str> =
                input.history.messages.iter().map(|message| message.message_id()).collect();
            assert_eq!(json!(history), call["history"], "{name}: the provider's history");
            loop {
                let row = player.step(&input.control).await;
                match row["event"].as_str().unwrap() {
                    "provider_event" => {
                        let event = provider_event(&row["value"]);
                        let action = matches!(event, ProviderEvent::Action { .. });
                        let feedback = match &event {
                            ProviderEvent::Action { feedback, .. } => feedback.clone(),
                            _ => None,
                        };
                        if let Err(error) = events.emit(event).await {
                            // Python's loop closed the stream here.
                            let next = next_row(&player.timeline, name);
                            assert_eq!(
                                next["event"], "provider_closed",
                                "{name}: Rust's loop stopped the provider ({:?}) where Python's took the next event",
                                error.error
                            );
                            return Err(error);
                        }
                        // Python's provider read the action's channel when the loop resumed it
                        // (an action without one reads none).
                        if action
                            && peek(&player.timeline).is_some_and(|next| next["event"] == "provider_feedback")
                        {
                            let written = next_row(&player.timeline, name);
                            let rejection =
                                feedback.map(|feedback| json!(feedback.rejection())).unwrap_or(J::Null);
                            assert_same_json(
                                &rejection,
                                &unclassed(&written["rejection"]),
                                format!("{name}: the rejection written back"),
                            );
                        }
                    }
                    "provider_callback" => input_callback(name, &input, &row).await,
                    "provider_feedback" => panic!("{name}: a rejection after a non-action event"),
                    "provider_return" => return Ok(()),
                    "provider_raise" => return Err(provider_failure(&row)),
                    "provider_closed" => {
                        panic!("{name}: Python's loop closed the provider before Rust's did")
                    }
                    other => panic!("{name}: an unexpected {other} in the provider's timeline"),
                }
            }
        })
    }
}

/// One call the provider made on its input's callbacks, made again through Rust's.
async fn input_callback(name: &str, input: &SessionProviderInput, row: &J) {
    let arguments = &row["arguments"];
    let text = |index: usize| arguments[index].as_str().unwrap().to_owned();
    let callback = row["name"].as_str().unwrap();
    let found: Result<J, J> = match callback {
        // The test replaced the mechanics method behind it: Python's answer, as recorded.
        _ if row["replaced"] == json!(true) => match row.get("raised") {
            Some(raised) => {
                Err(json!({"class": raised["class"], "message": raised["message"], "code": raised["code"]}))
            }
            None if callback == "catalog_supplier" => Ok(json!(row["result"]
                .as_array()
                .unwrap()
                .iter()
                .map(|tool| tool["name"].clone())
                .collect::<Vec<_>>())),
            None => Ok(unclassed(&row["result"])),
        },
        "catalog_supplier" => (input
            .catalog_supplier
            .as_ref()
            .expect("Rust's loop installs the callback Python's did"))(text(0))
        .await
        .map(|tools| json!(tools.iter().map(|tool| tool.name.clone()).collect::<Vec<_>>()))
        .map_err(|error| coded_json(&error)),
        "knowledge_searcher" => {
            let sources = arguments[1]
                .as_array()
                .map(|sources| sources.iter().map(|source| source.as_str().unwrap().to_owned()).collect());
            (input.knowledge_searcher.as_ref().expect("Rust's loop installs the callback Python's did"))(
                text(0),
                sources,
                arguments[2].as_i64().unwrap(),
                arguments[3].as_i64().unwrap(),
            )
            .await
            .map(J::Object)
            .map_err(|error| coded_json(&error))
        }
        "reference_reader" => {
            (input.reference_reader.as_ref().expect("Rust's loop installs the callback Python's did"))(
                text(0),
                text(1),
            )
            .await
            .map(J::Object)
            .map_err(|error| coded_json(&error))
        }
        "narrative_writer" => {
            (input.narrative_writer.as_ref().expect("Rust's loop installs the callback Python's did"))(
                arguments[0].as_object().unwrap().clone(),
            )
            .await
            .map(J::Object)
            .map_err(|error| coded_json(&error.into_coded()))
        }
        other => panic!("{name}: no input callback {other}"),
    };
    let expected = match row.get("raised") {
        Some(raised) => {
            Err(json!({"class": raised["class"], "message": raised["message"], "code": raised["code"]}))
        }
        None if callback == "catalog_supplier" => Ok(json!(row["result"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].clone())
            .collect::<Vec<_>>())),
        None => Ok(unclassed(&row["result"])),
    };
    match (found, expected) {
        (Ok(found), Ok(expected)) => {
            assert_same_json(&found, &expected, format!("{name}: {callback}'s answer"))
        }
        (Err(found), Err(expected)) => {
            assert_same_json(&found, &expected, format!("{name}: {callback}'s refusal"))
        }
        (found, expected) => panic!("{name}: {callback}: Rust {found:?}, Python {expected:?}"),
    }
}

/// The spell-exposure entry of `docs/rust-port/ledger/port-differences.md`: the 0.4.1 recording
/// showed a spell-named tool whenever any state string equalled the spell's id. These scenarios'
/// states name a zone after a spell, so their recordings list a tool this loop leaves out.
const NARROWED_EXPOSURE: &[(&str, &str)] = &[
    (
        "tests/test_argument_contracts.py::test_scripted_session_casts_through_the_envelope",
        "dismiss_srd_illumination_spell",
    ),
    (
        "tests/test_argument_contracts.py::test_loader_mode_routes_mechanic_reads_to_the_loader_and_spell_reads_to_the_contract",
        "dismiss_srd_illumination_spell",
    ),
    (
        "tests/test_chatgpt_deferred_tool_list.py::test_chatgpt_session_keeps_one_small_list_and_one_runtime_thread",
        "dismiss_srd_illumination_spell",
    ),
    (
        "tests/test_gm_deferred_tool_list.py::test_deferred_session_fight_summon_restart",
        "dismiss_srd_illumination_spell",
    ),
    (
        "tests/test_gm_fixed_tool_list.py::test_fixed_session_catalog",
        "dismiss_srd_illumination_spell",
    ),
    (
        "tests/test_gm_tool_loader.py::test_loader_session_reads_refuses_and_runs_mechanics",
        "dismiss_srd_illumination_spell",
    ),
    (
        "tests/test_player_boundary_prose.py::test_fight_start_and_cast_narrated_in_prose_are_held_for_the_campaign_file",
        "dismiss_srd_illumination_spell",
    ),
    (
        "tests/test_player_boundary_prose.py::test_loader_holds_fight_start_and_cast_prose_for_the_campaign_file",
        "dismiss_srd_illumination_spell",
    ),
    (
        "tests/test_player_boundary_prose.py::test_prose_at_a_gm_owned_actor_decision_is_still_discarded",
        "dismiss_srd_illumination_spell",
    ),
    (
        "tests/test_player_boundary_prose.py::test_prose_that_never_settles_the_campaign_file_still_ends_the_turn",
        "dismiss_srd_illumination_spell",
    ),
];

/// A scenario's recording without the tool the spell-exposure entry leaves out: every list entry
/// that is that tool (by name, or an object named after it) is removed, wherever it is recorded.
/// The recording must list it, or the entry is stale.
fn without_narrowed_tools(name: &str, case: J) -> J {
    let Some((_, tool)) = NARROWED_EXPOSURE.iter().find(|(scenario, _)| name.starts_with(scenario)) else {
        return case;
    };
    fn strip(value: &mut J, tool: &str, removed: &mut usize) {
        match value {
            J::Array(items) => {
                let before = items.len();
                items.retain(|item| {
                    item.as_str() != Some(tool) && item.get("name").and_then(J::as_str) != Some(tool)
                });
                *removed += before - items.len();
                items.iter_mut().for_each(|item| strip(item, tool, removed));
            }
            J::Object(map) => map.values_mut().for_each(|item| strip(item, tool, removed)),
            _ => {}
        }
    }
    let (mut case, mut removed) = (case, 0);
    strip(&mut case, tool, &mut removed);
    assert!(removed > 0, "{name}: the recording no longer lists {tool}; remove its spell-exposure entry");
    case
}

/// A Retry's narrator: its emissions and ending from the timeline.
struct ReplayNarrator(Player);

impl RetryNarrator for ReplayNarrator {
    fn narrate<'a>(
        &'a self,
        input: RetryNarrationInput,
        stream: &'a mut dyn NarrationStream,
    ) -> BoxFuture<'a, Result<(), SessionFailure>> {
        Box::pin(async move {
            let player = &self.0;
            let name = &player.name;
            let control = ProviderControl::new();
            let call = player.step(&control).await;
            assert_eq!(call["event"], "narrator_call", "{name}: the narrator's call");
            assert_eq!(
                J::from(input.retry_id.as_str()),
                call["input"]["retry_id"],
                "{name}: the Retry input"
            );
            loop {
                let row = player.step(&control).await;
                match row["event"].as_str().unwrap() {
                    "narrator_emit" => {
                        let channel = ProseChannel::parse(row["channel"].as_str().unwrap()).unwrap();
                        let blocks = row["response_blocks"].as_array().map(|blocks| {
                            blocks.iter().map(|block| block.as_object().unwrap().clone()).collect()
                        });
                        stream
                            .emit(channel, row["token"].as_str().unwrap(), blocks)
                            .await
                            .map_err(|error| SessionFailure::Turn(TurnFailure::Coded(error)))?;
                    }
                    "provider_return" => return Ok(()),
                    "provider_raise" => return Err(provider_failure(&row).error),
                    other => panic!("{name}: an unexpected {other} in the narrator's timeline"),
                }
            }
        })
    }
}

/// A recorded `SessionRunRequest`.
fn run_request(value: &J) -> SessionRunRequest {
    let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
    let mut request = SessionRunRequest::new(
        text("session_id"),
        text("turn_id"),
        text("attempt_id"),
        text("message_id"),
        text("user_text"),
    );
    request.ooc_text = opt(&value["ooc_text"]);
    if let Some(kind) = value["input_kind"].as_str() {
        request.input_kind = SessionInputKind::parse(kind).unwrap();
    }
    request.player_action_id = opt(&value["player_action_id"]);
    request.automatic_response = value["automatic_response"].as_bool().unwrap_or(false);
    request.redirect_interruption_id = opt(&value["redirect_interruption_id"]);
    request.campaign_ending_choice = value["campaign_ending_choice"].as_object().cloned();
    request.builder_question_answers = value["builder_question_answers"]
        .as_array()
        .map(|answers| answers.iter().map(|answer| answer.as_object().unwrap().clone()).collect());
    request
}

/// The provider timeline of one top-level call: its rows up to its `loop_end`, without the
/// owner calls, hooks and identities, which the owner, the hooks and the ids answer.
struct Call {
    start: J,
    timeline: Timeline,
    end: J,
}

/// A positional or keyword argument of a recorded call.
fn argument<'a>(start: &'a J, index: usize, key: &str) -> &'a J {
    let args = &start["args"];
    match args.get(index) {
        Some(value) => value,
        None => &start["kwargs"][key],
    }
}

/// Make one recorded call on Rust's loop and give its answer as Python's plain value (or its
/// refusal as `{"raised": ...}`).
fn call<'a>(
    session_loop: &'a Arc<CampaignSessionLoop>,
    owner: &'a Arc<Recorded>,
    start: &'a J,
    timeline: Option<&'a Timeline>,
) -> BoxFuture<'a, J> {
    Box::pin(async move {
        let name = format!("call {} {}", start["call"], start["method"]);
        let player = || Player {
            name: name.clone(),
            timeline: Arc::clone(timeline.expect("a run's timeline")),
            probes: Probes { session_loop: Arc::downgrade(session_loop), owner: Arc::clone(owner) },
        };
        let text = |index: usize, key: &str| argument(start, index, key).as_str().unwrap().to_owned();
        let raised = |error: &SessionFailure| json!({"raised": failure_json(error)});
        let coded = |error: &CodedError| json!({"raised": coded_json(error)});
        match start["method"].as_str().unwrap() {
            "run" => {
                let provider: Arc<dyn SessionProvider> = Arc::new(ReplayProvider(player()));
                match session_loop.run(run_request(&start["args"][0]), provider).await {
                    Ok(result) => json!({"result": {
                        "canonical": result.canonical.iter().map(canonical_event_json).collect::<Vec<_>>(),
                        "receipts": result.receipts.len(),
                        "interruption": result.interruption.as_ref().map(interruption_json),
                    }}),
                    Err(error) => raised(&error),
                }
            }
            "run_builder" => {
                let provider: Arc<dyn SessionProvider> = Arc::new(ReplayProvider(player()));
                let persist_timeline = Arc::clone(timeline.unwrap());
                let persist_name = name.clone();
                let persist: BuilderPersist = Box::new(move || {
                    Box::pin(async move {
                        let row = next_row(&persist_timeline, &persist_name);
                        assert_eq!(row["event"], "persist", "{persist_name}: persist");
                        if let Some(raised) = row.get("raised") {
                            return Err(CodedError::new(
                                raised["code"].as_str().unwrap_or("internal_error"),
                                raised["message"].as_str().unwrap(),
                            )
                            .with_error_type(leak(raised["class"].as_str().unwrap())));
                        }
                        Ok(row["result"]
                            .as_array()
                            .map(|messages| messages.iter().map(session_message).collect()))
                    })
                });
                match session_loop.run_builder(run_request(&start["args"][0]), provider, persist).await {
                    Ok(messages) => json!({"result": messages.iter().map(message_json).collect::<Vec<_>>()}),
                    Err(error) => raised(&error),
                }
            }
            "run_compaction" => {
                let provider: Arc<dyn SessionProvider> = Arc::new(ReplayProvider(player()));
                match session_loop
                    .run_compaction(&text(0, "session_id"), &text(1, "attempt_id"), provider)
                    .await
                {
                    Ok(()) => json!({"result": null}),
                    Err(error) => raised(&error),
                }
            }
            "retry" => {
                let kwargs = &start["kwargs"];
                let control =
                    kwargs["has_control"].as_bool().unwrap().then(|| Arc::new(ProviderControl::new()));
                let cancel: Arc<dyn Fn() + Send + Sync> =
                    match (&control, kwargs["cancel_is_control"].as_bool().unwrap()) {
                        (Some(control), true) => {
                            let control = Arc::clone(control);
                            Arc::new(move || {
                                let _ = control.cancel();
                            })
                        }
                        _ => Arc::new(|| {}),
                    };
                let factory: Option<ProviderFactory> =
                    kwargs["has_provider_factory"].as_bool().unwrap().then(|| {
                        let timeline = Arc::clone(timeline.unwrap());
                        let name = name.clone();
                        let probes =
                            Probes { session_loop: Arc::downgrade(session_loop), owner: Arc::clone(owner) };
                        let factory: ProviderFactory = Arc::new(move |_turn_id: &str| {
                            Arc::new(ReplayProvider(Player {
                                name: name.clone(),
                                timeline: Arc::clone(&timeline),
                                probes: probes.clone(),
                            })) as Arc<dyn SessionProvider>
                        });
                        factory
                    });
                let request = RetryRequest {
                    retry_id: kwargs["retry_id"].as_str().unwrap().to_owned(),
                    interruption_id: opt(&kwargs["interruption_id"]),
                    narrator: Arc::new(ReplayNarrator(player())),
                    provider_factory: factory,
                    cancel,
                    control,
                };
                match session_loop.retry(&text(0, "session_id"), request).await {
                    Ok(result) => json!({"result": {
                        "canonical": result.canonical.iter().map(canonical_event_json).collect::<Vec<_>>(),
                        "replayed": result.replayed,
                    }}),
                    Err(error) => raised(&error),
                }
            }
            "steer" => match session_loop
                .steer(&text(0, "session_id"), &text(1, "text"), &text(2, "message_id"))
                .await
            {
                Ok(()) => json!({"result": null}),
                Err(error) => coded(&error),
            },
            "stop" | "expire" => {
                let found = if start["method"] == "stop" {
                    session_loop.stop(&text(0, "session_id")).await
                } else {
                    session_loop
                        .expire(&text(0, "session_id"), argument(start, 1, "now").as_f64().unwrap())
                        .await
                };
                match found {
                    Ok(result) => json!({"result": {
                        "interruption": interruption_json(&result.interruption),
                        "cancellation_count": result.cancellation_count,
                    }}),
                    Err(error) => coded(&error),
                }
            }
            "stop_agent_session" => match session_loop.stop_agent_session(&text(0, "session_id")).await {
                Ok(record) => {
                    json!({"result": {"session_id": record.session_id(), "status": record.fields().status.as_str()}})
                }
                Err(error) => coded(&error),
            },
            "disconnect" => match session_loop
                .disconnect(&text(0, "session_id"), argument(start, 1, "now").as_f64().unwrap())
                .await
            {
                Ok(deadline) => json!({"result": deadline}),
                Err(error) => coded(&error),
            },
            "reconnect" => {
                let found = session_loop
                    .reconnect(
                        &text(0, "session_id"),
                        argument(start, 1, "now").as_f64().unwrap(),
                        argument(start, 2, "acknowledged_sequence").as_i64().unwrap(),
                    )
                    .await;
                match found {
                    Ok(replay) => json!({"result": {
                        "canonical": replay.canonical.iter().map(canonical_event_json).collect::<Vec<_>>(),
                        "provisional": replay.provisional.len(),
                        "high_water": replay.high_water,
                    }}),
                    Err(error) => coded(&error),
                }
            }
            "activity_progress" => match session_loop.activity_progress(&text(0, "session_id")).await {
                Ok(progress) => json!({"result": progress.map(durations_as_recorded)}),
                Err(error) => coded(&error),
            },
            "builder_activity" => {
                let attempt = argument(start, 1, "attempt_id").as_str().map(str::to_owned);
                match session_loop.builder_activity(&text(0, "session_id"), attempt.as_deref()).await {
                    Ok(activity) => json!({"result": activity}),
                    Err(error) => coded(&error),
                }
            }
            "assert_idle" => match session_loop.assert_idle(&text(0, "session_id")) {
                Ok(()) => json!({"result": null}),
                Err(error) => coded(&error),
            },
            "context_status_hint" => {
                json!({"result": session_loop.context_status_hint(&text(0, "session_id"))})
            }
            "provisional_session_projection" => {
                json!({"result": session_loop.provisional_session_projection(&text(0, "session_id"))})
            }
            other => panic!("{name}: no loop method {other}"),
        }
    })
}

/// Python's answer to a call in the shape [`call`] gives Rust's.
fn expected(start: &J, end: &J) -> J {
    if end.get("raised").is_some() {
        return json!({"raised": expected_raise(end)});
    }
    let result = unclassed(&end["result"]);
    let shaped = match start["method"].as_str().unwrap() {
        "run" => json!({
            "canonical": result["canonical"], "receipts": result["receipts"].as_array().map_or(0, Vec::len),
            "interruption": result["interruption"],
        }),
        "retry" => json!({"canonical": result["canonical"], "replayed": result["replayed"]}),
        "stop" | "expire" => {
            json!({"interruption": result["interruption"], "cancellation_count": result["cancellation_count"]})
        }
        "stop_agent_session" => json!({"session_id": result["session_id"], "status": result["status"]}),
        "reconnect" => json!({
            "canonical": result["canonical"],
            "provisional": result["provisional"].as_array().map_or(0, Vec::len),
            "high_water": result["high_water"],
        }),
        _ => result,
    };
    json!({"result": shaped})
}

/// The hooks the test gave its loop: each call checked against the next recorded one.
fn hooks(case: &J, rows: Arc<Mutex<VecDeque<J>>>) -> LoopHooks {
    let given: Vec<&str> =
        case["hooks"].as_array().unwrap().iter().map(|hook| hook.as_str().unwrap()).collect();
    let next =
        move |rows: &Mutex<VecDeque<J>>, name: &str, campaign_id: &str, attempt_id: &str| -> Option<J> {
            let row = rows
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| panic!("Rust called {name} more often than Python"));
            assert_eq!(row["name"], name, "the hook called");
            assert_eq!(row["args"], json!([campaign_id, attempt_id]), "{name}'s arguments");
            row.get("raised").cloned()
        };
    let started = |name: &'static str| -> Option<LifecycleStarted> {
        given.contains(&name).then(|| {
            let rows = Arc::clone(&rows);
            let hook: LifecycleStarted = Arc::new(move |campaign_id: &str, attempt_id: &str, _cancel| {
                match next(&rows, name, campaign_id, attempt_id) {
                    Some(raised) => Err(CodedError::new(
                        raised["code"].as_str().unwrap_or("command_rejected"),
                        raised["message"].as_str().unwrap(),
                    )
                    .with_error_type(leak(raised["class"].as_str().unwrap()))),
                    None => Ok(()),
                }
            });
            hook
        })
    };
    let finished = |name: &'static str| -> Option<LifecycleFinished> {
        given.contains(&name).then(|| {
            let rows = Arc::clone(&rows);
            let hook: LifecycleFinished = Arc::new(move |campaign_id: &str, attempt_id: &str| {
                assert!(
                    next(&rows, name, campaign_id, attempt_id).is_none(),
                    "a finished hook never refuses"
                );
            });
            hook
        })
    };
    LoopHooks {
        on_narration_started: started("on_narration_started"),
        on_narration_finished: finished("on_narration_finished"),
        on_provider_work_started: started("on_provider_work_started"),
        on_provider_work_finished: finished("on_provider_work_finished"),
    }
}

/// Whether a recorded event is one Rust's `ProviderEvent` can hold.
fn representable(value: &J) -> bool {
    let text = value["text"].is_string();
    match value["kind"].as_str().unwrap() {
        "private_reasoning" | "safe_think" | "talk" => text,
        "private_continuation" => text && value["response_id"].is_string(),
        "action" => value["action_command"].is_object(),
        "evidence" => value["message_id"].is_string() && value["evidence"].is_object(),
        "prose_complete" => true,
        _ => false,
    }
}

/// The top-level calls of a case, each with its timeline; `None` when a probe ran outside a
/// provider, or the provider yielded an event Rust's types rule out (not replayable).
fn calls(rows: &[J]) -> Option<Vec<Call>> {
    // A `cancel` handle the owner invoked outside its own calls (a timer) cannot be placed.
    if rows.iter().any(|row| row["event"] == "owner_callback") {
        return None;
    }
    if rows.iter().any(|row| row["event"] == "provider_event" && !representable(&row["value"])) {
        return None;
    }
    let mut found = Vec::new();
    let mut index = 0;
    while index < rows.len() {
        let row = &rows[index];
        index += 1;
        if row["event"] != "loop_start" {
            continue;
        }
        assert!(!row["probe"].as_bool().unwrap(), "a probe outside a call");
        let id = row["call"].clone();
        let mut timeline: VecDeque<J> = VecDeque::new();
        let mut end = None;
        while index < rows.len() {
            let inner = &rows[index];
            index += 1;
            match inner["event"].as_str().unwrap() {
                "loop_end" if inner["call"] == id => {
                    end = Some(inner.clone());
                    // A probe that outlived the run ends after it: its end joins the timeline.
                    let probes: Vec<J> = timeline
                        .iter()
                        .filter(|row| row["event"] == "loop_start")
                        .map(|row| row["call"].clone())
                        .collect();
                    for later in &rows[index..] {
                        if later["event"] == "loop_end"
                            && probes.contains(&later["call"])
                            && !timeline
                                .iter()
                                .any(|row| row["event"] == "loop_end" && row["call"] == later["call"])
                        {
                            timeline.push_back(later.clone());
                        }
                    }
                    break;
                }
                "loop_start" => {
                    if !inner["in_provider"].as_bool().unwrap() {
                        return None;
                    }
                    timeline.push_back(inner.clone());
                }
                "loop_end" => timeline.push_back(inner.clone()),
                event if TIMELINE.contains(&event) => timeline.push_back(inner.clone()),
                _ => {}
            }
        }
        found.push(Call {
            start: row.clone(),
            timeline: Arc::new(Mutex::new(timeline)),
            end: end.expect("the call ended"),
        });
    }
    Some(found)
}

/// The loop's owner calls in the order they started. A call that runs the loop's own code
/// (`manual_retry`, which narrates through the loop) is logged when it starts (`deferred`), and
/// its answer and steps when it ends (`loop_call_end`); the two are joined here.
fn owner_calls(rows: &[J]) -> Vec<J> {
    let ends: std::collections::HashMap<String, &J> = rows
        .iter()
        .filter(|row| row["event"] == "loop_call_end")
        .map(|row| (row["deferred"].to_string(), row))
        .collect();
    rows.iter()
        .filter(|row| row["event"] == "loop_call")
        .map(|row| {
            let mut row = row.clone();
            row["event"] = J::from("call");
            if let Some(id) = row.get("deferred").map(J::to_string) {
                let end = ends.get(&id).expect("a deferred call ended");
                for key in ["result", "raised", "inner", "callbacks"] {
                    if let Some(value) = end.get(key) {
                        row[key] = value.clone();
                    }
                }
            }
            row
        })
        .collect()
}

/// One recorded loop, replayed on Rust's loop.
async fn replay_loop(name: &str, case: &J, skipped: &Mutex<Vec<String>>) {
    let rows = case["rows"].as_array().unwrap();
    let Some(calls) = calls(rows) else {
        skipped.lock().unwrap().push(name.to_owned());
        return;
    };
    let owner_rows = owner_calls(rows);
    let owner = Arc::new(Recorded::with_fixed_timing(&owner_rows));
    // Recordings that name each call's caller answer each caller from its own calls.
    let actors = owner_rows.iter().any(|row| row.get("actor").is_some_and(|actor| !actor.is_null()));
    let hook_rows =
        Arc::new(Mutex::new(rows.iter().filter(|row| row["event"] == "loop_hook").cloned().collect()));
    let ids: Arc<Mutex<VecDeque<String>>> = Arc::new(Mutex::new(
        rows.iter()
            .filter(|row| row["event"] == "loop_uuid")
            .map(|row| row["hex"].as_str().unwrap().to_owned())
            .collect(),
    ));
    let draw = Arc::clone(&ids);
    let session_loop = Arc::new(
        CampaignSessionLoop::new(owner.clone(), hooks(case, Arc::clone(&hook_rows))).with_ids(Arc::new(
            move || draw.lock().unwrap().pop_front().expect("Rust drew more uuid4 values than Python"),
        )),
    );
    for recorded in &calls {
        let label = format!("{name}: {}", recorded.start["method"]);
        *owner.actor.lock().unwrap() = recorded.start["call"].as_i64().map(J::from).filter(|_| actors);
        let found = call(&session_loop, &owner, &recorded.start, Some(&recorded.timeline)).await;
        assert_same_json(&found, &expected(&recorded.start, &recorded.end), &label);
        let left: Vec<J> = recorded.timeline.lock().unwrap().iter().cloned().collect();
        assert!(left.is_empty(), "{label}: Rust's run ended before Python's timeline: {left:?}");
    }
    owner.check(name);
    assert!(hook_rows.lock().unwrap().is_empty(), "{name}: Rust called the hooks less often than Python");
    assert!(ids.lock().unwrap().is_empty(), "{name}: Rust drew fewer uuid4 values than Python");
}

#[test]
fn python_test_loops_match_python() {
    // The loops are 0.4.1's, whose catalog lists no `narrate` (D52, D53).
    common::use_041_request_shape();
    let mut failures = Vec::new();
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/audit");
    let mut files: Vec<_> = std::fs::read_dir(&folder)
        .expect("the audit vectors")
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().ends_with(".loops.json.gz"))
        .collect();
    files.sort();
    let only = std::env::var("AUDIT_ONLY").ok();
    let skipped = Mutex::new(Vec::new());
    for file in files {
        let mut text = String::new();
        flate2::read::GzDecoder::new(std::fs::File::open(&file).unwrap()).read_to_string(&mut text).unwrap();
        for case in replay::cases(&text) {
            let name = case["scenario"].as_str().unwrap().to_owned();
            if only.as_deref().is_some_and(|only| !name.contains(only)) {
                continue;
            }
            eprintln!("replaying {name}");
            let case = without_narrowed_tools(&name, case);
            replay::guarded(&name, &mut failures, || replay::block_on(replay_loop(&name, &case, &skipped)));
        }
    }
    let skipped = skipped.into_inner().unwrap();
    if !skipped.is_empty() {
        eprintln!("not replayable (a call from outside the provider while a run was live, an owner timer, or an event Rust's types rule out):");
        for name in &skipped {
            eprintln!("  {name}");
        }
    }
    replay::report(&failures);
}
