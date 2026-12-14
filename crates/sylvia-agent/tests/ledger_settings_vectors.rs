//! The context ledger's settings, host seal, contract and tag check against Python's own
//! answers (`tests/vectors/ledger_settings_vectors.json`, written by
//! `generate_ledger_settings_vectors.py` from `agent/_context_ledger.py`).

mod intended;

use serde_json::{json, Value as Json};
use sylvia_agent::context_ledger::{
    check_fixed_blocks_tagged, deferred_tool_list, fixed_tool_list, host_seal, journal_marker,
    ledger_contract, native_marker, seal_prefix, tool_list_setting, Tagged,
};
use sylvia_base::testing::assert_same_json;
use sylvia_base::JsonMap;
use sylvia_provider::config::env::Environment;

fn vectors() -> Json {
    serde_json::from_str(include_str!("vectors/ledger_settings_vectors.json")).expect("vectors")
}

fn text(value: &Json) -> Option<&str> {
    value.as_str()
}

fn object(value: &Json) -> JsonMap {
    value.as_object().cloned().expect("an object")
}

#[test]
fn settings_match_python() {
    let vectors = vectors();
    let cases = vectors["settings"].as_array().unwrap();
    assert!(cases.len() > 900);
    // Departure D43: a case naming `rounds` names no list now, so it answers as the same route
    // and model with no list named.
    let route =
        |case: &Json| (case["transport"].clone(), case["provider_key"].clone(), case["model_id"].clone());
    let unnamed: Vec<_> = cases
        .iter()
        .filter(|case| case["environ"].get("SYLVIA_GM_TOOL_LIST").is_none())
        .map(|case| (route(case), shipped_defaults(case)))
        .collect();
    for (index, case) in cases.iter().enumerate() {
        let pairs: Vec<(String, String)> = case["environ"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_owned()))
            .collect();
        let borrowed: Vec<(&str, &str)> =
            pairs.iter().map(|(key, value)| (key.as_str(), value.as_str())).collect();
        let environment = Environment::of(&borrowed);
        let (transport, provider_key, model_id) =
            (text(&case["transport"]), text(&case["provider_key"]), text(&case["model_id"]));
        let found = json!({
            "tool_list_setting": tool_list_setting(&environment).as_str(),
            "fixed_tool_list": fixed_tool_list(&environment),
            "deferred_tool_list": deferred_tool_list(&environment, transport, provider_key, model_id).map(|deferral| deferral.as_str()),
        });
        let rounds = case["environ"]["SYLVIA_GM_TOOL_LIST"]
            .as_str()
            .is_some_and(|value| sylvia_base::text::casefold(sylvia_base::text::strip(value)) == "rounds");
        let expected = match unnamed.iter().find(|(key, _)| rounds && *key == route(case)) {
            Some((_, expected)) => expected.clone(),
            None => shipped_defaults(case),
        };
        assert_same_json(&found, &expected, format!("settings #{index} {case}"));
    }
}

/// Python's answer for a settings case, with 0.4.2's shipped defaults (differences row 74, #117):
/// where `SYLVIA_GM_TOOL_LIST` names no list the list is `deferred`, which the Claude API defers
/// by its provider where 0.4.1 did and every other route, Claude Code included, by Sylvia's
/// loader. A Claude API model that cannot defer gets the loader too, where Python answered
/// `null`, whether `deferred` was named or not.
/// Departure D43: there is no context mode to compare, and `rounds` names no list, so a case
/// naming it reads as naming none. Every list is one list for the session, so Python's
/// `stable_tool_list` answer is not compared.
fn shipped_defaults(case: &Json) -> Json {
    let named = |variable: &str, names: &[&str]| {
        let value = case["environ"][variable].as_str().unwrap_or("");
        names.contains(&sylvia_base::text::casefold(sylvia_base::text::strip(value)).as_str())
    };
    let list_named = named("SYLVIA_GM_TOOL_LIST", &["stable", "fixed", "deferred"]);
    let named_other_list = list_named && case["tool_list_setting"] != "deferred";
    if named_other_list {
        return json!({
            "tool_list_setting": case["tool_list_setting"],
            "fixed_tool_list": case["fixed_tool_list"],
            "deferred_tool_list": case["deferred_tool_list"],
        });
    }
    // Python's own deferral where it gave one (named, or shipped on the ChatGPT subscription and
    // the Claude API); the loader for every other route and for its `null`. Claude Code, deferred
    // there by its own tool search (`provider`), uses the loader too.
    let deferral = match &case["deferred_tool_list"] {
        Json::String(kind) if kind != "provider" => json!(kind),
        _ => json!("loader"),
    };
    json!({
        "tool_list_setting": "deferred",
        "fixed_tool_list": case["fixed_tool_list"],
        "deferred_tool_list": deferral,
    })
}

#[test]
fn seals_and_contracts_match_python() {
    let vectors = vectors();
    for case in vectors["seals"].as_array().unwrap() {
        let seal = host_seal(case["session_id"].as_str().unwrap());
        let found = json!({"seal": seal, "prefix": seal_prefix(&seal)});
        let expected = json!({"seal": case["seal"], "prefix": case["prefix"]});
        assert_same_json(&found, &expected, format!("seal of {}", case["session_id"]));
    }
    for case in vectors["contracts"].as_array().unwrap() {
        let found = json!(ledger_contract(case["seal"].as_str().unwrap()));
        assert_same_json(&found, &case["text"], format!("contract with seal {}", case["seal"]));
    }
}

#[test]
fn export_markers_match_python() {
    let vectors = vectors();
    let cases = vectors["markers"].as_array().unwrap();
    assert!(cases.len() >= 18);
    let outcome = |answer: sylvia_base::CodedResult<JsonMap>| match answer {
        Ok(marker) => json!({"ok": marker}),
        Err(error) => json!({"error": error.error_type, "message": error.message}),
    };
    for case in cases {
        let value = object(&case["value"]);
        for (part, found, recorded) in [
            ("journal", outcome(journal_marker(&value)), &case["journal"]),
            ("native", outcome(native_marker(&value)), &case["native"]),
        ] {
            let label = format!("{part} of {value:?}");
            let expected = intended::expected("ledger_settings/markers", &label, &found, recorded);
            assert_same_json(&found, &expected, label);
        }
    }
    intended::assert_all_met("ledger_settings/markers");
}

#[test]
fn the_tag_check_matches_python() {
    let vectors = vectors();
    let cases = vectors["tag_checks"].as_array().unwrap();
    assert!(cases.len() >= 18);
    for case in cases {
        let canonical: Vec<Tagged> = case["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| Tagged { message: object(&item["message"]), tags: object(&item["tags"]) })
            .collect();
        let found = match check_fixed_blocks_tagged(&canonical) {
            Ok(()) => json!("ok"),
            Err(error) => json!({"error": error.error_type, "message": error.message}),
        };
        let label = case["name"].as_str().unwrap();
        let expected = intended::expected("ledger_settings/tags", label, &found, &case["outcome"]);
        assert_same_json(&found, &expected, label);
    }
    intended::assert_all_met("ledger_settings/tags");
}
