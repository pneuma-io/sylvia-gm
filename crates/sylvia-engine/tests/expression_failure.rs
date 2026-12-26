//! What a value a rule can't work out gives. Text that reads a name its rule has is a formula, and a
//! formula that fails, or that names something never set, gives nothing: the action goes on and the
//! value is recorded with its rule and reason. Any other text is itself. Also: expressions and their
//! string literals have no length limit.

use serde_json::{json, Value as Json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use sylvia_base::yaml::Data;
use sylvia_engine::exec::context::NestedMode;
use sylvia_engine::exec::{execute_tool, Combat, ExecTool, FailedValue, ToolHost, ToolResult};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::expr::ExecutionBudget;
use sylvia_engine::ruleset::authoring_shape::runtime_authoring_shape_errors;
use sylvia_engine::ruleset::expression_names::tool_names;
use sylvia_engine::Dice;

/// A small ruleset of a harbour: nothing here is a real one's.
struct Harbour {
    tools: HashMap<String, ExecTool>,
    names: BTreeMap<String, Arc<BTreeSet<String>>>,
    nothing: Value,
    definitions: Value,
}

impl ToolHost for Harbour {
    fn tool(&self, name: &str) -> Option<&ExecTool> {
        self.tools.get(name)
    }
    fn ruleset_config(&self) -> &Value {
        &self.nothing
    }
    fn definitions(&self) -> &Value {
        &self.definitions
    }
    fn tool_names(&self, tool: &str) -> Option<Arc<BTreeSet<String>>> {
        self.names.get(tool).cloned()
    }
}

fn harbour(tools: &Json) -> Harbour {
    let source: Data = sylvia_base::yaml::safe_load(&json!({ "tools": tools }).to_string())
        .expect("JSON is YAML")
        .to_data()
        .expect("data")
        .expect("a value");
    let field = |tool: &Json, key: &str| Value::from_json(tool.get(key).unwrap_or(&Json::Null));
    Harbour {
        tools: tools
            .as_object()
            .unwrap()
            .iter()
            .map(|(name, tool)| {
                let exec = ExecTool {
                    name: name.clone(),
                    parameters: Vec::new(),
                    pre_conditions: field(tool, "pre_conditions"),
                    effects: field(tool, "effects"),
                    range: Value::None,
                    spends: None,
                    refuses_failed_values: tool.get("failed_values") == Some(&json!("refuse")),
                };
                (name.clone(), exec)
            })
            .collect(),
        names: tool_names(&source),
        nothing: Value::None,
        definitions: Value::from_json(&json!({"home_ports": {"Gull": "Saltmouth"}})),
    }
}

/// Runs the tool `hail` of `tools` with `mood` given as "calm": its result and what it couldn't work
/// out.
fn run_all(tools: Json) -> (ToolResult, Vec<FailedValue>) {
    let mut params = Dict::new();
    params.insert("mood".into(), Value::str("calm"));
    let budget = ExecutionBudget::default();
    let result = execute_tool(
        "hail",
        &params,
        &harbour(&tools),
        None,
        Combat::own(Dict::new()),
        Some(&budget),
        &mut Dice::new(),
        None,
        None,
        NestedMode::Package,
    )
    .expect("the tool runs to a result");
    (result, budget.failed_values.into_inner())
}

fn run(effects: Json) -> (ToolResult, Vec<FailedValue>) {
    run_all(json!({"hail": {"parameters": [{"name": "mood"}], "effects": effects}}))
}

/// The value the tool stored as its output.
fn out(result: &ToolResult) -> Value {
    assert!(result.success, "the call succeeds: {:?}", result.error);
    result.context.get("_out").cloned().expect("the output is set")
}

fn set(field: &str, value: &str) -> Json {
    json!({"set": {"field": field, "value": value}})
}

/// `value` as a `set` gives it, with nothing recorded.
fn plainly(value: &str) -> Value {
    let (result, failed) = run(json!([set("_out", value)]));
    assert_eq!(failed, []);
    out(&result)
}

/// `value` gives nothing, and the record says why.
fn failed(effects: Json, value: &str, reason: &str) -> FailedValue {
    let (result, failed) = run(effects);
    assert_eq!(out(&result), Value::None);
    let [only] = &failed[..] else { panic!("one failure, not {failed:?}") };
    assert_eq!((only.rule.as_str(), only.value.as_str()), ("hail", value));
    assert!(only.reason.contains(reason), "{:?} says {reason:?}", only.reason);
    only.clone()
}

#[test]
fn text_that_reads_no_name_of_its_rule_is_itself() {
    for text in ["hostile", "two words", "fire-bolt", "tc01", "storm or calm", "deck.rail"] {
        assert_eq!(plainly(text), Value::str(text));
    }
    // A word with hyphens isn't a subtraction because one part is also a name.
    for text in ["holder-state", "combat-medic", "state-2", "mood-ring", "2nd-mood"] {
        assert_eq!(plainly(text), Value::str(text));
    }
    assert_eq!(plainly("mood"), Value::str("calm"));
    assert_eq!(plainly("'mood'"), Value::str("mood"));
    assert_eq!(plainly("mood == 'calm'"), Value::Bool(true));
}

#[test]
fn a_name_set_later_or_only_compared_is_a_name_the_rule_has() {
    failed(json!([set("_out", "_wind"), set("_wind", "'north'")]), "_wind", "'_wind' was never set");
    let compared = json!([
        {"condition": "_tide == null", "on_true": [], "on_false": []},
        set("_out", "_tide"),
    ]);
    failed(compared, "_tide", "'_tide' was never set");
    assert_eq!(plainly("_tide"), Value::str("_tide"));
}

#[test]
fn a_subtraction_without_spaces_is_a_formula() {
    let steps = |value| {
        let each = json!({"for_each": {"collection": "_all", "as": "gusts", "do": [set("_out", value)]}});
        json!([set("_wind", "9"), {"set": {"field": "_all", "value": [4]}}, each])
    };
    for (value, gives) in [("_wind-2", 7), ("_wind-gusts-1", 4), ("9-gusts", 5)] {
        let (result, failed) = run(steps(value));
        assert_eq!((out(&result), failed), (Value::Int(gives), vec![]));
    }
    failed(steps("_wind-_lull"), "_wind-_lull", "");
}

#[test]
fn a_formula_that_fails_gives_nothing_and_the_action_goes_on() {
    failed(json!([set("_out", "mood * 2 - mood")]), "mood * 2 - mood", "");
    failed(
        json!([set("_out", "definitions.home_ports[mood]")]),
        "definitions.home_ports[mood]",
        "Mapping key 'calm' is unavailable",
    );
    // A formula may give null of its own accord.
    assert_eq!(plainly("if(mood == 'calm', null, 1)"), Value::None);
}

#[test]
fn the_player_is_told_only_when_the_step_does_more_than_keep_its_own_name() {
    let kept = failed(json!([set("_out", "mood - 1")]), "mood - 1", "");
    assert!(!kept.felt);
    let saved = json!([{"set": {"field": "combat.weather", "value": "mood - 1"}}, {"set": {"field": "_out", "value": null}}]);
    assert!(failed(saved, "mood - 1", "").felt);
}

#[test]
fn a_nested_rules_failure_is_recorded_under_its_own_name() {
    let (result, failed) = run_all(json!({
        "hail": {"parameters": [{"name": "mood"}], "effects": [{"call": "signal", "params": {"flag": "red"}}]},
        "signal": {"parameters": [{"name": "flag"}], "effects": [set("_shown", "flag - 1")]},
    }));
    assert!(result.success);
    assert_eq!(failed.iter().map(|one| one.rule.as_str()).collect::<Vec<_>>(), ["signal"]);
}

/// A run refused whole: its result says what couldn't be worked out, and the budget says it was refused.
fn refused(tools: Json, value: &str) {
    let mut params = Dict::new();
    params.insert("mood".into(), Value::str("calm"));
    let budget = ExecutionBudget::default();
    let (host, mut dice) = (harbour(&tools), Dice::new());
    let combat = Combat::own(Dict::new());
    let mode = NestedMode::Package;
    let result =
        execute_tool("hail", &params, &host, None, combat, Some(&budget), &mut dice, None, None, mode)
            .expect("the tool runs to a result");
    assert!(!result.success);
    let error = result.error.expect("a reason");
    assert!(error.contains(value), "{error:?} names {value:?}");
    assert!(budget.refused_failed_value.get());
}

#[test]
fn a_tool_that_declares_it_is_refused_whole() {
    let effects = json!([set("state.berth", "definitions.home_ports['Heron']")]);
    refused(
        json!({"hail": {"failed_values": "refuse", "parameters": [{"name": "mood"}], "effects": effects}}),
        "definitions.home_ports['Heron']",
    );
    // What it calls is part of it, and a strict tool stays strict when another calls it.
    let call = json!([{"call": "moor", "params": {}}, set("_out", "mood")]);
    let moor = json!([set("state.berth", "definitions.home_ports['Heron']")]);
    for (hail, inner) in [("refuse", Json::Null), ("", json!("refuse"))] {
        refused(
            json!({
                "hail": {"failed_values": hail, "parameters": [{"name": "mood"}], "effects": call},
                "moor": {"failed_values": inner, "effects": moor},
            }),
            "moor: definitions.home_ports['Heron']",
        );
    }
}

/// A value kept in one of the rule's own names refuses when a step reads that name, in the rule or in
/// the one that called it, and not before.
#[test]
fn a_gap_nothing_reads_refuses_no_action() {
    let gap = set("_berth", "definitions.home_ports['Heron']");
    let strict = |effects: Json| json!({"failed_values": "refuse", "parameters": [{"name": "mood"}], "effects": effects});
    let goes_ahead = |tools: Json| {
        let (result, failed) = run_all(tools);
        assert_eq!(out(&result), Value::str("calm"), "{:?}", result.error);
        assert_eq!(failed.len(), 1, "still recorded: {failed:?}");
    };
    let read = "definitions.home_ports['Heron']";

    goes_ahead(json!({"hail": strict(json!([gap, set("_out", "mood")]))}));
    // Set again before it is read, or read by a formula that says what stands in for it.
    goes_ahead(json!({"hail": strict(json!([gap, set("_berth", "mood"), set("_out", "_berth")]))}));
    goes_ahead(json!({"hail": strict(json!([gap, set("_out", "value_or(_berth, mood)")]))}));
    // The same through a choice made with good values, and through another `value_or`.
    for value in ["value_or(if(mood == 'calm', _berth, 1), mood)", "value_or(value_or(_berth, null), mood)"] {
        goes_ahead(json!({"hail": strict(json!([gap, set("_out", value)]))}));
    }
    // A loop whose body empties the very list it grew has nothing left to read.
    let grown = json!([
        {"set": {"field": "_rows", "value": ["mood"]}},
        {"for_each": {"collection": "_rows", "as": "_one", "do": [
            {"list_push": {"list": "_rows", "value": "definitions.home_ports['Heron']"}},
            {"set": {"field": "_rows", "value": []}},
        ]}},
        set("_out", "mood"),
    ]);
    goes_ahead(json!({"hail": strict(grown)}));

    let readers = [
        json!([gap, {"require": {"condition": "_berth == null", "error": "Taken."}}]),
        json!([gap, set("_next", "_berth"), {"publish": {"fields": {"berth": "_next"}}}]),
        json!([gap, {"for_each": {"collection": "_berth", "as": "_one", "do": []}}]),
        json!([{"list_push": {"list": "_rows", "value": read}}, set("state.rows", "_rows")]),
    ];
    for effects in readers {
        refused(json!({"hail": strict(effects)}), read);
    }

    // A called rule has names of its own; one it hands over is the caller's from then on.
    let moor = json!({"effects": [gap]});
    let own = json!([set("_berth", "mood"), {"call": "moor", "params": {}}, set("_out", "_berth")]);
    goes_ahead(json!({"hail": strict(own), "moor": moor}));
    let call = json!({"call": "moor", "params": {}, "export_context": {"_theirs": "_berth"}});
    goes_ahead(json!({"hail": strict(json!([call, set("_out", "mood")])), "moor": moor}));
    refused(json!({"hail": strict(json!([call, set("state.berth", "_theirs")])), "moor": moor}), read);
}

/// A called rule that goes a way which never sets a name its caller asks for hands back nothing. The
/// action goes on, the record names both rules, and a strict action is refused once a step reads it.
#[test]
fn a_name_handed_back_but_never_set_is_empty_and_recorded() {
    let moor = json!({"parameters": [{"name": "ship"}], "effects": [
        {"condition": "ship == 'Heron'", "on_true": [set("_berth", "3")]},
    ]});
    let harbour = |ship: &str, declared: &str, read: &str| {
        let call = json!({"call": "moor", "params": {"ship": ship}, "export_context": {"_theirs": "_berth"}});
        json!({
            "hail": {"failed_values": declared, "parameters": [{"name": "mood"}],
                "effects": [call, set("state.berth", read), set("_out", "mood")]},
            "moor": moor,
        })
    };
    let recorded = |(result, failed): (ToolResult, Vec<FailedValue>)| {
        assert_eq!(out(&result), Value::str("calm"));
        let [only] = &failed[..] else { panic!("one gap, not {failed:?}") };
        assert_eq!((only.rule.as_str(), only.value.as_str()), ("hail", "_berth"));
        assert_eq!(only.reason, "'moor' never set it");
        assert!(!only.felt, "it went into one of the action's own names");
    };
    recorded(run_all(harbour("Gull", "", "_theirs")));
    // The name was set on the way this ship takes.
    let (result, failed) = run_all(harbour("Heron", "refuse", "_theirs"));
    assert_eq!((out(&result), failed), (Value::str("calm"), Vec::new()));
    // A strict action goes ahead while nothing reads the name, or the reader says what stands in for it.
    recorded(run_all(harbour("Gull", "refuse", "mood")));
    recorded(run_all(harbour("Gull", "refuse", "value_or(_theirs, 0)")));
    refused(harbour("Gull", "refuse", "_theirs"), "_berth");
}

/// Whatever step or formula reads a failed value, a strict action saves nothing made of it.
#[test]
fn every_kind_of_read_refuses_a_strict_action() {
    let read = "definitions.home_ports['Heron']";
    let gap = set("_berth", read);
    let rows = json!({"set": {"field": "_rows", "value": []}});
    let push = json!({"list_push": {"list": "_rows", "value": read}});
    let saves = |name: &str| set("state.saved", name);
    let readers = [
        (
            "another name for the grown list",
            json!([
            rows, {"list_push": {"list": "_rows", "value": read}, "store_as": "_all"}, saves("_all")]),
        ),
        (
            "an item taken off it",
            json!([
            rows, push, {"list_pop": {"list": "_rows"}, "store_as": "_one"}, saves("_one")]),
        ),
        ("two names for one list", json!([rows, set("_copy", "_rows"), push, saves("_copy")])),
        (
            "a record that holds the list",
            json!([rows, {"set": {"field": "_copy", "value": {"rows": "_rows", "age": 3}}}, push, saves("_copy.rows")]),
        ),
        ("a name written with a placeholder", json!([set("_{mood}", read), saves("_calm")])),
        ("a comparison inside value_or", json!([gap, saves("value_or(_berth == 3, true)")])),
        ("a denial inside value_or", json!([gap, saves("value_or(_berth != 3, false)")])),
        ("a list with a gap, inside value_or", json!([rows, push, saves("value_or(_rows, 0)")])),
        (
            "a choice made with it, inside value_or",
            json!([gap, saves("value_or(if(_berth == 3, 5, null), 0)")]),
        ),
        (
            "a choice made with a list with a gap, inside value_or",
            json!([rows, push, saves("value_or(if(len(_rows) > 0, null, 5), 0)")]),
        ),
        (
            "a loop its body makes longer",
            json!([
            {"set": {"field": "_rows", "value": ["mood"]}},
            {"for_each": {"collection": "_rows", "as": "_one", "do": [
                {"condition": "_one == mood", "on_true": [push]}, saves("_one")]}}]),
        ),
        (
            "a list that was already published",
            json!([
            rows, {"publish": {"fields": {"rows": "_rows"}}}, push]),
        ),
        (
            "the part of a record that failed",
            json!([
            {"set": {"field": "_ship", "value": {"berth": read, "crew": 3}}}, saves("_ship.berth")]),
        ),
        (
            "a record with such a part",
            json!([
            {"set": {"field": "_ship", "value": {"berth": read, "crew": 3}}}, saves("_ship")]),
        ),
        (
            "a called rule's result",
            json!([
            {"call": "moor", "params": {}, "store_as": "_moored"}, saves("_moored.context._berth")]),
        ),
    ];
    for (kind, effects) in readers {
        let tools = json!({
            "hail": {"failed_values": "refuse", "parameters": [{"name": "mood"}], "effects": effects},
            "moor": {"effects": [gap]},
        });
        let (result, failed) = run_all(tools);
        assert!(!result.success, "{kind} is a read");
        assert_eq!(failed.iter().map(|one| one.value.as_str()).collect::<Vec<_>>(), [read], "{kind}");
    }
}

/// A name that has since been given a good value is good, whatever step gave it, and so is every part of
/// a record but the one that failed.
#[test]
fn a_strict_action_goes_ahead_once_the_name_has_a_good_value() {
    let read = "definitions.home_ports['Heron']";
    let gap = set("_berth", read);
    let givers = [
        ("a die", json!({"dice": {"expression": "1d6"}, "store_as": "_berth"})),
        (
            "a table",
            json!({"table_lookup": {"table": "definitions.home_ports", "key": "Gull"}, "store_as": "_berth"}),
        ),
        (
            "a loop",
            json!({"for_each": {"collection": "_ports", "as": "_berth", "do": [set("state.saved", "_berth")]}}),
        ),
        ("a push", json!({"list_push": {"list": "_ports", "value": "mood"}, "store_as": "_berth"})),
        ("a pop", json!({"list_pop": {"list": "_ports"}, "store_as": "_berth"})),
        ("a call's result", json!({"call": "moor", "params": {}, "store_as": "_berth"})),
        ("a call's export", json!({"call": "moor", "params": {}, "export_context": {"_berth": "_quay"}})),
        ("another set", set("_berth", "mood")),
    ];
    for (kind, gives) in givers {
        let effects = json!([{"set": {"field": "_ports", "value": ["mood"]}}, gap, gives, set("state.saved", "_berth"), set("_out", "mood")]);
        let tools = json!({
            "hail": {"failed_values": "refuse", "parameters": [{"name": "mood"}], "effects": effects},
            "moor": {"effects": [set("_quay", "3")]},
        });
        let (result, failed) = run_all(tools);
        assert_eq!(result.error, None, "{kind} gives a good value");
        assert_eq!(out(&result), Value::str("calm"));
        assert_eq!(failed.len(), 1, "{kind}: still recorded");
    }

    let whole = [
        json!([{"set": {"field": "_ship", "value": {"berth": read, "crew": 3}}}, set("state.saved", "_ship.crew")]),
        json!([{"call": "moor", "params": {}, "store_as": "_moored"}, set("state.saved", "_moored.success")]),
    ];
    for mut effects in whole {
        effects.as_array_mut().unwrap().push(set("_out", "mood"));
        let tools = json!({
            "hail": {"failed_values": "refuse", "parameters": [{"name": "mood"}], "effects": effects},
            "moor": {"effects": [gap]},
        });
        let (result, _) = run_all(tools);
        assert_eq!(out(&result), Value::str("calm"), "{:?}", result.error);
    }
}

/// A blank in a sentence is told like any other gap, but the numbers are right, so nothing is refused.
#[test]
fn a_blank_in_the_wording_refuses_no_action() {
    let wording =
        [json!({"log": {"message": "{nickname} casts off."}}), json!({"narrate": "{nickname} waves."})];
    for says in wording {
        let effects = json!([says, set("_out", "1 + 1")]);
        let tools = json!({"hail": {"failed_values": "refuse", "parameters": [{"name": "mood"}], "effects": effects}});
        let (result, failed) = run_all(tools);
        assert_eq!(out(&result), Value::Int(2));
        assert_eq!(failed.iter().map(|one| one.value.as_str()).collect::<Vec<_>>(), ["{nickname}"]);
    }
}

#[test]
fn a_tool_that_declares_it_runs_when_every_value_is_worked_out() {
    let effects = json!([set("_out", "value_or(definitions.home_ports['Heron'], 'none')")]);
    let tools =
        json!({"hail": {"failed_values": "refuse", "parameters": [{"name": "mood"}], "effects": effects}});
    let (result, failed) = run_all(tools);
    assert_eq!((out(&result), failed), (Value::str("none"), vec![]));
}

#[test]
fn value_or_says_a_value_may_be_missing() {
    let effects = |value: &str| json!([set("_out", value), {"condition": "_tide == null", "on_true": []}]);
    for (value, expected) in [
        ("value_or(definitions.home_ports[mood], 'none')", Value::str("none")),
        ("value_or(definitions.home_ports['Gull'], 'none')", Value::str("Saltmouth")),
        ("value_or(definitions.crews[mood], null)", Value::None),
        ("value_or(_tide, null)", Value::None),
        ("value_or(_tide, 3)", Value::Int(3)),
        ("value_or(mood, definitions.home_ports[mood])", Value::str("calm")),
    ] {
        let (result, failed) = run(effects(value));
        assert_eq!((out(&result), failed), (expected, vec![]), "{value}");
    }
    // Another mistake stays one.
    failed(effects("value_or(mood - 1, null)"), "value_or(mood - 1, null)", "");
}

/// One declaration covers every name a step keeps; a formula that fails among them still counts.
#[test]
fn a_step_may_say_its_names_may_never_have_been_set() {
    let keeps = |value: Json| {
        json!([
            {"set": {"field": "_out", "value": value, "unset_names": "empty"}},
            {"condition": "_tide == null and _passenger == null", "on_true": []}
        ])
    };
    let (result, failed) = run(keeps(json!({"mood": "mood", "tide": "_tide", "rows": ["_passenger"]})));
    let kept = json!({"mood": "calm", "tide": null, "rows": [null]});
    assert_eq!((out(&result), failed), (Value::from_json(&kept), vec![]));
    let (_, failed) = run(keeps(json!({"tide": "_tide", "less": "mood - 1"})));
    assert_eq!(failed.iter().map(|failed| failed.value.as_str()).collect::<Vec<_>>(), ["mood - 1"]);
}

#[test]
fn the_declaration_has_one_word() {
    let errors = |word: Json| {
        let step = json!({"set": {"field": "_out", "value": "_tide", "unset_names": word}});
        let source: Data =
            sylvia_base::yaml::safe_load(&json!({"tools": {"hail": {"effects": [step]}}}).to_string())
                .expect("JSON is YAML")
                .to_data()
                .expect("data")
                .expect("a value");
        runtime_authoring_shape_errors(&source).unwrap()
    };
    assert_eq!(errors(json!("empty")), []);
    let expected = "$.tools.hail.effects[0].set.unset_names".to_owned();
    assert_eq!(errors(json!("ignore")), [(expected.clone(), "unset_names can only say 'empty'".to_owned())]);
    assert_eq!(errors(json!(true)), [(expected, "unset_names can only say 'empty'".to_owned())]);
}

#[test]
fn a_placeholder_with_no_value_leaves_nothing_in_the_text() {
    let (result, failed) = run(json!([{"log": {"message": "The {mood} harbour sees {nobody}."}}]));
    assert!(result.success);
    assert_eq!(
        result.logs,
        Value::from_json(&json!([{"message": "The calm harbour sees .", "level": "combat"}]))
    );
    let [only] = &failed[..] else { panic!("one failure, not {failed:?}") };
    assert_eq!((only.value.as_str(), only.felt), ("{nobody}", true));
}

#[test]
fn an_expression_and_a_string_have_no_length_limit() {
    let sum = vec!["1"; 400].join(" + ");
    assert!(sum.chars().count() > 500);
    assert_eq!(plainly(&sum), Value::Int(400));
    let long = "a".repeat(300);
    assert_eq!(plainly(&format!("'{long}'")), Value::str(long.as_str()));
}
