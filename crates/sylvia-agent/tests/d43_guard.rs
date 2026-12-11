//! Departure D43 (differences row 80) stays narrow. A replay of a trace from an assembly 0.4.2 no
//! longer has may differ from Python only by the named allowances (`common::D43_OWNER_ALLOWANCES`,
//! the request bodies, the unavailable-tool refusal's wording, the ledger's identities and tags).
//! Each departed trace here replays as recorded, then once with one change outside those
//! allowances, which must fail. A ledger trace uses no allowance.

#![allow(dead_code)]

mod common;

use common::replay;
use serde_json::{json, Value as J};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;

/// A legacy-assembly trace (no mode named, a route that shipped the legacy assembly).
const LEGACY: (&str, &str) = (
    "test_alpha_f4_provider_session_adapter",
    "tests/test_alpha_f4_provider_session_adapter.py::test_model_selected_start_combat_resolves_the_already_declared_player_attack turn #0",
);
/// A ledger trace that ran the tool list of each round.
const ROUNDS: (&str, &str) = (
    "test_gm_context_contract",
    "tests/test_gm_context_contract.py::test_first_player_turn_extends_the_opening_request turn #0",
);
/// A ledger trace on a route that shipped the ledger and the `deferred` list.
const LEDGER: (&str, &str) = (
    "test_gm_context_contract",
    "tests/test_gm_context_contract.py::test_changed_tools_strip_older_thinking_on_every_account_enforced_models[same-owner-claude-fable-5-2-route-default] turn #0",
);

fn case((file, scenario): (&str, &str)) -> J {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/vectors/audit/{file}.json.gz"));
    let mut text = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_string(&mut text).unwrap();
    replay::cases(&text).into_iter().find(|case| case["scenario"] == scenario).expect("the recorded case")
}

/// The allowances a replay used, or `None` when it failed.
fn replayed(case: &J) -> Option<BTreeSet<&'static str>> {
    let group = [(case["scenario"].as_str().unwrap().to_owned(), case.clone())];
    std::panic::catch_unwind(|| replay::block_on(replay::replay_turn_group(&group))).ok()
}

fn events(case: &mut J) -> &mut Vec<J> {
    case["events"].as_array_mut().unwrap()
}

/// Changes outside every allowance, each of which a replay must report.
fn outside_the_allowances(case: &J) -> Vec<(&'static str, J)> {
    let mut changes = Vec::new();
    let mut event = case.clone();
    let first = events(&mut event).iter_mut().find(|event| event["event"] == "phase_event").unwrap();
    first["value"]["d43_guard"] = json!(true);
    changes.push(("an emitted event", event));
    let mut call = case.clone();
    let first = events(&mut call).iter_mut().find(|event| event["event"] == "call").unwrap();
    first["args"].as_array_mut().unwrap().push(json!("d43-guard"));
    changes.push(("an owner call's arguments", call));
    let mut uuid = case.clone();
    events(&mut uuid).push(json!({"event": "uuid", "hex": "d43d43d43d43d43d43d43d43d43d43d4"}));
    changes.push(("the identities drawn", uuid));
    let mut requests = case.clone();
    let last = events(&mut requests).iter().rposition(|event| event["event"] == "provider_stream").unwrap();
    let extra = events(&mut requests)[last].clone();
    events(&mut requests).push(extra);
    changes.push(("the number of requests", requests));
    changes
}

#[test]
fn departures_cover_only_their_allowances() {
    let mut failures = Vec::new();
    for (label, trace) in [("legacy", case(LEGACY)), ("rounds", case(ROUNDS))] {
        let used = replayed(&trace).unwrap_or_else(|| panic!("the {label} trace replays as recorded"));
        assert!(!used.is_empty(), "the {label} trace takes the departure");
        let named: BTreeSet<&str> = common::D43_OWNER_ALLOWANCES.into_iter().collect();
        assert!(used.is_subset(&named), "{label}: {used:?} outside {named:?}");
        let mut changes = outside_the_allowances(&trace);
        if label == "rounds" {
            // The journal's session is compared; only its message identity and content follow Rust.
            let mut journal = trace.clone();
            let write = events(&mut journal)
                .iter_mut()
                .find(|event| {
                    event["name"] == "append_agent_message"
                        && event["kwargs"]["content"]["kind"] == "gm_wire_journal"
                })
                .expect("a journal write");
            write["kwargs"]["session_id"] = json!("d43-guard-session");
            changes.push(("a journal write's session", journal));
        }
        for (what, changed) in changes {
            if replayed(&changed).is_some() {
                failures.push(format!("{label}: a change to {what} replayed without a difference"));
            }
        }
    }
    let ledger = replayed(&case(LEDGER)).expect("the ledger trace replays as recorded");
    assert!(ledger.is_empty(), "a ledger trace used {ledger:?}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
