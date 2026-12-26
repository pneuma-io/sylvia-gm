//! A coordinate map's cast choice: a package lists, per actor, the spells that actor can cast
//! (`castable_spells`), and a cast template binds its spell and slot from the player's pick among
//! them. The owner accepts only a listed spell and a slot that spell lists.

use serde_json::{json, Value as Json};
use sylvia_app::tactical_grid::{project_coordinate_map, resolve_tactical_action_parameters, StatePaths};
use sylvia_base::JsonMap;

/// The coordinate source of the vectors' "coordinate actor_id" case (an orc, an elf and a cart),
/// with its shared documents put back in place.
fn source() -> Json {
    let vectors: Json =
        serde_json::from_str(include_str!("vectors/tactical_surface_vectors.json")).expect("vector JSON");
    let documents = vectors["documents"].as_object().expect("documents").clone();
    fn expand(value: &Json, documents: &JsonMap) -> Json {
        match value {
            Json::Object(map) if map.len() == 1 && map.contains_key("$doc") => {
                expand(&documents[map["$doc"].as_str().expect("a document key")], documents)
            }
            Json::Object(map) => {
                Json::Object(map.iter().map(|(k, v)| (k.clone(), expand(v, documents))).collect())
            }
            Json::Array(items) => Json::Array(items.iter().map(|item| expand(item, documents)).collect()),
            other => other.clone(),
        }
    }
    let case = vectors["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["label"] == "coordinate actor_id")
        .expect("the coordinate case");
    expand(&case["arguments"]["value"], &documents)
}

fn with_castable(choices: Json) -> JsonMap {
    let mut value = source();
    value["castable_spells"] = json!({"actors": {"pc.orc": choices}});
    project_coordinate_map(&value, Some("actor_id"), &StatePaths::none()).expect("a projection")
}

fn orc_choices() -> Json {
    json!([
        {"spell": "vicious_mockery", "label": "Vicious Mockery", "slots": ["cantrip"]},
        {"spell": "healing_word", "label": "Healing Word", "slots": ["spell_slot_1", "spell_slot_2"]},
    ])
}

fn template() -> JsonMap {
    json!({
        "id": "cast", "intent": "cast_spell", "label": "Cast",
        "actor_reference": "actor_id", "target_reference": "actor_id",
        "bindings": {"caster": "actor", "target": "target", "spell": "spell", "slot_resource": "slot"},
        "params": {"verbal_component_available": true},
    })
    .as_object()
    .unwrap()
    .clone()
}

fn entity<'a>(projection: &'a JsonMap, id: &str) -> &'a Json {
    projection["entities"].as_array().unwrap().iter().find(|item| item["id"] == id).unwrap()
}

#[test]
fn the_projection_lists_each_actors_castable_spells_and_leaves_out_malformed_ones() {
    let mut choices = orc_choices();
    for bad in [
        json!({"spell": "", "label": "Blank", "slots": ["cantrip"]}),
        json!({"spell": "fire_bolt", "label": "Fire Bolt", "slots": []}),
        json!({"spell": "fire_bolt", "label": "Fire Bolt", "slots": ["cantrip"], "extra": 1}),
        json!({"spell": "vicious_mockery", "label": "Twice", "slots": ["cantrip"]}),
        json!("light"),
    ] {
        choices.as_array_mut().unwrap().push(bad);
    }
    let projection = with_castable(choices);
    assert_eq!(entity(&projection, "orc")["castable_spells"], orc_choices());
    assert_eq!(entity(&projection, "elf")["castable_spells"], json!([]));
}

#[test]
fn an_area_that_grows_with_the_slot_gives_a_size_for_every_slot() {
    let fog = |targeting: Json| json!({"spell": "fog", "label": "Fog", "slots": ["first", "second"], "targeting": targeting});
    let sizes = |sizes: Json| fog(json!({"action": "point", "shape": "sphere", "size": 20, "sizes": sizes}));
    let kept = json!([sizes(json!({"first": 20, "second": 40}))]);
    assert_eq!(entity(&with_castable(kept.clone()), "orc")["castable_spells"], kept);
    for bad in [
        sizes(json!({"first": 20})),
        sizes(json!({"first": 20, "second": 0})),
        sizes(json!({"first": 20, "second": "40"})),
        sizes(json!([20, 40])),
        fog(json!({"action": "point", "sizes": {"first": 20, "second": 40}})),
    ] {
        assert_eq!(entity(&with_castable(json!([bad])), "orc")["castable_spells"], json!([]));
    }
}

