//! A name filled into a written field's path (`actor.pack.{item}`) is one step of the path, whatever
//! is in it.

#[expect(dead_code, reason = "only `dict` and `outcome` are used here; the vector checks use the rest")]
mod exec_common;

use serde_json::{json, Value as Json};
use sylvia_base::yaml::Data;
use sylvia_engine::exec::template::path_steps_with;

/// One tool with `effects` run on `entities` with the inputs `item` and `hero`; its whole record.
fn run(effects: Json, item: &str, hero: &str, entities: Json) -> Json {
    let mut case = json!({
        "document": {"tools": {"write_down": {
            "description": "",
            "parameters": [
                {"name": "item", "type": "string", "required": true},
                {"name": "hero_id", "type": "string", "required": true},
                {"name": "ann", "type": "string", "resolve": "entity", "required": false},
            ],
            "effects": effects,
        }}},
        "tool": "write_down",
        "params": {"item": item, "hero_id": hero},
        "seed": 7,
    });
    if entities.get("ann").is_some() {
        case["params"]["ann"] = json!("ann");
    }
    let state = exec_common::dict(&json!({"pkg.test.state": {}, "pkg.test.entities": entities}));
    let participants = exec_common::dict(&json!({
        "bram": {"package_id": "pkg.test", "data": {"pack": {"rope": 1}}},
    }));
    exec_common::outcome(&case, "pkg.test", &state, &participants, false)
}

/// The saved root `key` after a run that succeeded.
fn saved(record: &Json, key: &str) -> Json {
    assert_eq!(record["result"]["success"], json!(true), "{record}");
    let changed = record["mutations"].as_array().unwrap();
    changed.iter().find(|change| change[1] == json!(key)).map_or(Json::Null, |change| change[2].clone())
}

fn ann() -> Json {
    json!({"ann": {"hp": 9, "pack": {"rope": 2}}})
}

/// Names a pack can hold that a dotted path can't.
const NAMES: [&str; 6] = ["St. Elm's candle", "+1 longsword.", "...", "tea [cold]", "map {torn}", " "];

#[test]
fn a_count_is_set_raised_and_lowered_under_any_name() {
    for name in NAMES {
        let record = run(
            json!([
                {"set": {"field": "ann.pack.{item}", "value": 5}},
                {"increment": {"field": "ann.pack.{item}", "amount": 3}},
                {"decrement": {"field": "ann.pack.{item}", "amount": 1}},
                {"set": {"field": "_left", "value": "ann.pack[item]"}},
                {"set": {"field": "ann.marks.{item}.left", "value": "_left"}},
            ]),
            name,
            "ann",
            ann(),
        );
        let entities = saved(&record, "entities");
        assert_eq!(entities["ann"]["pack"], json!({"rope": 2, name: 7}), "{name}");
        assert_eq!(entities["ann"]["marks"], json!({name: {"left": 7}}), "{name}");
    }
}

#[test]
fn an_empty_name_is_one_step_too() {
    let effects = json!([
        {"set": {"field": "_nothing", "value": "''"}},
        {"set": {"field": "ann.marks.{_nothing}.left", "value": 1}},
    ]);
    let record = run(effects, "oil", "ann", ann());
    assert_eq!(saved(&record, "entities")["ann"]["marks"], json!({"": {"left": 1}}));
}

#[test]
fn a_plain_name_is_written_where_it_was() {
    let record = run(json!([{"set": {"field": "ann.pack.{item}", "value": 5}}]), "oil", "ann", ann());
    assert_eq!(saved(&record, "entities")["ann"]["pack"], json!({"rope": 2, "oil": 5}));
}

#[test]
fn a_participants_field_takes_any_name() {
    for name in NAMES {
        let effects = json!([{"set_participant":
            {"participant": "'bram'", "field": "pack.{item}", "value": 4}}]);
        let record = run(effects, name, "ann", ann());
        assert_eq!(record["result"]["success"], json!(true), "{record}");
        assert_eq!(
            record["participant_mutations"],
            json!([["bram", {"pack": {"rope": 1, name: 4}}]]),
            "{name}"
        );
    }
}

