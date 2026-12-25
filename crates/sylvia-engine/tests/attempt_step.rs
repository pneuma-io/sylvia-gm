//! An `attempt` step runs its steps; when a rule refuses one, nothing they did stands and its
//! `on_refusal` steps run instead.

use serde_json::{json, Value as Json};
use std::collections::HashMap;
use sylvia_engine::exec::context::NestedMode;
use sylvia_engine::exec::{execute_tool, Combat, ExecTool, MemoryStateBridge, ToolHost};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::ruleset::schema_validator::validate_ruleset;
use sylvia_engine::Dice;

const NAMESPACE: &str = "attempt-test";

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

fn runner() -> Json {
    json!({
        "id": "runner", "map_id": "field", "position": [2.5, 2.5, 0.0],
        "footprint": {"kind": "box", "half_extents": [0.4, 0.4]}, "height": 1.8, "facing": [1, 0],
        "active": true, "movement": "blocking", "visibility": "opaque",
        "metadata": {"participant_ref": "runner", "player": {"label": "Runner", "kind": "unit"}},
    })
}

fn state() -> Json {
    json!({
        "state": {
            "bell": 0,
            "scene": {
                "format": 1,
                "map": {
                    "id": "field", "revision": 0, "bounds": {"min": [0, 0, 0], "max": [20, 20, 10]},
                    "grid": {"cell_size": 1, "unit": "m", "origin": [0, 0]},
                    "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 10}],
                },
                "geometry": [], "entities": [runner()], "zones": [], "terrain": [],
            },
        },
        "entities": {"runner": {"name": "Runner", "stamina": 5, "marks": ["old"]}},
        "combat": {"round": 1},
    })
}

fn tool(name: &str, effects: Json) -> ExecTool {
    ExecTool {
        name: name.into(),
        parameters: Vec::new(),
        pre_conditions: Value::None,
        effects: Value::from_json(&effects),
        range: Value::None,
        spends: None,
        refuses_failed_values: false,
    }
}

/// Runs `effects` with a rule `refuses` to call; the error, if any, and the bridge after it.
fn run(effects: Json) -> (Option<String>, MemoryStateBridge) {
    let refuses = json!([
        {"set": {"field": "state.bell", "value": "state.bell + 10"}},
        {"require": {"condition": "false", "error": "The gate is shut."}},
    ]);
    let host = Host {
        tools: [tool("main", effects), tool("refuses", refuses)]
            .into_iter()
            .map(|tool| (tool.name.clone(), tool))
            .collect(),
        nothing: Value::None,
    };
    let roots = state();
    let roots = json!({
        format!("{NAMESPACE}.state"): roots["state"],
        format!("{NAMESPACE}.entities"): roots["entities"],
        format!("{NAMESPACE}.combat"): roots["combat"],
    });
    let Value::Dict(roots) = Value::from_json(&roots) else { unreachable!("an object") };
    let mut bridge = MemoryStateBridge::new(NAMESPACE, &roots, None).expect("a bridge");
    let result = execute_tool(
        "main",
        &Dict::new(),
        &host,
        Some(&mut bridge),
        Combat::Bridge,
        None,
        &mut Dice::new(),
        None,
        None,
        NestedMode::Package,
    )
    .expect("no question is asked");
    (result.error, bridge)
}

/// The saved roots a run changed, by name.
fn changed(bridge: &MemoryStateBridge) -> HashMap<String, Json> {
    bridge.mutations().expect("plain values").into_iter().map(|change| (change.key, change.value)).collect()
}

fn refusal() -> Json {
    json!({"require": {"condition": "false", "error": "No."}})
}

fn steps_away() -> Json {
    json!({"spatial_mutation": {
        "scene": "state.scene", "map_id": "field", "expected_revision": "{state.scene.map.revision}",
        "target": {"kind": "entity", "id": "runner"}, "patch": {"position": [8.5, 2.5, 0.0]},
    }})
}

#[test]
fn steps_that_nothing_refuses_stand() {
    let (error, bridge) = run(json!([
        {"attempt": {
            "do": [{"set": {"field": "state.bell", "value": "1"}}, {"set": {"field": "_kept", "value": "4"}}],
            "on_refusal": [{"set": {"field": "state.bell", "value": "99"}}],
        }},
        {"set": {"field": "combat.round", "value": "_kept"}},
    ]));
    assert_eq!(error, None);
    let changed = changed(&bridge);
    assert_eq!((&changed["state"]["bell"], &changed["combat"]["round"]), (&json!(1), &json!(4)));
}

