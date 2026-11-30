//! Shipped SRD Lite content that guards a play decision (lane 1 test audit, content pins;
//! `docs/rust-port/test-audit/lane-1.md`). The Python tests read these files directly; the Rust
//! build ships the same files, so these checks keep the decisions pinned once Python retires:
//!
//! - `tests/test_alpha_04_ruleset_neutral_package.py`: d20 tests only when the outcome is
//!   uncertain and never invented competence; declared hostility starts combat, with no prose
//!   de-escalation; the engine, not the model, binds the acting creature;
//! - `tests/test_srd_lite_foundation.py`: the shipped spell catalogue names the Lite version that
//!   ships it.
//!
//! Pure wording pins are not ported (the manager's policy for content pins, 30 Nov).

use std::path::{Path, PathBuf};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::pyyaml::safe_load;
use sylvia_base::Json;
use sylvia_domain::package_archive::zipfile::ZipArchive;

const LITE: &str = "sylvia.srd-lite.bg3";

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn ruleset() -> PathBuf {
    repository().join("rulesets").join("srd-lite")
}

fn record() -> Json {
    serde_json::from_str(&std::fs::read_to_string(ruleset().join("package-record.json")).unwrap()).unwrap()
}

fn runtime_tools() -> Json {
    let text = std::fs::read_to_string(ruleset().join("runtime").join("ruleset.yaml")).unwrap();
    safe_load(&text).unwrap().to_json().unwrap()["tools"].clone()
}

/// The GM operating guide with its whitespace collapsed, as the Python test reads it.
fn guide() -> String {
    let text = std::fs::read_to_string(ruleset().join("prompts").join("gm-operating-guide.md")).unwrap();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn tool_properties(record: &Json, name: &str) -> Json {
    let tools = record["tools"].as_array().unwrap();
    let tool = tools.iter().find(|tool| tool["name"] == name).unwrap_or_else(|| panic!("no tool {name}"));
    tool["input_schema"]["properties"].clone()
}

#[test]
fn d20_tests_are_only_for_uncertain_outcomes_and_never_invent_competence() {
    let description = runtime_tools()["d20_test"]["description"].as_str().unwrap().to_owned();
    assert!(description.contains("only when success or failure is genuinely uncertain"));
    assert!(description.contains("a general look around is not by itself a Perception check"));
    let guide = guide();
    for phrase in [
        "Do not narrate unestablished training or past experience into existence",
        "absence of proficiency is not automatic failure",
        "show the limited result without inventing competence",
    ] {
        assert!(guide.contains(phrase), "the GM guide lost: {phrase}");
    }
}

#[test]
fn declared_hostility_starts_engine_owned_combat_without_prose_de_escalation() {
    let guide = guide();
    for phrase in [
        "Availability alone does not require combat",
        "A declared hostile attack against a present creature establishes this condition",
        "including when the target is a companion",
        "Do not decide in prose that the attack misses, is deflected, or is de-escalated",
    ] {
        assert!(guide.contains(phrase), "the GM guide lost: {phrase}");
    }
    let tools = runtime_tools();
    let start = tools["start_combat_encounter_entities"]["description"].as_str().unwrap();
    assert!(start.contains("including a companion"));
    assert!(start.contains("Do not decide in prose that the attack misses, is deflected, or is de-escalated"));
    for (tool, behavior) in [
        ("start_combat_encounter_entities", "leaves_player_intent_pending"),
        ("start_group_combat_encounter", "leaves_player_intent_pending"),
        ("resolve_combat_attack", "resolves_player_intent"),
    ] {
        assert_eq!(tools[tool]["metadata"]["model_behavior"], behavior, "{tool}");
    }
}

#[test]
fn the_engine_binds_the_acting_creature_not_the_model() {
    let record = record();
    let creature = tool_properties(&record, "resolve_adjudicated_creature_attack");
    assert!(creature.get("actor").is_none());
    assert_eq!(creature["target"]["x-sylvia-gm-reference"], "entity");
    let tools = record["tools"].as_array().unwrap();
    assert!(tools.iter().any(|tool| tool["name"] == "unbound_d20_test"));

    let player = tool_properties(&record, "resolve_combat_attack");
    assert!(player.get("actor_state").is_none());
    assert_eq!(player["actor"]["x-sylvia-gm-reference"], "participant");
    assert_eq!(player["target"]["x-sylvia-gm-reference"], "entity");

    let movement = tool_properties(&record, "spend_combat_movement");
    assert!(movement.get("actor").is_none());
    assert!(movement.get("actor_state").is_none());
    assert_eq!(movement["distance"]["minimum"], 0.5);
}

fn archive_member(archive: &ZipArchive<'_>, name: &str) -> Vec<u8> {
    let info =
        archive.infos().iter().find(|info| info.filename == name).unwrap_or_else(|| panic!("no {name}"));
    let mut data = Vec::new();
    archive
        .read_chunks(info, 64 * 1024, |chunk| -> Result<(), ()> {
            data.extend_from_slice(chunk);
            Ok(())
        })
        .unwrap();
    data
}

#[test]
fn the_shipped_spell_catalogue_names_the_lite_version_that_ships_it() {
    let bundled = BundledPackages::new(BundledSources::from_repository_root(Path::new(&repository())));
    let bytes = bundled.bundled_srd_archive().unwrap();
    let archive = ZipArchive::open(&bytes).unwrap();
    let manifest: Json = serde_json::from_slice(&archive_member(&archive, "manifest.json")).unwrap();
    let packages = manifest["packages"].as_array().unwrap();
    let row = packages.iter().find(|row| row["id"] == LITE).unwrap();
    let catalogue: Json = serde_json::from_slice(&archive_member(
        &archive,
        &format!("packages/{LITE}/content/spell-catalogue.json"),
    ))
    .unwrap();
    assert_eq!(catalogue["variant_version"], row["version"]);
}
