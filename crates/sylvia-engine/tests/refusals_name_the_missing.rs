//! A rule that calls another passes on whom the inner one couldn't find, however deep the call.

#[expect(dead_code, reason = "only `outcome` is used here; the vector checks use the rest")]
mod exec_common;

use serde_json::{json, Value as Json};

/// The ferry leaves once `count_crew` has run; a sailor is greeted one call further down.
fn the_ferry_leaves(crew: Json, count_crew: Json) -> Json {
    let tool = |parameters: Json, effects: Json| json!({"description": "", "parameters": parameters, "effects": effects});
    let case = json!({
        "document": {"tools": {
            "leave": tool(json!([]), json!([{"call": "count_crew"}])),
            "count_crew": tool(json!([]), count_crew),
            "greet": tool(
                json!([{"name": "sailor", "type": "string", "resolve": "entity", "required": true}]),
                json!([]),
            ),
        }},
        "tool": "leave",
        "params": {},
        "seed": 7,
    });
    let state = exec_common::dict(&json!({
        "pkg.harbour.state": {"crew": crew},
        "pkg.harbour.entities": {"pell": {"name": "Pell"}},
    }));
    exec_common::outcome(&case, "pkg.harbour", &state, &exec_common::dict(&json!({})), false)["result"]
        .clone()
}

fn greets_everyone() -> Json {
    json!([{"for_each": {"collection": "state.crew", "as": "_sailor", "do": [
        {"call": "greet", "params": {"sailor": "{_sailor}"}}]}}])
}

#[test]
fn a_call_passes_on_who_is_missing() {
    let result = the_ferry_leaves(json!(["pell", "marrow"]), greets_everyone());
    assert_eq!(result["success"], json!(false), "{result}");
    assert_eq!(result["unknown_references"], json!(["marrow"]), "{result}");
    let result = the_ferry_leaves(json!(["pell"]), greets_everyone());
    assert_eq!(result["success"], json!(true), "{result}");
}

#[test]
fn a_rules_own_refusal_names_nobody() {
    let moored = json!([{"require": {"condition": "false", "error": "The ferry is still moored."}}]);
    let result = the_ferry_leaves(json!(["pell"]), moored);
    assert_eq!(result["error"], json!("The ferry is still moored."), "{result}");
    assert_eq!(result["unknown_references"], json!([]), "{result}");
}
