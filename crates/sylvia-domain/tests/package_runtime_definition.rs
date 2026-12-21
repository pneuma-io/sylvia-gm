//! The package runtime's content definition admits the `action_guarantees` section
//! (docs/design/engine-actions.md, section 8) and the `character_building` section; the Ruleset
//! check validates their contents.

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
