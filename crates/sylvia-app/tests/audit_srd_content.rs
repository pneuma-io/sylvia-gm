//! Shipped SRD Lite content that guards a play decision:
//!
//! - d20 tests only when the outcome is uncertain and never invented competence; declared
//!   hostility starts combat, with no prose de-escalation; the engine, not the model, binds the
//!   acting creature;
//! - the shipped spell catalogue names the Lite version that ships it;
//! - every rule that asks whether a creature's Speed is held at 0 asks the same;
//! - the area the Combat map draws for a spell is the area the spell's own rule uses.

use std::path::{Path, PathBuf};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::yaml::safe_load;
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

fn runtime_block(name: &str) -> Json {
    let text = std::fs::read_to_string(ruleset().join("runtime").join("ruleset.yaml")).unwrap();
    safe_load(&text).unwrap().to_json().unwrap()[name].clone()
}

fn runtime_tools() -> Json {
    runtime_block("tools")
}

/// The GM operating guide with its whitespace collapsed.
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
fn a_bystander_is_recorded_once_for_the_whole_party() {
    let guide = guide();
    for phrase in ["once as the fight starts", "it counts for the whole party"] {
        assert!(guide.contains(phrase), "the GM guide lost: {phrase}");
    }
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

/// On a player character's turn, while the player's intent is pending, the GM is offered only
/// tools whose `model_behavior` resolves, supports or leaves pending that intent. A tool the player
/// can use on their own turn must carry one, or the GM can never carry out the player's request:
/// a tool with player controls, a tool the record offers only on a turn (`combat.phase` is
/// `turn_active`) that takes the acting creature and isn't only a monster's, and the class
/// features, actions and steps named below.
#[test]
fn every_tool_a_player_uses_on_their_turn_is_offered_on_it() {
    let tools = runtime_tools();
    let record = record();
    let behavior = |name: &str| {
        let declared = &tools[name]["metadata"]["model_behavior"];
        declared.get("kind").unwrap_or(declared).as_str().unwrap_or("").to_owned()
    };
    let offered = |name: &str| {
        matches!(
            behavior(name).as_str(),
            "resolves_player_intent"
                | "supports_player_intent"
                | "leaves_player_intent_pending"
                | "required_ruleset_decision"
        )
    };
    let mut players: Vec<String> = [
        "use_srd_second_wind",
        "use_srd_rage",
        "use_srd_lay_on_hands",
        "use_srd_action_surge",
        "use_monk_wholeness_of_body",
        "use_srd_dragon_breath",
        "stabilize_character",
        "stabilize_srd_creature",
        "escape_srd_web",
        "escape_srd_nonmagical_restraint",
        "shake_srd_sleeping_creature",
        "attack_srd_altered_natural_weapon",
        "attack_srd_transformed_form",
        "continue_srd_spell_cast",
        "change_srd_equipment",
        "end_concentration",
        "dismiss_srd_spell",
        "command_srd_summoned_creature",
        "traverse_srd_tree_stride",
        "begin_srd_after_hit_smite",
        "take_srd_short_rest_hit_die",
    ]
    .map(str::to_owned)
    .to_vec();
    for tool in record["tools"].as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        let predicates = tool["state_predicates"].as_array().cloned().unwrap_or_default();
        let says = |key: &str, value: &str| {
            predicates.iter().any(|p| p["key"] == key && p["equals"] == value && p["negated"] != true)
        };
        let on_a_turn = says("combat.phase", "turn_active")
            && !says("combat.active_actor_kind", "monster")
            && tool["input_schema"]["properties"].get("actor").is_some();
        if tools[name]["metadata"].get("player_controls").is_some() || on_a_turn {
            players.push(name.to_owned());
        }
    }
    let missing: Vec<&String> = players.iter().filter(|name| !offered(name)).collect();
    assert!(missing.is_empty(), "no player-intent model_behavior: {missing:?}");
}

/// Every condition and value in `rule`, with its whitespace collapsed.
fn expressions(rule: &Json, into: &mut Vec<String>) {
    match rule {
        Json::Object(fields) => fields.values().for_each(|field| expressions(field, into)),
        Json::Array(items) => items.iter().for_each(|item| expressions(item, into)),
        Json::String(text) => into.push(text.split_whitespace().collect::<Vec<_>>().join(" ")),
        _ => (),
    }
}

