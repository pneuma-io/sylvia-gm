//! A `dry_run` step is a look partway through an action: its steps may only look, and nothing saved
//! that they change stays changed. When a rule refuses one, the rule's own names go back too and its
//! `on_refusal` steps run instead.

use serde_json::{json, Value as Json};
use std::collections::{BTreeMap, HashMap};
use sylvia_engine::exec::context::NestedMode;
use sylvia_engine::exec::spending::{Ledger, TurnHolder};
use sylvia_engine::exec::tool::ExecParameter;
use sylvia_engine::exec::{execute_tool, Combat, ExecTool, MemoryStateBridge, ToolHost};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::expr::ExecutionBudget;
use sylvia_engine::ruleset::schema_validator::validate_ruleset;
use sylvia_engine::Dice;

const NAMESPACE: &str = "dry-run-test";

struct Host {
    tools: HashMap<String, ExecTool>,
    ledger: Ledger,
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
    fn ledger(&self) -> Option<&Ledger> {
        Some(&self.ledger)
    }
}

fn runner() -> Json {
    json!({
        "id": "runner", "map_id": "field", "position": [2.5, 2.5, 0.0],
        "footprint": {"kind": "box", "half_extents": [0.4, 0.4]}, "height": 1.8, "facing": [1, 0],
        "active": true, "movement": "blocking", "visibility": "opaque",
        "metadata": {"player": {"label": "Runner", "kind": "unit"}},
    })
}

/// The field with the runner `x` along it, after so many changes.
fn scene(revision: u32, x: f64) -> Json {
    let mut runner = runner();
    runner["position"] = json!([x, 2.5, 0.0]);
    json!({
        "format": 1,
        "map": {
            "id": "field", "revision": revision, "bounds": {"min": [0, 0, 0], "max": [20, 20, 10]},
            "grid": {"cell_size": 1, "unit": "m", "origin": [0, 0]},
            "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 10}],
        },
        "geometry": [], "entities": [runner], "zones": [], "terrain": [],
    })
}

