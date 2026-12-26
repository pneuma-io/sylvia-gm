//! A look before an action (a preflight) may refresh a creature's conditions on its own copy. It still
//! can't roll.

use serde_json::{json, Value as Json};
use std::collections::HashMap;
use sylvia_engine::exec::context::NestedMode;
use sylvia_engine::exec::{
    execute_tool, Combat, ExecTool, MemoryStateBridge, StateBridge, ToolHost, ToolResult,
};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::expr::ExecutionBudget;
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
    let Value::Dict(values) = Value::from_json(&json!({"harbour.state": {"conditions": ["moored"]}})) else {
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

/// What a look must never do, on its copy or not: roll, tick a clock, count something down, move
/// anyone, hurt anyone, ask the player or publish.
#[test]
fn a_look_still_only_looks() {
    for effect in [
        "dice",
        "save_throw",
        "random_table",
        "shuffle",
        "advance_time",
        "clock_tick",
        "increment",
        "decrement",
        "advance_initiative",
        "spatial_mutation",
        "apply_damage",
        "heal",
        "request_choice",
        "set_participant",
        "publish",
    ] {
        let (result, bridge) = look(&[json!({ effect: {} })]);
        let error = result.error.unwrap_or_default();
        assert!(!result.success && error.contains("This effect is unavailable"), "{effect}: {error}");
        assert_eq!(
            bridge.read_field("state", "conditions").unwrap(),
            Value::list(vec![Value::str("moored")])
        );
    }
}
