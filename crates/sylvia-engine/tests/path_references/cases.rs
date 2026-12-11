//! Every effect field that takes a list by name also takes a path into the parameters or the saved
//! state: `for_each`, `sort`, `initiative` and `request_choice` read the list there, `list_push`,
//! `list_pop` and `sort` write the changed list back to it, and `reroll` reads its earlier roll
//! there. A changed list can be saved only to a name or a saved field: the package check refuses
//! a change to a path inside a variable, a loop item or an index, and so does the engine.

use super::exec_common;
use serde_json::{json, Value as Json};

const NAMESPACE: &str = "pkg.test";

/// One tool taking the entity `hero`, with `effects`, run on a fight of three combatants.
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
        "pkg.test.entities": {
            "hero": {"name": "Hero", "weapons": ["dagger"], "party": ["hero", "ally"],
                     "last_roll": {"sides": 20, "count": 1, "results": [3], "total": 3, "modifier": 0}},
            "ally": {"name": "Ally"},
        },
        "pkg.test.combat": {"encounter_active": true, "order": [
            {"entity_id": "wolf", "initiative_result": 4},
            {"entity_id": "hero", "initiative_result": 18},
            {"entity_id": "ally", "initiative_result": 11},
        ]},
    }));
    exec_common::outcome(&case, NAMESPACE, &state, &exec_common::dict(&json!({})), false)
}

/// The value a run saved under `key` (`entities` or `combat`).
fn saved(outcome: &Json, key: &str) -> Json {
    outcome["mutations"]
        .as_array()
        .unwrap_or_else(|| panic!("no mutations: {outcome}"))
        .iter()
        .find(|mutation| mutation[1] == key)
        .map(|mutation| mutation[2].clone())
        .unwrap_or_else(|| panic!("nothing saved under {key}: {outcome}"))
}

#[test]
fn a_loop_over_a_path_visits_every_item() {
    let outcome = run(json!([
        {"set": {"field": "_ids", "value": []}},
        {"for_each": {"collection": "combat.order", "as": "_row", "do": [
            {"list_push": {"list": "_ids", "value": "_row.entity_id"}, "store_as": "_ids"}]}},
        {"set": {"field": "hero.seen", "value": "_ids"}},
    ]));
    assert_eq!(saved(&outcome, "entities")["hero"]["seen"], json!(["wolf", "hero", "ally"]));
}

#[test]
fn a_push_to_a_path_appends_to_the_saved_list() {
    let outcome = run(json!([
        {"list_push": {"list": "hero.weapons", "value": "'sickle'"}, "store_as": "_weapons"},
        {"set": {"field": "hero.copy", "value": "_weapons"}},
    ]));
    let hero = &saved(&outcome, "entities")["hero"];
    assert_eq!(hero["weapons"], json!(["dagger", "sickle"]));
    assert_eq!(hero["copy"], json!(["dagger", "sickle"]));
}

#[test]
fn a_pop_from_a_path_takes_the_saved_last_item() {
    let outcome = run(json!([
        {"list_pop": {"list": "hero.party"}, "store_as": "_last"},
        {"set": {"field": "hero.popped", "value": "_last"}},
    ]));
    let hero = &saved(&outcome, "entities")["hero"];
    assert_eq!(hero["party"], json!(["hero"]));
    assert_eq!(hero["popped"], json!("ally"));
}

#[test]
fn a_sort_of_a_path_saves_the_sorted_list() {
    let outcome = run(json!([
        {"sort": {"collection": "combat.order", "by": "initiative_result", "direction": "desc"}},
    ]));
    let order: Vec<Json> = saved(&outcome, "combat")["order"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["entity_id"].clone())
        .collect();
    assert_eq!(order, [json!("hero"), json!("ally"), json!("wolf")]);
}

#[test]
fn initiative_rolls_for_the_combatants_a_path_lists() {
    let outcome = run(json!([
        {"initiative": {"combatants": "hero.party"}, "store_as": "_rolled"},
        {"set": {"field": "hero.rolled", "value": "len(_rolled)"}},
    ]));
    assert_eq!(saved(&outcome, "entities")["hero"]["rolled"], json!(2));
}

#[test]
fn a_reroll_reads_its_earlier_roll_from_a_path() {
    let outcome = run(json!([
        {"reroll": {"source": "hero.last_roll", "predicate": "all"}, "store_as": "_again"},
        {"set": {"field": "hero.rerolled", "value": "_again.count"}},
    ]));
    assert_eq!(saved(&outcome, "entities")["hero"]["rerolled"], json!(1));
}

#[test]
fn a_choice_offers_the_options_a_variable_path_holds() {
    let outcome = run(json!([
        {"set": {"field": "_menu", "value": {"options": [{"id": "left", "label": "Left"}, {"id": "right", "label": "Right"}]}}},
        {"request_choice": {"choice_id": "way", "prompt": "Which way?", "options": "_menu.options"}, "store_as": "_way"},
    ]));
    let options: Vec<Json> =
        outcome["request"]["options"].as_array().unwrap_or_else(|| panic!("no choice: {outcome}")).clone();
    assert_eq!(options.len(), 2, "{outcome}");
}

#[test]
fn a_change_to_a_path_inside_a_variable_is_refused() {
    let outcome = run(json!([
        {"set": {"field": "_event", "value": {"rows": []}}},
        {"list_push": {"list": "_event.rows", "value": 1}},
    ]));
    let refusal = outcome["result"]["error"].as_str().unwrap_or_else(|| panic!("not refused: {outcome}"));
    assert!(refusal.contains("_event.rows"), "{refusal}");
}

/// The package check's findings for one tool with `effects`.
fn shape_errors(effects: Json) -> Vec<(String, String)> {
    let document = exec_common::data_from_json(&json!({"tools": {"main": {"effects": effects}}}));
    sylvia_engine::ruleset::authoring_shape::runtime_authoring_shape_errors(&document).unwrap()
}

#[test]
fn the_package_check_refuses_a_list_change_it_could_not_save() {
    let errors = shape_errors(json!([
        {"list_push": {"list": "_event.rows", "value": 1}},
        {"for_each": {"collection": "combat.order", "as": "row", "do": [
            {"sort": {"collection": "row.items", "by": "rank"}}]}},
        {"list_pop": {"list": "hero.items[0]"}, "store_as": "_last"},
    ]));
    let paths: Vec<&str> = errors.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "$.tools.main.effects[0].list_push.list",
            "$.tools.main.effects[1].for_each.do[0].sort.collection",
            "$.tools.main.effects[2].list_pop.list",
        ],
        "{errors:?}"
    );
}

#[test]
fn the_package_check_admits_list_changes_to_names_and_saved_fields() {
    let errors = shape_errors(json!([
        {"list_push": {"list": "_ids", "value": 1}},
        {"list_push": {"list": "hero.weapons", "value": "'sickle'"}},
        {"sort": {"collection": "combat.order", "by": "initiative_result"}},
        {"for_each": {"collection": "_event.rows", "as": "_row", "do": [
            {"list_pop": {"list": "hero.party"}}]}},
    ]));
    assert!(errors.is_empty(), "{errors:?}");
}
