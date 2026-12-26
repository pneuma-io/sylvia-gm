//! What a called tool narrates reaches the result of the tool that called it, in the order it was said,
//! whatever else the call hands back.

use serde_json::{json, Value as Json};
use std::collections::HashMap;
use sylvia_engine::exec::context::NestedMode;
use sylvia_engine::exec::{execute_tool, Combat, ExecTool, MemoryStateBridge, ToolHost};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::Dice;

struct Host(HashMap<String, ExecTool>);

impl ToolHost for Host {
    fn tool(&self, name: &str) -> Option<&ExecTool> {
        self.0.get(name)
    }
    fn ruleset_config(&self) -> &Value {
        &Value::None
    }
    fn definitions(&self) -> &Value {
        &Value::None
    }
}

fn tool(name: &str, effects: &Json) -> (String, ExecTool) {
    let tool = ExecTool {
        name: name.into(),
        parameters: Vec::new(),
        pre_conditions: Value::None,
        effects: Value::from_json(effects),
        range: Value::None,
        spends: None,
        refuses_failed_values: false,
    };
    (name.to_owned(), tool)
}

/// What the action `turn` says, when it speaks before and after it calls `burn` as `call` asks.
fn said(call: &Json) -> Vec<String> {
    let says = |text: &str| json!({"narrate": {"text": text, "style": "system"}});
    let host = Host(HashMap::from([
        tool("turn", &json!([says("The turn ends."), call, says("The next turn starts.")])),
        tool("burn", &json!([{"set": {"field": "_burned", "value": 5}}, {"call": "fall"}])),
        tool("fall", &json!([says("The wolf is out of sight and died.")])),
    ]));
    let mut bridge = MemoryStateBridge::new("narration-test", &Dict::new(), None).expect("an empty bridge");
    let result = execute_tool(
        "turn",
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
    let text = |directive: &Value| match directive {
        Value::Dict(directive) => directive.get("text").map(Value::to_str).unwrap_or_default(),
        other => panic!("a directive is a map: {other:?}"),
    };
    result.narrative_directives.iter().map(text).collect()
}

#[test]
fn what_a_called_tool_narrates_reaches_its_caller() {
    let all = ["The turn ends.", "The wolf is out of sight and died.", "The next turn starts."];
    for call in [
        json!({"call": "burn"}),
        json!({"call": "burn", "export_context": {"_burned": "_burned"}}),
        json!({"call": "burn", "export_context": "*"}),
        json!({"call": "burn", "export_context": {"_narrative_directives": "_narrative_directives"}}),
        json!({"call": "burn", "store_as": "_what_burned"}),
    ] {
        assert_eq!(said(&call), all, "{call}");
    }
}