/// What holds a creature's Speed at 0 is one list: `read_srd_creature_can_move` says it, and each
/// rule that moves a creature asks it again in its own condition, where a rule can't be called. One
/// that asks less lets a creature walk that another has stopped.
#[test]
fn every_rule_that_moves_a_creature_asks_the_same_of_its_speed() {
    let tools = runtime_tools();
    let asks = |rule: &Json| {
        let mut found = Vec::new();
        expressions(rule, &mut found);
        found.retain(|text| {
            text.contains("timed_control_speed_zero != true") && text.contains("'restrained' in")
        });
        for text in &mut found {
            for creature in ["actor_state.", "target_state.", "creature_state."] {
                *text = text.replace(creature, "");
            }
            // A courier's freedom and conditions are read before its pace is.
            *text = text
                .replace("_courier_source_freedom", "spell_freedom_of_movement")
                .replace("_body_conditions", "conditions");
        }
        found
    };
    let said = asks(&tools["read_srd_creature_can_move"]);
    let [said] = said.as_slice() else { panic!("one statement, not {said:?}") };
    let held = &said[said.find("(timed_control_speed_zero").unwrap()..];
    let mut rules = Vec::new();
    for (name, rule) in tools.as_object().unwrap() {
        for asked in asks(rule) {
            assert!(asked.contains(held), "{name} asks {asked}\nand not {held}");
            rules.push(name.as_str());
        }
    }
    assert!(rules.len() > 8, "the rules that ask it: {rules:?}");
}

/// The shape and size, in feet, of the area `spell`'s own profile gives its rule, or `None` if the
/// profile gives none.
fn area_of(spell: &Json) -> Option<(String, f64)> {
    let feet = |name: &str| spell[name].as_f64().filter(|feet| *feet > 0.0);
    let shape = spell["area_shape"].as_str();
    // A profile that gives only `area_feet` leaves the shape to its rule.
    let (assumed, size) = feet("radius_feet")
        .map(|size| ("sphere", size))
        .or_else(|| feet("area_radius_feet").map(|size| ("cylinder", size)))
        .or_else(|| feet("area_size_feet").map(|size| ("", size)))
        .or_else(|| feet("area_feet").map(|size| ("", size)))?;
    Some((shape.unwrap_or(assumed).to_owned(), size))
}

/// The Combat map draws each area as large as the spell's own rule makes it. Each known difference is
/// named with its reason, and a name that agrees has to go.
#[test]
fn the_map_draws_each_spells_area_as_its_rule_has_it() {
    // The map draws a 5-foot cube, and its rule covers a 7-foot sphere.
    let undecided = ["cloud_of_daggers"];
    // Its rule holds its size: `map_web_fills_the_chosen_point` plays it.
    let sized_by_its_rule = ["web"];
    // It grows with the slot, and the map draws the smallest.
    let grows = ["fog_cloud"];
    let definitions = runtime_block("definitions");
    let (mut differs, mut unsized_, mut growing, mut drawn) = (vec![], vec![], vec![], 0);
    for (name, choice) in definitions["srd_map_cast_choices"].as_object().unwrap() {
        let (Some(shape), Some(size)) = (choice["shape"].as_str(), choice["size"].as_f64()) else { continue };
        drawn += 1;
        let spell = &definitions["spells"][name.as_str()];
        match area_of(spell) {
            None => unsized_.push(name.as_str()),
            Some((ruled, feet)) if feet != size || !(ruled.is_empty() || ruled == shape) => {
                differs.push(name.as_str());
            }
            Some(_) => {}
        }
        if ["radius_per_slot_level", "area_per_slot_level"]
            .iter()
            .any(|step| spell[*step].as_f64().is_some_and(|feet| feet > 0.0))
        {
            growing.push(name.as_str());
        }
    }
    assert!(drawn > 0, "the map draws no spell's area");
    assert_eq!(differs, undecided, "the map draws these spells' areas differently from their rules");
    assert_eq!(unsized_, sized_by_its_rule, "these spells' profiles give no area to compare");
    assert_eq!(growing, grows, "these spells' areas grow with the slot, and the map draws one size");
}

/// `definitions.srd_ammunition` is every kind of ammunition a weapon shoots and nothing else but the dart, a
/// weapon that is thrown by the piece. A kind missing here would be bought and never counted as shots.
#[test]
fn every_kind_of_ammunition_a_weapon_shoots_is_counted() {
    let definitions = runtime_block("definitions");
    let weapons = definitions["weapons"].as_object().unwrap();
    let mut shot: Vec<&str> =
        weapons.values().filter_map(|weapon| weapon.get("ammunition_type")?.as_str()).collect();
    assert!(weapons.contains_key("dart"), "darts are weapons");
    shot.push("dart");
    shot.sort_unstable();
    shot.dedup();
    let mut counted: Vec<&str> =
        definitions["srd_ammunition"].as_array().unwrap().iter().map(|kind| kind.as_str().unwrap()).collect();
    counted.sort_unstable();
    assert_eq!(counted, shot);
}
