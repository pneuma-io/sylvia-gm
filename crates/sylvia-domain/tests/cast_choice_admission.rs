//! A coordinate map may declare a cast template: an action that binds its spell and slot from the
//! player's choice among the selected actor's castable spells. SRD Lite's combat map ships one;
//! the choice must bind the spell, the slot and the acting actor together, and a value the player
//! chooses cannot also be fixed.

use serde_json::{json, Value as Json};
use sylvia_domain::package_library::{content_root_for_record, manifest_from_record};

fn shipped() -> Json {
    serde_json::from_str(include_str!("../../../rulesets/srd-lite/package-record.json")).expect("record JSON")
}

/// The shipped record with its map's cast template changed; the record claims its new content root.
fn record_with(change: impl Fn(&mut Json)) -> Json {
    let mut record = shipped();
    let surfaces = record["ui_surfaces"].as_array_mut().expect("surfaces");
    let map = surfaces.iter_mut().find(|surface| surface["id"] == "srd-coordinate-map").expect("the map");
    let action = map["actions"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|action| action["id"] == "cast-spell")
        .expect("the cast template");
    change(action);
    let root = content_root_for_record(record.as_object().unwrap());
    record["content_sha256"] = json!(root);
    record
}

#[test]
fn the_shipped_map_cast_template_is_admitted() {
    let record = shipped();
    let map =
        record["ui_surfaces"].as_array().unwrap().iter().find(|s| s["id"] == "srd-coordinate-map").unwrap();
    let template = map["actions"].as_array().unwrap().iter().find(|a| a["id"] == "cast-spell").unwrap();
    assert_eq!(template["bindings"]["spell"], "spell");
    assert_eq!(template["bindings"]["slot_resource"], "slot");
    assert!(map["actions"].as_array().unwrap().iter().all(|a| a["params"].get("spell").is_none()));
    manifest_from_record(&record, None).expect("the shipped record");
}

#[test]
fn a_cast_choice_binds_its_spell_slot_and_actor_together() {
    let without_slot = record_with(|action| {
        action["bindings"].as_object_mut().unwrap().remove("slot_resource");
        action["params"]["slot_resource"] = json!("cantrip");
    });
    let error = manifest_from_record(&without_slot, None).expect_err("a spell without its slot");
    assert!(error.to_string().contains("cast choice"), "{error}");
}

#[test]
fn a_fixed_parameter_cannot_also_be_a_cast_choice() {
    let both = record_with(|action| {
        action["params"]["spell"] = json!("fire_bolt");
    });
    assert!(manifest_from_record(&both, None).is_err());
}
