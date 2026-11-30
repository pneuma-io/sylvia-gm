//! Desktop-update pieces the Python test audit found untested, against
//! `vectors/generate_small_vectors.py`: draft validation and its limits, the engineering-override
//! refusal, the persistent phase tables and the recovery request bound. The environment case sets process variables, so it
//! lives in this binary alone.

use serde_json::{json, Value as J};
use std::collections::BTreeSet;
use sylvia_base::CodedResult;
use sylvia_owner::desktop_update::recovery_service::{read_request, RecoveryLine};
use sylvia_owner::desktop_update::{drafts, runtime, storage};

fn vectors() -> J {
    serde_json::from_str(include_str!("vectors/small_vectors.json")).unwrap()
}

fn outcome<T>(result: CodedResult<T>) -> J {
    match result {
        Ok(_) => json!({"ok": true}),
        Err(error) => json!({"error": [error.code, error.message]}),
    }
}

/// `build(spec)` of the generator.
fn build(spec: &J) -> J {
    let count = |key: &str| spec.get(key).and_then(J::as_u64).unwrap_or(0) as usize;
    let mut sessions = Vec::new();
    for index in 0..count("sessions") {
        let questions: Vec<J> = (0..count("questions"))
            .map(|n| json!({"question_key": format!("q{n}"), "text": "x".repeat(count("question_text"))}))
            .collect();
        sessions.push(json!({"session_id": format!("s{index}"), "text": "x".repeat(count("text")),
            "ooc_text": "x".repeat(count("ooc_text")), "ooc_open": false, "questions": questions}));
    }
    if spec.get("duplicate") == Some(&J::Bool(true)) {
        sessions.push(sessions[0].clone());
    }
    let mut value = json!({"format_version": spec.get("format_version").cloned().unwrap_or(json!(1)), "sessions": sessions});
    for (key, item) in spec.get("extra").and_then(J::as_object).into_iter().flatten() {
        value[key] = item.clone();
    }
    value
}

#[test]
fn drafts_are_validated_like_python() {
    for case in vectors()["drafts"].as_array().unwrap() {
        let got = outcome(drafts::validate_drafts(&build(&case["spec"])));
        sylvia_base::testing::assert_same_json(&got, &case["result"], case["name"].as_str().unwrap());
    }
}

#[test]
fn an_engineering_override_refuses_the_child_environment_like_python() {
    for case in vectors()["child_environment"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        for other in ["SYLVIA_GM_AUTHORITY_DATABASE", "SYLVIA_GM_OWNER_EXECUTABLE"] {
            std::env::remove_var(other);
        }
        std::env::set_var(name, "x");
        let got = match runtime::child_environment() {
            Ok(_) => json!({"ok": "environment"}),
            Err(error) => json!({"error": [error.code, error.message]}),
        };
        std::env::remove_var(name);
        sylvia_base::testing::assert_same_json(&got, &case["result"], name);
    }
}

#[test]
fn the_phase_tables_match_python() {
    let phases = &vectors()["phases"];
    let names = |values: &[&str]| values.iter().map(|value| value.to_string()).collect::<BTreeSet<_>>();
    let expected = |key: &str| {
        phases[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap().to_string())
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(names(&storage::PHASES), expected("persistent"));
    assert_eq!(names(&storage::EMPTY_TERMINAL_PHASES), expected("empty_terminal"));
    let moves: std::collections::BTreeMap<String, J> = storage::UPDATE_MOVES
        .iter()
        .map(|(start, ends)| {
            let mut ends: Vec<&str> = ends.to_vec();
            ends.sort_unstable();
            ((*start).to_string(), json!(ends))
        })
        .collect();
    let moves: serde_json::Map<String, J> = moves.into_iter().collect();
    sylvia_base::testing::assert_same_json(&J::Object(moves), &phases["moves"], "moves");
}

/// A draft save whose write fails keeps the previous snapshot (the fault plan only).
#[cfg(feature = "fault-plan")]
#[test]
fn a_failed_draft_write_keeps_the_previous_snapshot_like_python() {
    use sylvia_owner::desktop_update::faults::{arm, Fault};
    let case = &vectors()["draft_write_fault"];
    let folder = std::env::temp_dir().join(format!("sylvia-draft-fault-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let store = drafts::DraftStore::new(&folder).unwrap();
    let draft = json!({"format_version": 1, "sessions": [{
        "session_id": "builder-fictional", "text": "Fictional unsent action", "ooc_text": "Keep private",
        "ooc_open": true, "questions": [{"question_key": "question-1", "text": "A monk"}]}]});
    let saved = |result: CodedResult<J>| match result {
        Ok(value) => json!({"ok": value}),
        Err(error) => json!({"error": [error.code, error.message]}),
    };
    sylvia_base::testing::assert_same_json(&saved(store.save(&draft)), &case["first"], "first");
    let failed = {
        let _armed = arm(vec![Fault {
            point: "drafts.atomic_receipt".into(),
            target: Some(folder.join(".desktop-drafts.json")),
            exact: true,
            error: Some("update".into()),
            code: Some("journal_failed".into()),
            message: Some("Controlled disk-full failure".into()),
            ..Fault::default()
        }]);
        saved(store.save(&case["second"]))
    };
    sylvia_base::testing::assert_same_json(&failed, &case["failed"], "failed");
    sylvia_base::testing::assert_same_json(&saved(store.load()), &case["loaded"], "loaded");
    let _ = std::fs::remove_dir_all(&folder);
}

/// `recovery_line(spec)` of the generator.
fn recovery_line(spec: &J) -> String {
    let pad = "x".repeat(usize::try_from(spec["pad"].as_u64().unwrap()).unwrap());
    let body = match spec["shape"].as_str().unwrap() {
        "object" => format!("{{\"text\":\"{pad}\"}}"),
        "array" => format!("[\"{pad}\"]"),
        "broken" => format!("{{\"text\":\"{pad}"),
        other => panic!("unknown shape {other}"),
    };
    if spec["newline"].as_bool().unwrap() {
        body + "\n"
    } else {
        body
    }
}

#[test]
fn recovery_requests_are_bounded_like_python() {
    for case in vectors()["recovery_reads"].as_array().unwrap() {
        let line = recovery_line(&case["spec"]);
        assert_eq!(J::from(line.len()), case["bytes"], "{}", case["spec"]);
        let got = outcome(read_request(RecoveryLine::Line(line)));
        sylvia_base::testing::assert_same_json(&got, &case["result"], case["spec"].to_string());
    }
}
