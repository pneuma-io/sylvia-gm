//! The package runtime's content definition admits the `action_guarantees` section
//! (docs/design/engine-actions.md, section 8), the `character_building` section and the
//! `state_kinds` section with a parameter's `kind`, the `resources` section with a tool's `spends`
//! and the `character_features` section; the Ruleset check validates their contents.

use serde_json::json;
use sylvia_domain::content::validation::validate_content_shape;

#[test]
fn a_runtime_may_declare_action_guarantees() {
    let runtime = json!({
        "sylvia_gm_runtime": {"format": 1, "state_namespace": "test.ns"},
        "tools": {},
        "action_guarantees": {"format": 1, "boundaries": {"turn_end": [], "fight_end": []}, "pending": []}
    });
    assert!(validate_content_shape("package_runtime", &runtime, None).is_ok());
    let mut unknown = runtime.clone();
    unknown["not_a_section"] = json!({});
    assert!(validate_content_shape("package_runtime", &unknown, None).is_err());
}

/// It admits the `character_building` section too; the character-building check
/// (`sylvia-engine` `ruleset/character_building.rs`) validates its contents.
#[test]
fn a_runtime_may_declare_character_building() {
    let runtime = json!({
        "sylvia_gm_runtime": {"format": 1, "state_namespace": "test.ns"},
        "tools": {},
        "character_building": {"participant_kind": "hero", "advancement": {"level": "state.rank",
            "maximum_level": "4", "choices": [], "apply": "advance_hero"}}
    });
    assert!(validate_content_shape("package_runtime", &runtime, None).is_ok());
}

/// It admits the `state_kinds` section and a parameter's `kind`, on a tool and in the shared
/// parameter declarations; the Ruleset check validates the kinds and what the tools do with them.
#[test]
fn a_runtime_may_declare_state_kinds() {
    let runtime = json!({
        "sylvia_gm_runtime": {"format": 1, "state_namespace": "test.ns"},
        "tools": {"polish": {"parameters": [{"name": "item", "type": "entity_id", "kind": "token"}]}},
        "parameter_declarations": {"holder": {"name": "holder", "type": "entity_id", "kind": "token"}},
        "state_kinds": {"token": {"type": "object", "properties": {"shine": {"type": "integer"}}}}
    });
    assert!(validate_content_shape("package_runtime", &runtime, None).is_ok());
    let mut empty_kind = runtime.clone();
    empty_kind["tools"]["polish"]["parameters"][0]["kind"] = json!("");
    assert!(validate_content_shape("package_runtime", &empty_kind, None).is_err());
}

/// It admits the `resources` section and a tool's `spends`; the Ruleset check validates them
/// against the kinds and the tools' inputs.
#[test]
fn a_runtime_may_declare_resources_and_what_its_tools_spend() {
    let runtime = json!({
        "sylvia_gm_runtime": {"format": 1, "state_namespace": "test.ns"},
        "tools": {"polish": {
            "parameters": [{"name": "item", "type": "entity_id", "kind": "token"}],
            "spends": [
                {"one_of": [{"resource": "cloth", "amount": 1, "holder": "item"},
                            {"resource": "wax", "amount": "effort", "holder": "item"}]},
                {"resource": "charm_use", "amount": 1, "holder": "item", "key": "charm"}
            ]
        }},
        "state_kinds": {"token": {"type": "object", "properties": {"cloth": {"type": "integer"}}}},
        "resources": {
            "cloth": {"label": "Cloth", "kind": "token", "field": "cloth",
                      "refresh": {"at": "turn_start", "to": 2},
                      "refill": {"from": "wax", "spend": 1, "gives": "3"}},
            "wax": {"label": "Wax", "kind": "token", "field": "kit.wax", "granted_by": ["restock"]},
            "charm_use": {"label": "Charm use", "kind": "token", "field": "charms", "keyed": true}
        }
    });
    assert!(validate_content_shape("package_runtime", &runtime, None).is_ok());
    let refused = |edit: fn(&mut serde_json::Value)| {
        let mut changed = runtime.clone();
        edit(&mut changed);
        validate_content_shape("package_runtime", &changed, None).is_err()
    };
    assert!(refused(|runtime| runtime["resources"]["cloth"]["holder"] = json!("token")));
    assert!(refused(|runtime| runtime["resources"]["cloth"]["field"] = json!("Cloth")));
    assert!(refused(|runtime| runtime["tools"]["polish"]["spends"][1]["amount"] = json!(0)));
    assert!(refused(|runtime| runtime["tools"]["polish"]["spends"][0]["one_of"]
        .as_array_mut()
        .unwrap()
        .truncate(1)));
    // A tool may say it costs nothing.
    assert!(!refused(|runtime| runtime["tools"]["polish"]["spends"] = json!([])));
}

