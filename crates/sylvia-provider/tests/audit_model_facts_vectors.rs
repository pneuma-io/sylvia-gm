//! Python test audit (lane 4): the model facts table against Python's, row by row
//! (`vectors/generate_audit_model_facts_vectors.py`): every `_MODEL_FACTS` row through `facts`,
//! `claude_model_facts` for current, older, dated, prefixed and unknown ids, and the Claude Code
//! runtime's `documented_context_window` for exact ids and aliases.

use serde_json::{json, Value as J};
use sylvia_provider::claude::process::documented_context_window;
use sylvia_provider::model_facts::{claude_model_facts, facts, ModelFacts};

fn vectors() -> J {
    serde_json::from_str(include_str!("vectors/audit_model_facts_vectors.json"))
        .expect("audit model facts vectors")
}

/// The generator's projection: every field but the catalogue.
fn projection(row: &ModelFacts) -> J {
    json!({
        "efforts": row.efforts,
        "default_effort": row.default_effort,
        "forced_tool_choice": row.forced_tool_choice,
        "temperature": row.temperature,
        "binds_thinking": row.binds_thinking,
        "tool_changes": row.tool_changes,
        "fast": row.fast,
        "flex": row.flex,
        "context_window": row.context_window,
        "gm_narration_hint": row.gm_narration_hint,
    })
}

/// A recorded row without its key fields.
fn expected(case: &J, keys: &[&str]) -> J {
    let mut row = case.as_object().unwrap().clone();
    for key in keys {
        row.remove(*key);
    }
    J::Object(row)
}

#[test]
fn every_model_facts_row_matches_python() {
    let vectors = vectors();
    let rows = vectors["facts"].as_array().unwrap();
    assert!(rows.len() > 50, "the whole table");
    for case in rows {
        let (route, model_id) = (case["route"].as_str().unwrap(), case["model_id"].as_str().unwrap());
        assert_eq!(
            projection(&facts(route, model_id)),
            expected(case, &["route", "model_id"]),
            "{route} {model_id}"
        );
    }
}

#[test]
fn claude_model_facts_match_python() {
    for case in vectors()["claude"].as_array().unwrap() {
        let model_id = case["model_id"].as_str().unwrap();
        assert_eq!(projection(&claude_model_facts(model_id)), expected(case, &["model_id"]), "{model_id}");
    }
}

#[test]
fn documented_context_windows_match_python() {
    for case in vectors()["context_windows"].as_array().unwrap() {
        let window = documented_context_window(&case["model_id"]);
        assert_eq!(json!(window), case["window"], "{}", case["model_id"]);
    }
}
