//! A refusal from a rule that another rule calls names the input of the action the Game Master chose,
//! not the called rule's own parameter, wherever that input was passed on unchanged.

use serde_json::{json, Value as Json};
use std::collections::HashMap;
use sylvia_base::yaml::Data;
use sylvia_engine::exec::context::NestedMode;
use sylvia_engine::exec::{execute_tool, Combat, ExecTool, ToolHost, ToolResult};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::ruleset::runtime_tables::load_runtime_tables;
use sylvia_engine::Dice;

/// A small ruleset of a harbour: nothing here is a real one's.
struct Harbour {
    tools: HashMap<String, ExecTool>,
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

/// The result of the action `land`, which calls `calls` in turn, on `inputs`.
fn land(calls: Json, inputs: Json) -> ToolResult {
    let optional = |name: &str, kind: &str| json!({"name": name, "type": kind, "required": false});
    let source: Data = sylvia_base::yaml::safe_load(
        &json!({"tools": {
            "land": {
                "parameters": [optional("port", "string"), optional("crew", "integer"), optional("cargo", "object")],
                "effects": calls,
            },
            // One step further from the action.
            "moor": {
                "parameters": [optional("quay", "string")],
                "effects": [{"call": "dock", "params": {"berth": "{quay}", "hands": 3}}],
            },
            "dock": {
                "parameters": [
                    {"name": "berth", "type": "string"},
                    {"name": "hands", "type": "integer", "minimum": 1},
                ],
                "effects": [],
            },
            "stow": {
                "parameters": [{"name": "hold", "type": "enum", "enum_values": ["fore", "aft"]}],
                "effects": [],
            },
        }})
        .to_string(),
    )
    .expect("JSON is YAML")
    .to_data()
    .expect("data")
    .expect("a value");
    let Data::Dict(source) = source else { unreachable!("a ruleset is an object") };
    let tables = load_runtime_tables(&source).expect("the ruleset's tables");
    let tools = ["land", "moor", "dock", "stow"]
        .map(|name| (name.to_owned(), ExecTool::from_def(name, tables.tool(name).expect("the tool"))));
    let host = Harbour { tools: tools.into(), nothing: Value::None };
    let Value::Dict(inputs) = Value::from_json(&inputs) else { unreachable!("inputs are an object") };
    let combat = Combat::own(Dict::new());
    let mode = NestedMode::Package;
    execute_tool("land", &inputs, &host, None, combat, None, &mut Dice::new(), None, None, mode)
        .expect("the action runs to a result")
}

fn refusal(calls: Json, inputs: Json) -> String {
    let result = land(calls, inputs);
    assert!(!result.success, "the action is refused");
    result.error.expect("a reason")
}

fn dock(berth: &str, hands: &str) -> Json {
    json!({"call": "dock", "params": {"berth": berth, "hands": hands}})
}

#[test]
fn a_called_rules_refusal_names_the_actions_own_input() {
    // Left out, out of range, of the wrong kind, and a part of an input that is an object.
    let call = json!([dock("{port}", "{crew}")]);
    assert_eq!(
        refusal(call.clone(), json!({"crew": 0})),
        "Parameter validation failed: Missing required parameter 'port'; Parameter 'crew' must be at least 1"
    );
    let stow = json!([{"call": {"name": "stow", "params": {"hold": "{cargo.place}"}}}]);
    assert_eq!(
        refusal(stow, json!({"cargo": {"place": "deck"}})),
        "Parameter validation failed: Parameter 'cargo.place' must be one of: fore, aft"
    );
    assert!(land(call, json!({"port": "Saltmouth", "crew": 2})).success);
}

#[test]
fn it_does_through_every_rule_in_between() {
    let calls = json!([{"call": "moor", "params": {"quay": "{port}"}}]);
    assert_eq!(refusal(calls, json!({})), "Parameter validation failed: Missing required parameter 'port'");
}

/// A value the action worked out is no input of its own, so the called rule's name is all there is. The
/// first call here goes well, and leaves nothing behind for the second.
#[test]
fn a_value_worked_out_on_the_way_keeps_the_called_rules_name() {
    let set = json!({"set": {"field": "_short", "value": "crew - 2"}});
    let calls = json!([dock("{port}", "{crew}"), set, dock("{port}", "{_short}")]);
    assert_eq!(
        refusal(calls, json!({"port": "Saltmouth", "crew": 2})),
        "Parameter validation failed: Parameter 'hands' must be at least 1"
    );
}