#[test]
fn a_map_without_the_declaration_projects_no_castable_spells() {
    let projection = project_coordinate_map(&source(), Some("actor_id"), &StatePaths::none()).unwrap();
    assert!(entity(&projection, "orc").get("castable_spells").is_none());
}

#[test]
fn a_spell_uses_only_its_own_template_and_visible_distinct_recipients() {
    let projection = with_castable(json!([
        {"spell":"ward","label":"Ward","slots":["first","second"],
         "targeting":{"action":"group","limits":{"first":1,"second":2}}},
        {"spell":"veil","label":"Veil","slots":["first"],"targeting":{"action":"self"}}
    ]));
    let mut group = template();
    group.insert("id".into(), json!("group"));
    group["bindings"].as_object_mut().unwrap().remove("target");
    group["bindings"]["recipients"] = json!("targets");
    let mut own = group.clone();
    own.insert("id".into(), json!("self"));
    own["bindings"].as_object_mut().unwrap().remove("recipients");
    own.remove("target_reference");
    let selection = json!({"map_revision":3,"actor":"orc","spell":"veil","slot":"first"});
    let bound = resolve_tactical_action_parameters(&own, &selection, &projection, None).unwrap();
    assert_eq!(bound["caster"], "pc.orc");
    assert!(!bound.contains_key("target"));
    let mut ward = selection;
    ward["spell"] = json!("ward");
    assert!(resolve_tactical_action_parameters(&own, &ward, &projection, None).is_err());
    ward["targets"] = json!(["elf", "orc"]);
    assert!(resolve_tactical_action_parameters(&group, &ward, &projection, None).is_err());
    ward["slot"] = json!("second");
    let bound = resolve_tactical_action_parameters(&group, &ward, &projection, None).unwrap();
    assert_eq!(bound["recipients"], json!(["pc.elf", "pc.orc"]));
    for invalid in [json!([]), json!(["elf", "elf"]), json!(["elf", "hidden"]), json!("elf")] {
        ward["targets"] = invalid;
        assert!(resolve_tactical_action_parameters(&group, &ward, &projection, None).is_err());
    }
}

#[test]
fn a_cast_template_binds_a_listed_spell_and_one_of_its_slots() {
    let projection = with_castable(orc_choices());
    let selection = |spell: &str, slot: &str| json!({"map_revision": 3, "actor": "orc", "target": "elf", "spell": spell, "slot": slot});
    let bound = resolve_tactical_action_parameters(
        &template(),
        &selection("healing_word", "spell_slot_2"),
        &projection,
        None,
    )
    .expect("a listed spell and slot");
    assert_eq!(bound["spell"], "healing_word");
    assert_eq!(bound["slot_resource"], "spell_slot_2");
    assert_eq!(bound["caster"], "pc.orc");
    assert_eq!(bound["target"], "pc.elf");
    for (spell, slot) in
        [("fire_bolt", "cantrip"), ("vicious_mockery", "spell_slot_1"), ("healing_word", "cantrip")]
    {
        let refused =
            resolve_tactical_action_parameters(&template(), &selection(spell, slot), &projection, None);
        assert!(refused.is_err(), "{spell} with {slot} is not the orc's choice");
    }
}

#[test]
fn a_cast_choice_is_checked_against_the_selected_actors_list() {
    let projection = with_castable(orc_choices());
    let elf = json!({"map_revision": 3, "actor": "elf", "target": "orc", "spell": "vicious_mockery", "slot": "cantrip"});
    assert!(resolve_tactical_action_parameters(&template(), &elf, &projection, None).is_err());
}