#[test]
fn a_path_that_starts_with_an_id_holding_a_full_stop_reaches_that_entity() {
    let entities = json!({"guard.2": {"hp": 9}, "guard": {"hp": 4}});
    let effects = json!([
        {"decrement": {"field": "{hero_id}.hp", "amount": 2}},
        {"set": {"field": "{hero_id}.alert", "value": true}},
    ]);
    let record = run(effects, "oil", "guard.2", entities);
    assert_eq!(saved(&record, "entities"), json!({"guard.2": {"hp": 7, "alert": true}, "guard": {"hp": 4}}));
}

#[test]
fn a_whole_path_in_one_value_is_refused_with_the_rule_and_the_value() {
    for effect in ["set", "increment", "decrement"] {
        for (field, value) in [("{item}", "ann.hp"), ("{item}.rope", "ann.pack"), ("{item}", "combat.round")]
        {
            let mut body = json!({"field": field});
            body[if effect == "set" { "value" } else { "amount" }] = json!(1);
            let record = run(json!([{effect: body}]), value, "ann", ann());
            assert_eq!(record["result"]["success"], json!(false), "{record}");
            let error = record["result"]["error"].as_str().unwrap();
            for told in ["'write_down'", &format!("'{field}'"), &format!("'{value}'")] {
                assert!(error.contains(told), "{error}");
            }
            assert_eq!(record["mutations"], json!([]), "{record}");
        }
    }
}

#[test]
fn an_id_nobody_has_does_what_it_did_with_or_without_a_full_stop() {
    let lowered =
        |id: &str| run(json!([{"decrement": {"field": "{hero_id}.hp", "amount": 2}}]), "oil", id, ann());
    let (plain, dotted) = (lowered("stranger"), lowered("stranger.2"));
    assert_eq!(plain["result"]["success"], json!(true), "{plain}");
    assert_eq!(dotted["result"]["success"], json!(true), "{dotted}");
    assert_eq!((&plain["mutations"], &dotted["mutations"]), (&json!([]), &json!([])));
}

/// Every field a rule writes with a `{name}` in it.
fn filled_fields(data: &Data, fields: &mut Vec<String>) {
    match data {
        Data::Dict(map) => {
            for (key, value) in map.iter() {
                match value {
                    Data::Str(field) if *key == Data::Str("field".into()) => {
                        if field.contains('{') {
                            fields.push(field.clone());
                        }
                    }
                    other => filled_fields(other, fields),
                }
            }
        }
        Data::List(items) => items.iter().for_each(|item| filled_fields(item, fields)),
        _ => {}
    }
}

#[test]
fn every_path_in_the_rules_that_come_with_sylvia_resolves_as_before() {
    let mut fields = Vec::new();
    for text in [
        include_str!("../../../rulesets/srd-lite/runtime/ruleset.yaml"),
        include_str!("../../../rulesets/riichi-mahjong/ruleset-source.yaml"),
    ] {
        let rules = sylvia_base::yaml::safe_load(text).expect("the rules parse").to_data();
        filled_fields(&rules.expect("no loops").expect("rules"), &mut fields);
    }
    assert!(fields.len() > 1000, "only {} fields with a filled-in name", fields.len());
    for field in &fields {
        let mut names = Vec::new();
        let steps = path_steps_with(field, |name| {
            names.push(format!("{{{name}}}"));
            "plain_name".into()
        });
        assert!(!names.is_empty(), "{field}");
        let filled = names.iter().fold(field.clone(), |text, name| text.replace(name, "plain_name"));
        assert_eq!(steps, filled.split('.').collect::<Vec<_>>(), "{field}");
        // A value with full stops adds no step.
        assert_eq!(path_steps_with(field, |_| "a. b.c".into()).len(), steps.len(), "{field}");
    }
}
