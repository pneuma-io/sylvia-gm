//! Compare the GM turn's setup phases and whole turns (T5a-1) with Python, on real turns.
//!
//! Regenerate with `tests/vectors/generate_turn_vectors.py`, which records `ruleless-turn` and
//! `srd-mechanics-turn`:
//! - `turn_setup_vectors.json`: `prepare_turn_recovery`, `restore_saved_turn_progress` and
//!   `resume_exchange_results`, each real call and its variants. Rust starts from the same turn
//!   locals and input, is answered every owner call Python's phase made, and must emit Python's
//!   events and leave Python's locals (or raise its error).
//! - `turn_vectors.json`: `_turn_events` whole, for each real GM turn; and
//!   `actor_decision_vectors.json` (`generate_actor_decision_vectors.py`), the same for turns on
//!   Python's hidden-token Ruleset, with a required transition and isolated participant decisions. Rust is answered every
//!   owner call, `uuid4` value, catalog, callback and provider stream Python's turn met, in
//!   order; it must send Python's provider requests, emit Python's events (an action answered
//!   with the rejection Python's loop wrote back) and end as Python's turn ended.

mod common;

use common::replay::{self, adapter, check_ending, uuids, Callbacks, Loop, Scripted};
use common::{turn_state, Recorded};
use std::sync::Arc;
use sylvia_agent::provider_turn::turn::{
    prepare_turn_recovery, restore_saved_turn_progress, resume_exchange_results,
};
use sylvia_agent::provider_turn::TurnFailure;

#[tokio::test]
async fn turn_setup_matches_python() {
    common::use_041_gm_texts();
    for (index, case) in replay::cases(include_str!("vectors/turn_setup_vectors.json")).iter().enumerate() {
        let phase = case["phase"].as_str().unwrap();
        let name = format!("{index} {phase} ({})", case["variant"].as_str().unwrap_or("recorded"));
        if replay::not_replayed(&name) {
            continue;
        }
        let events = case["events"].as_array().unwrap();
        let owner = Arc::new(
            Recorded::new(events).with_assembly(&case["adapter"], common::model_of(&case["model"]).as_ref()),
        );
        let ids = uuids(events);
        let provider = Arc::new(Scripted::new(&case["model"], events));
        let adapter = adapter(case, &owner, &provider, &ids);
        let mut input = replay::provider_input(&case["input"]);
        let callbacks = Callbacks::install(events, &mut input);
        if !case["input"]["has_reference_reader"].as_bool().unwrap() {
            input.reference_reader = None;
        }
        let mut sink = Loop::new(events);
        sink.departed = owner.departed();
        let mut state = turn_state::load(&case["before"]);
        let outcome = match phase {
            "prepare_turn_recovery" => prepare_turn_recovery(&adapter, &mut state, &input, &mut sink).await,
            "restore_saved_turn_progress" => {
                restore_saved_turn_progress(&mut state, &input).map_err(TurnFailure::Coded)
            }
            "resume_exchange_results" => resume_exchange_results(&mut state).map_err(TurnFailure::Coded),
            other => panic!("{name}: no setup phase {other}"),
        };
        check_ending(&name, outcome, case.get("raised"));
        owner.check(&name);
        assert!(ids.lock().unwrap().is_empty(), "{name}: Rust drew fewer uuid4 values than Python");
        assert!(sink.expected.is_empty(), "{name}: Rust emitted fewer events than Python");
        callbacks.check(&name);
        turn_state::compare(
            &name,
            &turn_state::dump(&state),
            &turn_state::expected_after(&case["before"], &case["after"]),
        );
    }
}

#[tokio::test]
async fn turns_match_python() {
    replay_turns(include_str!("vectors/turn_vectors.json")).await;
}

/// T6b: whole turns with a required transition and isolated participant decisions, traced
/// in-process on Python's hidden-token Ruleset (`generate_actor_decision_vectors.py`).
#[tokio::test]
async fn actor_decision_turns_match_python() {
    replay_turns(include_str!("vectors/actor_decision_vectors.json")).await;
}

/// Each recorded turn replayed through `turn_events`, answered as Python's was.
async fn replay_turns(vectors: &str) {
    common::use_041_gm_texts();
    for (index, case) in replay::cases(vectors).iter().enumerate() {
        let label = case["scenario"].as_str().unwrap_or_else(|| case["turn_id"].as_str().unwrap());
        // `AUDIT_ONLY`: replay only the scenarios whose label contains it (debugging).
        if std::env::var("AUDIT_ONLY").is_ok_and(|only| !label.contains(&only)) {
            continue;
        }
        replay::replay_turn(&format!("{index} turn {label}"), case).await;
    }
}

/// A resumed exchange holds a reply without calls as its draft, never the words written beside a
/// call: those are the GM's own notes, kept in Sylvia's copy but never the response.
#[test]
fn a_resumed_exchange_never_holds_words_beside_calls() {
    use serde_json::json;
    use sylvia_agent::provider_session::tagged::Tagged;
    use sylvia_agent::provider_turn::state::ProviderTurnState;
    let message = |value: serde_json::Value| Tagged::plain(value.as_object().unwrap().clone());
    let beside = json!({"role": "assistant", "content": "Miss, pending action open. Complete it.",
                        "tool_calls": [{"id": "call-1", "type": "function", "function": {
                            "name": "complete_srd_pending_action",
                            "arguments": "{\"pending_action_id\": \"action-1\"}"}}]});
    let refused = json!({"role": "tool", "tool_call_id": "call-1",
                         "content": "{\"status\": \"rejected\", \"code\": \"example\"}"});
    let mut state = ProviderTurnState::default();
    state.locals.resumed_messages = vec![message(beside.clone()), message(refused.clone())];
    resume_exchange_results(&mut state).unwrap();
    assert_eq!(state.locals.buffered_narration, None);
    assert!(!state.obligations.force_campaign_file_update);

    let draft = json!({"role": "assistant", "content": "The wolf's jaws close on air."});
    state = ProviderTurnState::default();
    state.locals.resumed_messages = vec![message(draft), message(beside), message(refused)];
    resume_exchange_results(&mut state).unwrap();
    assert_eq!(state.locals.buffered_narration.as_deref(), Some("The wolf's jaws close on air."));
}
