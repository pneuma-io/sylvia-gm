//! A rule's snapshot of the campaign's state shares the map's scene with the saved one instead of
//! copying it. No rule can tell: a list a rule took from the map and then changed is its own.

use serde_json::{json, Value as Json};
use std::collections::HashMap;
use sylvia_engine::exec::bridge::json_safe;
use sylvia_engine::exec::context::NestedMode;
use sylvia_engine::exec::{execute_tool, Combat, ExecTool, MemoryStateBridge, ToolHost};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::Dice;

struct Host {
    tools: HashMap<String, ExecTool>,
    nothing: Value,
}

impl ToolHost for Host {
    fn tool(&self, name: &str) -> Option<&ExecTool> {
        self.tools.get(name)
    }
    fn ruleset_config(&self) -> &Value {
        &self.nothing
    }
    fn definitions(&self) -> &Value {
        &self.nothing
    }
}

/// Runs `effects` and gives the tool's private results and the saved scene after it.
fn run(effects: Json) -> (Json, Json) {
    let tool = |name: &str, effects: Json| {
        let tool = ExecTool {
            name: name.into(),
            parameters: Vec::new(),
            pre_conditions: Value::None,
            effects: Value::from_json(&effects),
            range: Value::None,
            spends: None,
            refuses_failed_values: false,
        };
        (name.to_owned(), tool)
    };
    let nested = json!([
        {"set": {"field": "_seen", "value": "len(state.scene.entities)"}},
        {"set": {"field": "state.round", "value": "state.round + 1"}},
    ]);
    let host =
        Host { tools: HashMap::from([tool("rule", effects), tool("nested", nested)]), nothing: Value::None };
    let scene = json!({
        "format": 1, "map": {"id": "field"}, "geometry": [], "zones": [], "terrain": [],
        "entities": [{"id": "wolf", "size": 1, "at": [2, 5]}, {"id": "bard", "size": 3, "at": [6, 5]}],
    });
    let state = json!({"t.state": {"round": 1, "scene": scene}, "t.entities": {}});
    let Value::Dict(state) = Value::from_json(&state) else { unreachable!("an object") };
    let mut bridge = MemoryStateBridge::new("t", &state, None).expect("a bridge over the state");
    let result = execute_tool(
        "rule",
        &Dict::new(),
        &host,
        Some(&mut bridge),
        Combat::Own(Default::default()),
        None,
        &mut Dice::new(),
        None,
        None,
        NestedMode::Package,
    )
    .expect("the tool runs");
    assert!(result.success, "{:?}", result.error);
    let private = result.context.iter().filter(|(name, _)| name.starts_with('_'));
    let results = private.map(|(name, value)| (name.clone(), json_safe(value).unwrap())).collect();
    (Json::Object(results), bridge.scene_at("state.scene").unwrap())
}

fn take(name: &str, value: &str) -> Json {
    json!({"set": {"field": name, "value": value}})
}

#[test]
fn a_list_taken_from_the_map_and_changed_is_the_rules_own() {
    let push = json!({"list_push": {"list": "_mine", "value": "'bear'"}});
    let write = take("state.round", "7");
    let count = take("_map", "len(state.scene.entities)");
    let (mine, map) = ("_mine", "state.scene.entities");

    // Taken, then a write gives the rule a new snapshot: the map it reads isn't the changed one.
    let (results, saved) = run(json!([take(mine, map), write, push, count]));
    assert_eq!((results["_mine"].as_array().unwrap().len(), &results["_map"]), (3, &json!(2)));
    assert_eq!(saved["entities"].as_array().unwrap().len(), 2);

    // The same when another rule's run gave it the new snapshot, and that rule never sees it.
    let call = json!({"call": {"name": "nested"}, "export_context": "*"});
    let (results, saved) = run(json!([take(mine, map), push, call, count]));
    assert_eq!((&results["_seen"], &results["_map"]), (&json!(2), &json!(2)));
    assert_eq!(saved["entities"].as_array().unwrap().len(), 2);

    // An older whole map kept beside the new one: a change to a list of the new one isn't in it.
    let kept = take("_kept", "len(_before.entities)");
    let (results, _) =
        run(json!([take("_before", "state.scene"), write, take(mine, map), push, kept, count]));
    assert_eq!(results["_kept"], json!(2));
    // Without a write between, both names are the one snapshot, and the change is in both.
    let (results, _) = run(json!([take("_before", "state.scene"), take(mine, map), push, kept, count]));
    assert_eq!((&results["_kept"], &results["_map"]), (&json!(3), &json!(3)));
}

#[test]
fn a_loop_over_the_map_goes_through_the_map_it_started_with() {
    let body = json!([
        {"list_push": {"list": "_ids", "value": "_one.id"}},
        {"call": {"name": "nested"}},
        {"set": {"field": "_rows", "value": "state.scene.entities"}},
        {"list_push": {"list": "_rows", "value": "'bear'"}},
    ]);
    let (results, saved) = run(json!([
        {"for_each": {"collection": "state.scene.entities", "as": "_one", "do": body}},
        {"call": {"name": "nested"}},
        take("_map", "len(state.scene.entities)"),
    ]));
    assert_eq!(results["_ids"], json!(["wolf", "bard"]));
    assert_eq!((results["_rows"].as_array().unwrap().len(), &results["_map"]), (3, &json!(2)));
    assert_eq!(saved["entities"].as_array().unwrap().len(), 2);
}
