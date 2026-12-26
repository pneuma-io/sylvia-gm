//! A look before an action (a preflight) may bring its own copy up to date: conditions, counts and
//! the map. It still can't roll, ask or hurt.

use serde_json::{json, Value as Json};
use std::collections::HashMap;
use sylvia_engine::exec::bridge::json_safe;
use sylvia_engine::exec::context::NestedMode;
use sylvia_engine::exec::{
    execute_tool, Combat, ExecTool, MemoryStateBridge, StateBridge, ToolHost, ToolResult,
};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::expr::ExecutionBudget;
use sylvia_engine::ruleset::schema_validator::EffectKind;
use sylvia_engine::Dice;

struct Harbour {
    tools: HashMap<&'static str, ExecTool>,
    nothing: Value,
}

impl ToolHost for Harbour {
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

/// The harbour, with a chain across it.
fn chart() -> Json {
    json!({"format": 1,
        "map": {"id": "harbour", "revision": 7, "bounds": {"min": [0, 0, 0], "max": [40, 40, 10]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "water", "min_elevation": 0, "max_elevation": 10}]},
        "entities": [{"id": "chain", "map_id": "harbour", "position": [20, 20, 0],
            "footprint": {"kind": "box", "half_extents": [1, 10]}, "height": 1, "facing": [1, 0],
            "active": true, "movement": "blocking", "visibility": "clear", "metadata": {}}],
        "geometry": [], "zones": [], "terrain": []})
}

/// Looks at whether the ferry can leave: `steps` run first, then the ferry must not be moored.
fn look(steps: &[Json]) -> (ToolResult, MemoryStateBridge) {
    let tool = |name: &str, effects: Json| ExecTool {
        name: name.into(),
        parameters: Vec::new(),
        pre_conditions: Value::None,
        effects: Value::from_json(&effects),
        range: Value::None,
        spends: None,
        refuses_failed_values: false,
    };
    let leaving = json!([
        {"call": "refresh_ferry"},
        {"require": {"condition": "'moored' not in state.conditions and 'laden' in state.conditions",
                     "error": "The ferry is still moored."}},
    ]);
    let host = Harbour {
        tools: HashMap::from([
            ("look_at_leaving", tool("look_at_leaving", leaving)),
            ("refresh_ferry", tool("refresh_ferry", json!(steps))),
        ]),
        nothing: Value::None,
    };
    let Value::Dict(values) = Value::from_json(&json!({"harbour.state": {
        "conditions": ["moored"], "bells": 3, "chart": chart()}}))
    else {
        unreachable!("an object")
    };
    let mut bridge = MemoryStateBridge::new("harbour", &values, None).expect("a bridge over the harbour");
    let budget = ExecutionBudget { preflight_only: true, ..ExecutionBudget::default() };
    let result = execute_tool(
        "look_at_leaving",
        &Dict::new(),
        &host,
        Some(&mut bridge),
        Combat::own(Dict::default()),
        Some(&budget),
        &mut Dice::new(),
        None,
        None,
        NestedMode::Preflight,
    )
    .expect("the tool runs");
    (result, bridge)
}

#[test]
fn a_look_refreshes_conditions_on_its_copy() {
    let (result, bridge) = look(&[
        json!({"remove_condition": {"target": "state", "condition": "moored"}}),
        json!({"apply_condition": {"target": "state", "condition": "laden"}}),
    ]);
    assert!(result.success, "{:?}", result.error);
    assert_eq!(bridge.read_field("state", "conditions").unwrap(), Value::list(vec![Value::str("laden")]));
}

#[test]
fn a_look_counts_and_changes_the_map_on_its_copy() {
    let (result, bridge) = look(&[
        json!({"remove_condition": {"target": "state", "condition": "moored"}}),
        json!({"apply_condition": {"target": "state", "condition": "laden"}}),
        json!({"increment": {"field": "state.bells", "amount": 2}}),
        json!({"decrement": {"field": "state.bells", "amount": 1}}),
        json!({"spatial_mutation": {"scene": "state.chart", "map_id": "harbour", "expected_revision": 7,
                   "target": {"kind": "entity", "id": "chain"}, "patch": {"active": false}},
               "store_as": "_lowered"}),
    ]);
    assert!(result.success, "{:?}", result.error);
    assert_eq!(bridge.read_field("state", "bells").unwrap(), Value::Int(4));
    let chart = json_safe(&bridge.read_field("state", "chart").unwrap()).unwrap();
    assert_eq!((&chart["entities"][0]["active"], &chart["map"]["revision"]), (&json!(false), &json!(8)));
}

/// Every kind of step a look may take, by name. No other may run in one, on its copy or not: a look
/// never rolls, never asks a question, never hurts or heals, and tells nobody anything. A kind that is
/// added to the engine is refused too, until it is written here.
#[test]
fn a_look_still_only_looks() {
    const MAY: [&str; 15] = [
        "apply_condition",
        "call",
        "condition",
        "decrement",
        "for_each",
        "increment",
        "list_pop",
        "list_push",
        "remove_condition",
        "require",
        "set",
        "sort",
        "spatial_mutation",
        "spatial_query",
        "table_lookup",
    ];
    for never in ["dice", "save_throw", "reroll", "random_table", "shuffle", "request_choice", "apply_damage"]
    {
        assert!(!MAY.contains(&never), "a look must never {never}");
    }
    let kinds = EffectKind::ALL.map(EffectKind::name);
    assert!(MAY.iter().all(|name| kinds.contains(name)), "a name here is no kind of step");
    for name in kinds.into_iter().filter(|name| !MAY.contains(name)) {
        let (result, bridge) = look(&[json!({ name: {} })]);
        let error = result.error.unwrap_or_default();
        assert!(!result.success && error.contains("This effect is unavailable"), "{name}: {error}");
        let conditions = bridge.read_field("state", "conditions").unwrap();
        assert_eq!(conditions, Value::list(vec![Value::str("moored")]), "{name}");
    }
}