#[test]
fn a_runtime_may_say_when_a_payment_applies_and_list_its_refills() {
    let runtime = |refill: serde_json::Value, when: serde_json::Value| {
        json!({
            "sylvia_gm_runtime": {"format": 1, "state_namespace": "test.ns"},
            "tools": {"polish": {
                "parameters": [{"name": "item", "type": "entity_id", "kind": "token"}],
                "spends": [{"resource": "cloth", "amount": 1, "holder": "item", "when": when}]
            }},
            "resources": {
                "cloth": {"label": "Cloth", "kind": "token", "field": "cloth", "refill": refill}
            }
        })
    };
    let admits =
        |refill, when| validate_content_shape("package_runtime", &runtime(refill, when), None).is_ok();
    let wax = json!({"from": "wax", "spend": 1, "gives": 3});
    let rags = json!({"from": "rags", "spend": 2, "gives": "2 + 1"});
    assert!(admits(wax.clone(), json!("item.dull == true")));
    assert!(admits(json!([wax, rags]), json!("item.dull == true")));
    // One source is written on its own, and a condition is text.
    assert!(!admits(json!([wax]), json!("item.dull == true")));
    assert!(!admits(json!([wax, {"from": "rags"}]), json!("item.dull == true")));
    assert!(!admits(wax.clone(), json!("")));
    assert!(!admits(wax, json!(true)));
}

/// It admits the `character_features` section, each part written on its own or as a list where the
/// format takes either; the Ruleset check validates the names in it.
#[test]
fn a_runtime_may_declare_what_characters_have() {
    let runtime = json!({
        "sylvia_gm_runtime": {"format": 1, "state_namespace": "test.ns"},
        "tools": {},
        "character_features": {
            "kind": "token",
            "sources": {
                "guild": {"from": "actor.data.guilds", "id": "row.id", "level": "row.rank", "names": "guilds"},
                "trick": {"from": "actor_state.tricks", "id": "row"}
            },
            "moments": {"polish_roll": {
                "gives": {"cloth": ["silk", "wool"], "damp": "boolean"},
                "changes": {"bonus": "sum", "again": "any"}
            }},
            "features": {
                "deft": {"label": "Deft", "held_by": {"guild": "polishers", "level": 2},
                         "answers": {"at": "polish_roll", "when": "damp", "changes": {"bonus": "level"}}},
                "keen": {"label": "Keen", "held_by": [{"guild": "polishers"}, {"trick": "keen"}],
                         "answers": [{"at": "polish_roll", "changes": {"again": true}},
                                     {"at": "polish_roll", "changes": {"bonus": 1}}]}
            }
        }
    });
    assert!(validate_content_shape("package_runtime", &runtime, None).is_ok());
    let refused = |edit: fn(&mut serde_json::Value)| {
        let mut changed = runtime.clone();
        edit(&mut changed["character_features"]);
        validate_content_shape("package_runtime", &changed, None).is_err()
    };
    assert!(refused(|section| section["moments"]["polish_roll"]["changes"]["bonus"] = json!("average")));
    assert!(refused(|section| section["moments"]["polish_roll"]["gives"]["damp"] = json!("moist")));
    assert!(refused(|section| section["features"]["deft"]["answers"] = json!([])));
    assert!(refused(|section| section["features"]["deft"]["held_by"]["level"] = json!("two")));
    assert!(refused(|section| section["features"]["deft"]["does"] = json!("polish")));
    assert!(refused(|section| {
        section.as_object_mut().unwrap().remove("kind");
    }));
}

/// It admits a tool's `failed_values: refuse`, and no other word there.
#[test]
fn a_tool_may_be_refused_whole_for_a_value_it_cant_work_out() {
    let mut runtime = json!({
        "sylvia_gm_runtime": {"format": 1, "state_namespace": "test.ns"},
        "tools": {"polish": {"failed_values": "refuse"}}
    });
    assert!(validate_content_shape("package_runtime", &runtime, None).is_ok());
    runtime["tools"]["polish"]["failed_values"] = json!("ignore");
    assert!(validate_content_shape("package_runtime", &runtime, None).is_err());
}