fn state() -> Json {
    json!({
        "state": {"bell": 0, "areas": {}, "names": ["one", "two"], "scene": scene(0, 2.5), "scene_ahead": scene(1, 8.5)},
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

/// A required input of a kind.
fn input(name: &str, kind: &str) -> ExecParameter {
    ExecParameter {
        name: Value::str(name),
        kind: Value::str(kind),
        resolve: Value::None,
        required: Value::Bool(true),
        default: Value::None,
        enum_values: Value::None,
        minimum: Value::None,
        maximum: Value::None,
        min_items: Value::None,
        max_items: Value::None,
        unique_items: Value::None,
        from_state: Value::None,
    }
}

/// Runs `effects` with rules to call that refuse, roll, take a number, cost stamina, begin a turn, end
/// a fight or can't tell whether they may run; the error, if any, and the bridge after it.
fn run(effects: Json) -> (Option<String>, MemoryStateBridge) {
    run_as(effects, &ExecutionBudget::default())
}

fn run_as(effects: Json, budget: &ExecutionBudget) -> (Option<String>, MemoryStateBridge) {
    run_all(effects, json!([]), budget)
}

/// With one more rule, `looks`, which is given a creature as `who`.
fn run_with(effects: Json, looks: Json) -> (Option<String>, MemoryStateBridge) {
    run_all(effects, looks, &ExecutionBudget::default())
}

fn run_all(effects: Json, looks: Json, budget: &ExecutionBudget) -> (Option<String>, MemoryStateBridge) {
    let refuses = json!([
        {"set": {"field": "state.bell", "value": "state.bell + 10"}},
        {"require": {"condition": "false", "error": "The gate is shut."}},
    ]);
    let rolls = json!([
        {"condition": "state.bell == 0", "set": {"field": "_quiet", "value": "true"}},
        {"dice": {"expression": "1d6"}, "store_as": "_die"},
    ]);
    let mut counts = tool("counts", json!([{"set": {"field": "state.bell", "value": "steps"}}]));
    counts.parameters = vec![input("steps", "integer")];
    let ring = json!([{"set": {"field": "state.bell", "value": "state.bell + 1"}}]);
    let mut costs = tool("costs", ring.clone());
    costs.parameters = vec![input("who", "string")];
    costs.spends = serde_json::from_value(json!([{"resource": "stamina", "amount": 1, "holder": "who"}]))
        .expect("a cost");
    let mut dawn = tool("dawn", ring.clone());
    dawn.parameters = vec![input("who", "string")];
    let mut wakes = tool("wakes", json!([{"call": "dawn", "params": {"who": "who"}}]));
    wakes.parameters = vec![input("who", "string")];
    let dusk = tool("dusk", ring.clone());
    let mut doubtful = tool("doubtful", ring);
    doubtful.pre_conditions = Value::from_json(&json!([
        {"condition": "false", "error": "The gate is shut."},
        {"condition": "1 // 0 == 1", "error": "Nobody can tell."},
    ]));
    let of_who = |name: &str, effects: Json| {
        let mut rule = tool(name, effects);
        rule.parameters = vec![ExecParameter { resolve: Value::str("entity"), ..input("who", "creature") }];
        rule
    };
    let tires = of_who("tires", json!([{"set": {"field": "who.stamina", "value": "0"}}]));
    let tells = of_who("tells", json!([{"set": {"field": "state.told", "value": "who.stamina"}}]));
    let stamina = json!({"stamina": {"label": "Stamina", "kind": "runner", "field": "stamina"}});
    let ledger = Ledger {
        resources: serde_json::from_value(stamina).expect("a resource"),
        turn_start: BTreeMap::from([("dawn".into(), TurnHolder { holder: "who".into(), kind: None })]),
        fight_end: vec!["dusk".into()],
    };
    let rules = [tool("main", effects), tool("refuses", refuses), tool("rolls", rolls)];
    let host = Host {
        tools: rules
            .into_iter()
            .chain([counts, costs, dawn, wakes, dusk, doubtful, tires, tells, of_who("looks", looks)])
            .map(|tool| (tool.name.clone(), tool))
            .collect(),
        ledger,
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
        Some(budget),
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
    json!({
        "spatial_mutation": {
            "scene": "state.scene", "map_id": "field", "expected_revision": "{state.scene.map.revision}",
            "target": {"kind": "entity", "id": "runner"}, "patch": {"position": [8.5, 2.5, 0.0]},
        },
        "store_as": "_moved",
    })
}

/// The field as it will be when the runner has gone on.
fn a_later_field() -> Json {
    json!({"set": {"field": "state.scene", "value": "state.scene_ahead"}})
}

#[test]
fn steps_that_nothing_refuses_hand_on_names_and_save_nothing() {
    let (error, bridge) = run(json!([
        {"dry_run": {
            "do": [
                {"set": {"field": "state.bell", "value": "1"}},
                {"set": {"field": "combat.round", "value": "7"}},
                {"set": {"field": "_kept", "value": "state.bell + combat.round"}},
            ],
            "on_refusal": [{"set": {"field": "_kept", "value": "99"}}],
        }},
        // The name keeps what the look found; the counts are read as they are.
        {"set": {"field": "state.told", "value": ["_kept", "state.bell", "combat.round"]}},
    ]));
    assert_eq!(error, None);
    let changed = changed(&bridge);
    assert_eq!((&changed["state"]["told"], &changed["state"]["bell"]), (&json!([8, 0, 1]), &json!(0)));
    assert!(!changed.contains_key("combat"), "the fight is as it was: {changed:?}");
}

/// The rule reads a creature again as it is, not as a look left it.
#[test]
fn a_creature_is_as_it_was_to_the_rule_that_looked() {
    for ending in [json!({"set": {"field": "_way", "value": "1"}}), refusal()] {
        let (error, bridge) = run(json!([
            {"set": {"field": "_seen", "value": "0"}},
            {"dry_run": {"do": [{"call": "tires", "params": {"who": "runner"}}, ending]}},
            {"call": "tells", "params": {"who": "runner"}},
        ]));
        assert_eq!(error, None);
        assert_eq!(changed(&bridge)["state"]["told"], json!(5));
    }
    let look = json!([
        {"dry_run": {"do": [
            {"set": {"field": "who.stamina", "value": "1"}},
            {"set": {"field": "_seen", "value": "who.stamina"}},
        ]}},
        {"set": {"field": "state.seen", "value": "_seen"}},
        {"set": {"field": "state.told", "value": "who.stamina"}},
    ]);
    let (error, bridge) = run_with(json!([{"call": "looks", "params": {"who": "runner"}}]), look);
    assert_eq!(error, None);
    let changed = changed(&bridge);
    assert_eq!((&changed["state"]["seen"], &changed["state"]["told"]), (&json!(1), &json!(5)));
    assert!(!changed.contains_key("entities"), "{changed:?}");
}

/// A name can outlive the row it is of. Reading that row is then a mistake, never another row.
#[test]
fn a_row_added_inside_is_gone_after_it() {
    let look = json!({"dry_run": {"do": [
        {"set": {"field": "_area", "value": "'mist'"}},
        {"set": {"field": "state.areas.mist", "value": {"wide": 20}}},
        {"set": {"field": "_wide", "value": "state.areas[_area].wide"}},
    ]}});
    let smoke = json!({"set": {"field": "state.areas.smoke", "value": {"wide": 5}}});
    let (error, bridge) = run(json!([
        look, smoke, {"set": {"field": "state.told", "value": ["_wide", "_area in state.areas"]}},
    ]));
    assert_eq!(error, None);
    let changed = changed(&bridge);
    assert_eq!(changed["state"]["told"], json!([20, false]));
    assert_eq!(changed["state"]["areas"], json!({"smoke": {"wide": 5}}));

    let read = json!({"require": {"condition": "state.areas[_area].wide > 0", "error": "No area."}});
    let (error, _) = run(json!([look, smoke, read]));
    assert!(error.is_some(), "the other area isn't read for it");
}

#[test]
fn a_refused_step_leaves_nothing_behind_and_the_other_steps_run() {
    let (error, bridge) = run(json!([
        {"set": {"field": "_way", "value": "'before'"}},
        {"dry_run": {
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
        {"dry_run": {"do": [{"call": "refuses"}]}},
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
        {"dry_run": {"do": [a_later_field(), far_end("_there"), refusal()]}},
        far_end("_last"),
        {"set": {"field": "state.told", "value": "_last.distance == _first.distance"}},
    ]));
    assert_eq!(error, None);
    let changed = changed(&bridge);
    assert_eq!(changed["state"]["told"], json!(true));
    assert_eq!(changed["state"]["scene"], scene(0, 2.5), "the runner never left");
    let asked: Vec<&Json> = bridge.spatial().evidence().iter().map(|row| &row["operation"]).collect();
    assert_eq!(asked, [&json!("sweep"), &json!("sweep")], "the question asked inside stays on record");
}

#[test]
fn a_step_after_a_refusal_can_move_the_same_body() {
    let (error, bridge) = run(json!([
        {"dry_run": {"do": [a_later_field(), refusal()], "on_refusal": [steps_away()]}},
    ]));
    assert_eq!(error, None);
    let changed = changed(&bridge);
    assert_eq!(changed["state"]["scene"]["entities"][0]["position"], json!([8.5, 2.5, 0.0]));
    assert_eq!(changed["state"]["scene"]["map"]["revision"], json!(1), "one move is one revision");
}

#[test]
fn a_mistake_in_the_ruleset_still_fails_the_action() {
    let dry_run = |step: Json| {
        run(json!([
            {"dry_run": {"do": [step], "on_refusal": [{"set": {"field": "state.bell", "value": "99"}}]}},
        ]))
        .0
        .expect("the action fails")
    };
    let missing = dry_run(json!({"call": "nothing_by_this_name"}));
    assert!(missing.contains("nothing_by_this_name"), "{missing}");
    let wrong = dry_run(json!({"call": "counts", "params": {"steps": "many"}}));
    assert!(wrong.contains("Parameter validation failed"), "{wrong}");
    // One condition says no, and nobody can tell what the other says.
    let doubtful = dry_run(json!({"call": "doubtful"}));
    assert!(doubtful.contains("Pre-condition evaluation error"), "{doubtful}");
    let outside = run(json!([{"call": "doubtful"}])).0.expect("it refuses");
    assert_eq!(outside, "The gate is shut.", "outside a dry run it is told as before");
}

/// A rule called from another never pays its own cost, in a dry run or out of one.
#[test]
fn a_called_rules_cost_is_not_paid() {
    let call = json!({"call": "costs", "params": {"who": "'runner'"}});
    let rang = json!({"set": {"field": "_rang", "value": "state.bell"}});
    for steps in [json!([call, rang]), json!([{"dry_run": {"do": [call, rang]}}])] {
        let mut steps = steps;
        steps.as_array_mut().expect("steps").push(json!({"set": {"field": "state.told", "value": "_rang"}}));
        let (error, bridge) = run(steps);
        assert_eq!(error, None);
        let changed = changed(&bridge);
        assert_eq!(changed["state"]["told"], json!(1), "it ran");
        assert!(!changed.contains_key("entities"), "the runner's stamina is as it was: {changed:?}");
    }
}

/// A turn begins for good, and what comes back with it can't be looked at first: however deep the rule
/// that begins it, the action fails, and nothing takes it for a refusal.
#[test]
fn no_turn_begins_inside() {
    let who = json!({"who": "'runner'"});
    for rule in ["dawn", "wakes"] {
        let (error, bridge) = run(json!([{"dry_run": {
            "do": [{"call": rule, "params": who}],
            "on_refusal": [{"set": {"field": "state.bell", "value": "99"}}],
        }}]));
        assert!(error.is_some_and(|error| error.contains("unavailable inside a dry run")), "{rule}");
        assert!(changed(&bridge).is_empty(), "{rule}: {:?}", changed(&bridge));
    }
}

/// A rule that ends a fight gives everyone's turn back too.
#[test]
fn no_fight_ends_inside() {
    let (error, bridge) = run(json!([{"dry_run": {
        "do": [{"call": "dusk"}],
        "on_refusal": [{"set": {"field": "state.bell", "value": "99"}}],
    }}]));
    assert!(error.is_some_and(|error| error.contains("unavailable inside a dry run")));
    assert!(changed(&bridge).is_empty(), "{:?}", changed(&bridge));
    assert_eq!(run(json!([{"call": "dusk"}])).0, None, "outside it the same rule runs");
}

/// An action keeps the answers of 128 map questions, those of its dry runs among them. One more fails it.
#[test]
fn an_action_asks_the_map_so_many_questions() {
    for (questions, fails) in [(128, false), (129, true)] {
        let places: Vec<f64> = (0..questions).map(|place| 3.0 + f64::from(place) / 10.0).collect();
        let sweep = json!({
            "spatial_query": {
                "scene": "state.scene", "operation": "sweep",
                "query": {
                    "map_id": "field", "moving_entity_id": "runner", "destination": "{_there}",
                    "include_entities": true,
                },
            },
            "store_as": "_way",
        });
        let (error, bridge) = run(json!([
            {"set": {"field": "_places", "value": places}},
            {"for_each": {"collection": "_places", "as": "_place", "do": [
                {"set": {"field": "_there", "value": ["_place", 2.5, 0.0]}},
                {"dry_run": {"do": [sweep], "on_refusal": [{"set": {"field": "state.bell", "value": "99"}}]}},
            ]}},
        ]));
        match error {
            Some(error) => assert!(fails && error.contains("exceeds the action limit"), "{error}"),
            None => assert!(!fails),
        }
        assert_eq!(bridge.spatial().evidence().len(), 128);
        assert!(changed(&bridge).is_empty(), "no refusal");
    }
}

#[test]
fn a_list_that_grew_inside_is_as_long_as_it_was() {
    let more = json!({"list_push": {"list": "_rows", "value": "'more'"}});
    let (error, bridge) = run(json!([
        {"set": {"field": "_rows", "value": "state.names"}},
        {"for_each": {"collection": "_rows", "as": "_row", "do": [
            {"dry_run": {"do": [more, refusal()]}},
            {"set": {"field": "state.bell", "value": "state.bell + 1"}},
        ]}},
    ]));
    assert_eq!(error, None);
    assert_eq!(changed(&bridge)["state"]["bell"], json!(2), "one for each name there was");
}

#[test]
fn a_dry_run_inside_another_leaves_its_limits_on() {
    let inner = |on_refusal: Json| json!({"dry_run": {"do": [refusal()], "on_refusal": [on_refusal]}});
    let told = json!({"set": {"field": "_told", "value": "'inner'"}});
    for (steps, expected) in [
        (json!([inner(told.clone())]), "inner"),
        // The outer one takes back both.
        (json!([inner(told.clone()), refusal()]), "none"),
    ] {
        let (error, bridge) = run(json!([
            {"set": {"field": "_told", "value": "'none'"}},
            {"dry_run": {"do": steps}},
            {"set": {"field": "state.told", "value": "_told"}},
        ]));
        assert_eq!(error, None);
        assert_eq!(changed(&bridge)["state"]["told"], json!(expected));
    }

    let rolls = json!({"call": "rolls"});
    for steps in [json!([inner(told), rolls]), json!([inner(rolls.clone())])] {
        let budget = ExecutionBudget::default();
        let (error, _) = run_as(json!([{"dry_run": {"do": steps}}]), &budget);
        assert!(error.is_some_and(|error| error.contains("unavailable inside a dry run")));
        assert!(!budget.dry_run.get(), "a mistake ends the limits too");
    }
}

/// Otherwise a refused try could be rolled again, and a blow struck on the way would be taken back.
/// What the map answers inside is kept, so a body can't be moved there either: the move would be
/// taken back and its evidence would stay.
#[test]
fn the_steps_may_only_look() {
    for step in [
        json!({"dice": {"expression": "1d6"}, "store_as": "_die"}),
        json!({"save_throw": {}}),
        json!({"apply_damage": {}}),
        json!({"heal": {}}),
        json!({"request_choice": {}}),
        json!({"create_entity": {"id": "'stranger'", "value": {"stamina": 1}}}),
        json!({"increment": {"field": "state.bell", "amount": 1}}),
        json!({"decrement": {"field": "state.bell", "amount": 1}}),
        json!({"set_participant": {}}),
        json!({"clock_create": {}}),
        json!({"defer": {}}),
        json!({"advance_time": {}}),
        json!({"publish": {}}),
        json!({"narrate": "Something happens."}),
        json!({"call": "rolls"}),
        steps_away(),
    ] {
        let (error, bridge) = run(json!([
            {"dry_run": {
                "do": [{"set": {"field": "_way", "value": "1"}}, step],
                "on_refusal": [{"set": {"field": "state.bell", "value": "99"}}],
            }},
        ]));
        let error = error.unwrap_or_default();
        assert!(error.contains("unavailable inside a dry run"), "{step}: {error}");
        assert!(!changed(&bridge).contains_key("state"), "{step}: a mistake is no refusal");
    }
}

#[test]
fn the_same_steps_run_after_it() {
    let (error, bridge) = run(json!([
        {"dry_run": {"do": [{"call": "refuses"}], "on_refusal": [{"call": "rolls"}, steps_away()]}},
        {"dry_run": {"do": [{"set": {"field": "_clear", "value": "true"}}]}},
        {"condition": "_clear == true", "call": "rolls"},
    ]));
    assert_eq!(error, None);
    assert_eq!(changed(&bridge)["state"]["scene"]["entities"][0]["position"], json!([8.5, 2.5, 0.0]));
}

#[test]
fn a_check_before_an_action_may_make_a_dry_run() {
    let budget = ExecutionBudget { preflight_only: true, ..ExecutionBudget::default() };
    let steps = json!([
        {"dry_run": {"do": [{"call": "refuses"}], "on_refusal": [{"set": {"field": "state.told", "value": "1"}}]}},
    ]);
    let (error, bridge) = run_as(steps, &budget);
    assert_eq!(error, None);
    let changed = changed(&bridge);
    assert_eq!((&changed["state"]["told"], &changed["state"]["bell"]), (&json!(1), &json!(0)));
    let (error, _) =
        run_as(json!([{"dry_run": {"do": [refusal()], "on_refusal": [{"call": "rolls"}]}}]), &budget);
    assert!(error.is_some_and(|error| error.contains("during a deterministic preflight")));
}

/// What the ruleset check says about a ruleset whose bell is rung by `steps`.
fn problems(steps: Json) -> Vec<String> {
    let ruleset = json!({
        "ruleset": {"name": "Bells", "version": "1.0.0"},
        "tools": {
            "ring": {"description": "Ring the bell.", "parameters": [], "effects": steps},
            "swing": {"description": "Swing it.", "parameters": [], "effects": [
                {"set": {"field": "_far", "value": "2"}}, {"call": "swing_harder"},
            ]},
            "swing_harder": {"description": "Swing it hard.", "parameters": [], "effects": [
                {"dice": {"expression": "1d6"}, "store_as": "_die"}, {"call": "swing"},
            ]},
            "listen": {"description": "Listen to it.", "parameters": [], "effects": [
                {"condition": "state.bell > 3", "call": "swing"},
            ]},
        },
    });
    validate_ruleset(&ruleset.to_string()).expect("it loads")
}

#[test]
fn a_ruleset_check_reads_the_steps_inside() {
    let dry_run = |inner: Json| {
        problems(json!([{"dry_run": {"do": [inner], "on_refusal": [{"log": {"message": "Quiet."}}]}}]))
    };
    let right = dry_run(json!({"set": {"field": "state.bell", "value": "1"}}));
    let wrong =
        dry_run(json!({"set": {"field": "state.bell", "value": "1"}, "sort": {"collection": "state.bells"}}));
    assert_eq!(wrong.len(), right.len() + 1, "right: {right:?}, wrong: {wrong:?}");
}

#[test]
fn a_ruleset_check_names_a_step_that_does_more_than_look() {
    let new = |inner: Json| {
        let known = problems(json!([{"set": {"field": "_way", "value": "1"}}]));
        let dry_run = json!([
            {"condition": "true", "on_true": [{"dry_run": {"do": [inner]}}], "on_false": []},
        ]);
        let found: Vec<String> =
            problems(dry_run).into_iter().filter(|problem| !known.contains(problem)).collect();
        found
    };
    let rolls = "Tool 'ring': a dry run can't run 'dice'. Its 'do' steps may only look; do it after the \
                 dry run";
    let die = json!({"dice": {"expression": "1d6"}, "store_as": "_die"});
    assert_eq!(new(die.clone()), [rolls]);
    assert_eq!(
        new(json!({"for_each": {"collection": "state.bells", "as": "_bell", "do": [die]}})),
        [rolls],
        "however deep it is written"
    );
    let calls = "Tool 'ring': a dry run can't call 'swing', because 'swing_harder' always runs 'dice'. \
                 Its 'do' steps may only look; call it after the dry run";
    assert_eq!(new(json!({"call": "swing"})), [calls]);
    let none: [&str; 0] = [];
    assert_eq!(new(json!({"call": "listen"})), none, "a roll it may never reach is refused as it runs");
}
