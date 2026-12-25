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

/// A feature may be used: what using it needs, costs, is limited to and lasts, with the tool that
/// uses it, the clock and the periods.
#[test]
fn a_runtime_may_declare_features_that_are_used() {
    let runtime = json!({
        "sylvia_gm_runtime": {"format": 1, "state_namespace": "test.ns"},
        "tools": {},
        "character_features": {
            "kind": "token",
            "sources": {"trick": {"from": "actor_state.tricks", "id": "row"}},
            "moments": {"polish_roll": {"changes": {"bonus": "sum"}}},
            "uses": {"tool": "use_trick", "holder": "token", "feature": "trick"},
            "clock": {"now": "state.ticks", "minute": 2, "round": 1, "turns": "turns", "turn_of": "combat.mover"},
            "periods": {"rest": {"back": "after a rest"}},
            "features": {
                "gleam": {"label": "Gleam", "held_by": {"trick": "gleam"}, "use": {
                    "needs": {"condition": "state.lit", "reason": "It's too dark."},
                    "spends": [{"resource": "wax", "amount": 1}],
                    "limit": {"times": "1 + level", "per": "rest"},
                    "lasts": {"minutes": 10},
                    "steps": [{"log": {"message": "It gleams."}}]
                }},
                "bright": {"label": "Bright", "held_by": {"trick": "bright", "while": "gleam"},
                           "answers": {"at": "polish_roll", "changes": {"bonus": 1}}},
                "warm": {"label": "Warm", "held_by": {"while": "gleam"},
                         "answers": {"at": "polish_roll", "changes": {"bonus": 1}}}
            }
        }
    });
    let admits = |edit: &dyn Fn(&mut serde_json::Value)| {
        let mut changed = runtime.clone();
        edit(&mut changed["character_features"]);
        validate_content_shape("package_runtime", &changed, None).is_ok()
    };
    assert!(admits(&|_| ()));
    let gleam = |key: &'static str, value: serde_json::Value| {
        admits(&move |section| section["features"]["gleam"]["use"][key] = value.clone())
    };
    for lasts in [json!({"turns": 1}), json!({"turn_ends": "level"}), json!({"this_turn": true})] {
        assert!(gleam("lasts", lasts.clone()), "{lasts}");
    }
    for lasts in
        [json!({}), json!({"minutes": 0}), json!({"this_turn": false}), json!({"minutes": 1, "turns": 1})]
    {
        assert!(!gleam("lasts", lasts.clone()), "{lasts}");
    }
    assert!(!gleam("limit", json!({"times": 1})));
    assert!(!gleam("needs", json!({"condition": "state.lit"})), "the player is told why not");
    assert!(!gleam("steps", json!([])));
    assert!(!admits(&|section| {
        section["features"]["warm"].as_object_mut().unwrap().remove("answers");
    }));
    assert!(!admits(&|section| section["periods"]["rest"] = json!({})));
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
