//! A `require` error is a template: a refusal can name the values that decided it.

#[expect(dead_code, reason = "only `outcome` is used here; the vector checks use the rest")]
mod exec_common;

use serde_json::{json, Value as Json};

/// One tool taking the entity `hero` with `effects`, run outside combat; its result.
fn run(effects: Json) -> Json {
    let case = json!({
        "document": {"tools": {"main": {
            "description": "",
            "parameters": [{"name": "hero", "type": "string", "resolve": "entity", "required": true}],
            "effects": effects,
        }}},
        "tool": "main",
        "params": {"hero": "hero"},
        "seed": 7,
    });
    let state = exec_common::dict(&json!({
        "pkg.test.state": {},
        "pkg.test.entities": {"hero": {"name": "Hero", "speed": 30, "weapons": ["dagger", "sling"]}},
    }));
    exec_common::outcome(&case, "pkg.test", &state, &exec_common::dict(&json!({})), false)["result"].clone()
}

#[test]
fn a_require_error_names_the_values_that_decided_it() {
    let result = run(json!([
        {"set": {"field": "_gap", "value": "35 - hero.speed"}},
        {"require": {"condition": "_gap <= 0",
                     "error": "{_gap} ft short with {hero.speed} ft of Speed; held: {hero.weapons}."}},
    ]));
    assert_eq!(result["success"], json!(false), "{result}");
    assert_eq!(result["error"], json!("5 ft short with 30 ft of Speed; held: dagger, sling."));
}

#[test]
fn a_placeholder_with_no_value_leaves_nothing_in_a_require_error() {
    let result = run(json!([
        {"require": {"condition": "false", "error": "Check input 'distance'; {unknown} stays as written."}},
    ]));
    assert_eq!(result["error"], json!("Check input 'distance';  stays as written."));
}