#[test]
fn a_refused_step_leaves_nothing_behind_and_the_other_steps_run() {
    let (error, bridge) = run(json!([
        {"set": {"field": "_way", "value": "'before'"}},
        {"attempt": {
            "do": [
                {"set": {"field": "state.bell", "value": "1"}},
                {"set": {"field": "combat.round", "value": "7"}},
                {"set": {"field": "_way", "value": "'within'"}},
                {"for_each": {"collection": "state.scene.entities", "as": "_body", "do": [refusal()]}},
            ],
            "on_refusal": [{"set": {"field": "state.told", "value": "_way"}}],
        }},
    ]));
    assert_eq!(error, None, "the action goes on");
    let changed = changed(&bridge);
    assert_eq!(changed["state"]["told"], json!("before"));
    assert_eq!(changed["state"]["bell"], json!(0));
    assert!(!changed.contains_key("combat"), "the fight is as it was: {changed:?}");
}

#[test]
fn a_rule_the_steps_call_may_refuse_too() {
    let (error, bridge) = run(json!([
        {"attempt": {"do": [{"call": "refuses"}]}},
        {"set": {"field": "state.told", "value": "state.bell"}},
    ]));
    assert_eq!(error, None);
    assert_eq!(changed(&bridge)["state"]["told"], json!(0), "what the called rule did is undone");
}

#[test]
fn the_map_goes_back_and_answers_as_it_did() {
    let far_end = |name: &str| {
        json!({
            "spatial_query": {
                "scene": "state.scene", "operation": "sweep",
                "query": {
                    "map_id": "field", "moving_entity_id": "runner", "destination": [12.5, 2.5, 0.0],
                    "include_entities": true,
                },
            },
            "store_as": name,
        })
    };
    let (error, bridge) = run(json!([
        far_end("_first"),
        {"attempt": {"do": [steps_away(), far_end("_there"), refusal()]}},
        far_end("_last"),
        {"set": {"field": "state.told", "value": "_last.distance == _first.distance"}},
    ]));
    assert_eq!(error, None);
    let changed = changed(&bridge);
    assert_eq!(changed["state"]["told"], json!(true));
    assert_eq!(changed["state"]["scene"], state()["state"]["scene"], "the runner never left");
    let proved: Vec<&Json> = bridge.spatial().evidence().iter().map(|row| &row["operation"]).collect();
    assert_eq!(proved, [&json!("sweep")], "nothing proves a step that was taken back");
}

#[test]
fn a_step_after_a_refusal_can_move_the_same_body() {
    let (error, bridge) = run(json!([
        {"attempt": {"do": [steps_away(), refusal()], "on_refusal": [steps_away()]}},
    ]));
    assert_eq!(error, None);
    let changed = changed(&bridge);
    assert_eq!(changed["state"]["scene"]["entities"][0]["position"], json!([8.5, 2.5, 0.0]));
    assert_eq!(changed["state"]["scene"]["map"]["revision"], json!(1), "one move is one revision");
}

#[test]
fn a_mistake_in_the_ruleset_still_fails_the_action() {
    let (error, _) = run(json!([
        {"attempt": {
            "do": [{"call": "nothing_by_this_name"}],
            "on_refusal": [{"set": {"field": "state.bell", "value": "99"}}],
        }},
    ]));
    assert!(error.is_some_and(|error| error.contains("nothing_by_this_name")));
}

#[test]
fn a_ruleset_check_reads_the_steps_inside() {
    let ruleset = |inner: Json| {
        json!({
            "ruleset": {"name": "Bells", "version": "1.0.0"},
            "tools": {"ring": {
                "description": "Ring the bell.", "parameters": [],
                "effects": [{"attempt": {"do": [inner], "on_refusal": [{"log": {"message": "Quiet."}}]}}],
            }},
        })
        .to_string()
    };
    let problems = |inner: Json| validate_ruleset(&ruleset(inner)).expect("it loads");
    let right = problems(json!({"set": {"field": "state.bell", "value": "1"}}));
    let wrong = problems(json!({"set": {"field": "state.bell", "value": "1"}, "log": {"message": "Two."}}));
    assert_eq!(wrong.len(), right.len() + 1, "right: {right:?}, wrong: {wrong:?}");
}
