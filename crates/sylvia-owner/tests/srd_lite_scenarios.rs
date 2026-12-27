//! SRD Lite played through the production session loop: scripted GM turns (tool calls and
//! narration) on a campaign with a ready party, the bundled SRD Lite installed exactly as it
//! ships, through the Builder's scenario runner (`run_scenario`, the owner's `scenario_owner`).
//!
//! Each scenario reproduces a play problem a release fight found, and states what the engine
//! must do instead. The party is the shipped Rift Awakening party, built as a ready campaign
//! builds it (`verify_initial_character_state` over the Character File's state).

use serde_json::{json, Value as J};
use std::path::{Path, PathBuf};
use sylvia_agent::builder::ruleset_tests::{run_scenario, run_scenario_through_updates};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::character_building::{Character, Rules, Stage};
use sylvia_app::initial_character_state::{
    initialize_campaign_character_state, materialize_initial_character_state, verify_initial_character_state,
};
use sylvia_app::result_cards::project_result_card;
use sylvia_app::shipped_rules;
use sylvia_base::JsonMap;
use sylvia_domain::package_library::manifest_from_record;
use sylvia_owner::ruleset_test_worker::scenario_owner;

#[path = "magic_items/plus_armor.rs"]
mod magic_items_plus_armor;
#[path = "magic_items/plus_weapon.rs"]
mod magic_items_plus_weapon;
#[path = "srd_lite_scenarios/weapon_masteries.rs"]
mod weapon_masteries;

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[path = "srd_lite_scenarios/creature_entries.rs"]
mod creature_entries;

fn read_json(path: &str) -> J {
    serde_json::from_slice(&std::fs::read(repository().join(path)).unwrap()).unwrap()
}

/// A scratch folder, removed afterwards.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("sylvia-srd-scenario-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One member of the shipped Rift Awakening party as a scenario participant, and its SRD entity
/// state as a ready campaign stores it.
/// `role` overrides the party role (a `companion` is the GM's to play).
fn rift_member(index: usize, id: &str, role: Option<&str>) -> (J, J) {
    let ready = read_json("app-data/campaign/ready-campaigns.json");
    let rift = ready["campaigns"].as_array().unwrap().iter().find(|c| c["id"] == "rift-awakening").unwrap();
    let member = &rift["party"][index];
    let character = &member["character"];
    let record = read_json("rulesets/srd-lite/package-record.json");
    let declaration = &record["participant_artifacts"][0];
    let mut data = character["participant"].as_object().unwrap().clone();
    data.insert("party_role".into(), role.map_or_else(|| member["role"].clone(), J::from));
    let calculations: Vec<J> = declaration["initial_state_calculations"].as_array().unwrap().clone();
    let state = verify_initial_character_state(
        &J::Object(data.clone()),
        character["entity_state"].as_object().unwrap(),
        declaration["entity_state_schema"].as_object().unwrap(),
        &calculations,
        declaration.get("initial_state_validation"),
        character.get("setting_data"),
    )
    .unwrap();
    let participant = json!({
        "id": id,
        "kind": declaration["kind"],
        "schema_id": declaration["schema_id"],
        "data": data,
    });
    (participant, J::Object(state))
}

/// A body on a mapped field, 5 ft cells, plain light.
fn body(id: &str, at: [f64; 3], creature_type: &str) -> J {
    json!({
        "id": id, "map_id": "field", "position": at,
        "footprint": {"kind": "box", "half_extents": [0.4, 0.4]}, "height": 6, "facing": [1, 0],
        "active": true, "movement": "blocking", "visibility": "opaque",
        "metadata": {"participant_ref": id, "plane": "material", "lighting": "bright",
                     "creature_type": creature_type, "player": {"label": id, "kind": "creature"}}
    })
}

fn field(bodies: Vec<J>) -> J {
    json!({"format": 1,
        "map": {"id": "field", "revision": 1, "bounds": {"min": [-60, -60, 0], "max": [60, 60, 20]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [-60, -60]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 20}]},
        "entities": bodies, "geometry": [], "zones": [], "terrain": []})
}

fn tool(name: &str, arguments: J) -> J {
    json!({"kind": "tool", "tool": name, "arguments": arguments})
}

fn wolf() -> J {
    tool(
        "prepare_srd_creature",
        json!({"creature_id": "wolf-1", "name": "Wolf", "source": "SRD 5.2.1 Wolf stat block.",
               "armor_class": 12, "hit_points": 11, "speed": 40, "size_rank": 2,
               "initiative_modifier": 2, "creature_type": "beast",
               "strength_score": 14, "dexterity_score": 15, "constitution_score": 12,
               "intelligence_score": 3, "wisdom_score": 12, "charisma_score": 6,
               "strength_save": 2, "dexterity_save": 2, "constitution_save": 1,
               "intelligence_save": -4, "wisdom_save": 1, "charisma_save": -2}),
    )
}

/// What the scenario's campaign saw, one line each: every action the GM's calls committed or
/// failed, and every session message (tool results and refusals included), shortened.
fn trace(directory: &Path) -> Vec<String> {
    let database = directory.join("campaign.sqlite3");
    let Ok(connection) =
        rusqlite::Connection::open_with_flags(&database, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return vec!["no campaign database".into()];
    };
    let clip = |text: String| text.chars().take(4000).collect::<String>();
    let mut lines = Vec::new();
    let mut actions = connection
        .prepare("SELECT tool_name, status, result_json FROM actions ORDER BY resulting_revision")
        .unwrap();
    for row in actions
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?))
        })
        .unwrap()
    {
        let (tool, status, result) = row.unwrap();
        lines.push(clip(format!("ACTION {tool} {status} {result}")));
    }
    if let Ok(state) =
        connection.query_row("SELECT value_json FROM campaign_state WHERE state_key = 'state'", [], |row| {
            row.get::<_, String>(0)
        })
    {
        let state: J = serde_json::from_str(&state).unwrap_or(J::Null);
        lines.push(format!(
            "PENDING actions={} stack={} movement={}",
            state["pending_srd_actions"], state["pending_srd_action_stack"], state["pending_srd_movement"]
        ));
        lines.push(format!(
            "SCENE geometry={} zones={}",
            state["spatial_scene"]["geometry"], state["spatial_scene"]["zones"]
        ));
        lines.push(format!("RETREAT {}", state["reaction_retreat"]));
        for body in state["spatial_scene"]["entities"].as_array().into_iter().flatten() {
            lines.push(format!("BODY {} at {}", body["id"], body["position"]));
        }
    }
    if let Ok(entities) = connection.query_row(
        "SELECT value_json FROM campaign_state WHERE state_key = 'entities'",
        [],
        |row| row.get::<_, String>(0),
    ) {
        let entities: J = serde_json::from_str(&entities).unwrap_or(J::Null);
        for (id, entity) in entities.as_object().into_iter().flatten() {
            lines.push(format!(
                "ENTITY {id} saves={} type={} hp={} action={} bonus={} attack={} reaction={}",
                entity["saving_throw_modifiers"],
                entity["creature_type"],
                entity["hp"],
                entity["action"],
                entity["bonus_action"],
                entity["attack"],
                entity["reaction_available"]
            ));
        }
    }
    if let Ok(combat) =
        connection.query_row("SELECT value_json FROM campaign_state WHERE state_key = 'combat'", [], |row| {
            row.get::<_, String>(0)
        })
    {
        let combat: J = serde_json::from_str(&combat).unwrap_or(J::Null);
        lines.push(format!(
            "COMBAT phase={} actor={} kind={} can_act={} prepared={}",
            combat["phase"],
            combat["active_actor"],
            combat["active_actor_kind"],
            combat["active_actor_can_act"],
            combat["active_actor_prepared_spells"]
        ));
    }
    // A scenario refused before its campaign was made has no messages; its result says why.
    let Ok(mut messages) = connection
        .prepare("SELECT kind, content_json FROM agent_session_messages ORDER BY session_id, sequence")
    else {
        return lines;
    };
    for row in messages.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).unwrap()
    {
        let (kind, content) = row.unwrap();
        lines.push(clip(format!("MESSAGE {kind} {content}")));
    }
    lines
}

/// Scenarios run one at a time: the scripted dice are installed process-wide.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Whether this run plays `id`: `SYLVIA_SRD_SCENARIO_SHARD=i/n` plays the scenarios whose id
/// hashes (FNV-1a) to share `i` of `n`, so check.sh can spread them; unset, it plays every one.
fn in_this_shard(id: &str) -> bool {
    let Ok(shard) = std::env::var("SYLVIA_SRD_SCENARIO_SHARD") else { return true };
    let (index, count) = shard.split_once('/').expect("SYLVIA_SRD_SCENARIO_SHARD is i/n");
    let (index, count): (u64, u64) = (index.parse().unwrap(), count.parse().unwrap());
    let hash = id
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3));
    hash % count + 1 == index
}

/// Run one scenario on the bundled SRD Lite; the runner's whole result. A scenario in another
/// share passes without playing. The saved campaign must pass the owner's startup integrity check
/// (a GM call with measured facts once saved its measured inputs under its request's hash).
fn play(scenario: J) -> JsonMap {
    play_then(scenario, passes_startup_check)
}

/// [`play`], then `saved` reads the scenario's campaign database before it is deleted.
fn play_then(scenario: J, saved: impl FnOnce(&Path)) -> JsonMap {
    play_package(scenario, |_| BundledSources::from_repository_root(&repository()), saved)
}

/// [`play_then`] on the SRD Lite that `sources` gives, from a scratch folder of its own.
fn play_package(
    scenario: J,
    sources: impl FnOnce(&Path) -> BundledSources,
    saved: impl FnOnce(&Path),
) -> JsonMap {
    let id = scenario["id"].as_str().unwrap();
    if !in_this_shard(id) {
        println!("{id}: played in another SYLVIA_SRD_SCENARIO_SHARD");
        return JsonMap::from_iter([("status".to_owned(), json!("passed"))]);
    }
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let scenario = scenario.as_object().unwrap().clone();
    let name = scenario["id"].as_str().unwrap().to_owned();
    let package = Scratch::new(&format!("{name}-package"));
    let archive = BundledPackages::new(sources(&package.0)).bundled_srd_archive().unwrap();
    let scratch = Scratch::new(&name);
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
    let result = runtime.block_on(async {
        tokio::time::timeout(
            std::time::Duration::from_secs(300),
            run_scenario(&archive, &scenario, &scratch.0, &scenario_owner),
        )
        .await
        .unwrap_or_else(|_| panic!("{name}: no result after 300 s"))
    });
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    for line in trace(&scratch.0) {
        println!("{line}");
    }
    saved(&scratch.0);
    without_known_gaps(result, false)
}

/// A scenario whose steps all passed and that met only gaps the shipped rules are known to have
/// passes, if its rules may have them. Any other value a rule can't work out keeps failing it.
fn without_known_gaps(mut result: JsonMap, may_have_them: bool) -> JsonMap {
    let steps_passed = result["steps"]
        .as_array()
        .is_some_and(|steps| !steps.is_empty() && steps.iter().all(|step| step["status"] == "passed"));
    let known = |failure: &J| {
        let text = |key: &str| failure[key].as_str().unwrap_or_default();
        text("code") == "value_not_worked_out" && shipped_rules::is_listed(text("rule"), text("value"))
    };
    let Some(failures) = result.get("failures").and_then(J::as_array) else { return result };
    if may_have_them && steps_passed && failures.iter().all(known) {
        result.insert("status".into(), "passed".into());
        result.remove("failures");
    }
    result
}

/// Rules that may have the shipped rules' gaps may meet those and no other one, and rules that may
/// not may meet none.
#[test]
fn only_a_listed_gap_is_let_through() {
    let meets = |gaps: &[(&str, &str)], may_have_them: bool| {
        let failures: Vec<J> = gaps
            .iter()
            .map(|(rule, value)| json!({"code": "value_not_worked_out", "rule": rule, "value": value}))
            .collect();
        let result = json!({"status": "failed", "steps": [{"status": "passed"}], "failures": failures});
        passed(&without_known_gaps(result.as_object().unwrap().clone(), may_have_them))
    };
    let shipped: Vec<(&str, &str)> = shipped_rules::gaps()
        .iter()
        .flat_map(|(rule, values)| values.iter().map(move |value| (rule.as_str(), value.as_str())))
        .collect();
    let one_more = [shipped.clone(), vec![(shipped[0].0, "_another_name")]].concat();
    assert!(meets(&shipped, true));
    assert!(!meets(&one_more, true));
    assert!(!meets(&shipped, false));
}

/// The startup integrity check of the scenario's saved campaign, as the owner runs it on open.
fn passes_startup_check(directory: &Path) {
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    sylvia_store::stored::verify_stored_authority(&connection).expect("the saved campaign opens");
}

fn passed(result: &JsonMap) -> bool {
    result.get("status") == Some(&json!("passed"))
}

/// What every action that a waiting move holds up is told.
const MOVE_WAITS: &str =
    "A move is waiting: the Game Master settles its Opportunity Attack, then finishes or cancels it. \
     If nothing happens, ask the Game Master to finish or cancel it.";

/// The harness itself on the shipped SRD Lite: a ready-party fight starts, the engine begins the
/// bard's turn, and her declared Dodge resolves it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_ready_party_fight_starts_and_the_bard_dodges() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let scenario = json!({
        "id": "bard-dodges",
        "description": "The player bard starts a fight with a wolf and takes the Dodge action.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
        "steps": [{
            "kind": "gm_turn",
            "message": "I keep my guard up against the wolf.",
            "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
                tool("take_dodge_action", json!({"actor": "neri"})),
                {"kind": "narration", "text": "Neri keeps her guard up."}
            ],
            "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Sleep (a creature-area spell) at a point beside a wolf, with the ready party's bard on the
/// map. The party's characters have no saved `creature_type`; the cast must still begin (not be
/// refused with "Cone creature proxy needs its actual typed mechanics actor"), and its window
/// complete.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn sleep_resolves_with_the_ready_party_on_the_map() {
    // The bard is played as a companion, so the GM decides her turn and is offered its own
    // casting tool; the area check sees the same ready-party body either way.
    let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
    let scenario = json!({
        "id": "sleep-with-party",
        "description": "The ready bard casts Sleep beside a wolf in a mapped fight.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 3}],
        "steps": [{
            "kind": "gm_turn",
            "message": "I cast Sleep on the wolf.",
            "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
                tool("begin_srd_spell_action", json!({
                    "spell": "sleep", "caster": "neri", "caster_state": "neri",
                    "slot_resource": "spell_slot_1", "verbal_component_available": true,
                    "somatic_component_available": true, "material_component_available": true, "material_item_ids": ["lute"],
                    "spell_arguments": {"environment_origin": [35, 0, 0]}})),
                tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
                tool("end_combat_encounter", json!({"end_reason": "fighting_stopped"})),
                {"kind": "narration", "text": "Sleep drifts over the wolf."}
            ],
            "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A spell's range to a point counts squares too. The bard casts Sleep at a point 12
/// squares away diagonally: 60 ft on the grid, Sleep's range, where the straight line (84.9 ft)
/// refused it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn sleep_reaches_a_point_at_its_range_diagonally() {
    let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
    let scenario = json!({
        "id": "sleep-diagonal-range",
        "description": "The bard casts Sleep at a point 60 ft away diagonally.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 3}],
        "steps": [{
            "kind": "gm_turn",
            "message": "I cast Sleep on the wolf across the field.",
            "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [-30.0, -30.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 25.0, 0.0], "beast")])]})),
                tool("begin_srd_spell_action", json!({
                    "spell": "sleep", "caster": "neri", "caster_state": "neri",
                    "slot_resource": "spell_slot_1", "verbal_component_available": true,
                    "somatic_component_available": true, "material_component_available": true, "material_item_ids": ["lute"],
                    "spell_arguments": {"environment_origin": [30, 30, 0]}})),
                tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
                tool("end_combat_encounter", json!({"end_reason": "fighting_stopped"})),
                {"kind": "narration", "text": "Sleep drifts over the wolf."}
            ],
            "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The same Sleep, with the bard as the player character. Starting the fight leaves her
/// declared intent pending, so the GM is offered only the tools that resolve it; casting must be
/// among them.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_player_bard_casts_sleep_on_her_turn() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let scenario = json!({
        "id": "player-sleep",
        "description": "The player bard casts Sleep beside a wolf on her turn.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 3}],
        "steps": [{
            "kind": "gm_turn",
            "message": "I cast Sleep on the wolf.",
            "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
                tool("cast_spell", json!({
                    "spell": "sleep", "caster": "neri", "caster_state": "neri",
                    "slot_resource": "spell_slot_1", "verbal_component_available": true,
                    "somatic_component_available": true, "material_component_available": true,
                    "material_item_ids": ["lute"], "environment_origin": [35, 0, 0]})),
                {"kind": "narration", "text": "Sleep drifts over the wolf."}
            ],
            "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A creature prepared with ability scores and no `*_save` inputs saves with its ability
/// modifiers, as a creature that isn't proficient does (SRD 5.2.1). Before 0.3.30 its saving
/// throw modifiers were empty: Sleep was accepted at begin, then its completion failed with the
/// generic `tool_execution_failed` ("Mapping key 'wisdom' is unavailable").
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_without_prepared_saves_uses_its_ability_modifiers() {
    let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
    let mut wolf = wolf();
    let arguments = wolf["arguments"].as_object_mut().unwrap();
    for ability in ["strength", "dexterity", "constitution", "intelligence", "wisdom", "charisma"] {
        arguments.remove(&format!("{ability}_save"));
    }
    let scenario = json!({
        "id": "sleep-without-saves",
        "description": "Sleep on a wolf prepared with ability scores and no saves.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 3}],
        "steps": [{
            "kind": "gm_turn",
            "message": "I cast Sleep on the wolf.",
            "replies": [
                wolf,
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
                tool("begin_srd_spell_action", json!({
                    "spell": "sleep", "caster": "neri", "caster_state": "neri",
                    "slot_resource": "spell_slot_1", "verbal_component_available": true,
                    "somatic_component_available": true, "material_component_available": true,
                    "material_item_ids": ["lute"],
                    "spell_arguments": {"environment_origin": [35, 0, 0]}})),
                tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
                tool("end_combat_encounter", json!({"end_reason": "fighting_stopped"})),
                {"kind": "narration", "text": "Sleep drifts over the wolf."}
            ],
            "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A wall as the GM wrote it in the 0.4.1 release fight: no `occupies_cells`, no `metadata`.
fn yard_wall(id: &str, min: [f64; 3], max: [f64; 3]) -> J {
    json!({"id": id, "map_id": "field", "active": true, "movement": "blocking", "visibility": "opaque",
           "volume": {"kind": "box", "min": min, "max": max},
           "destroyed": {"active": false, "movement": "passable", "visibility": "clear"}})
}

fn walled_fight(geometry: Vec<J>, zones: Vec<J>) -> J {
    let mut scene =
        field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"), body("wolf-1", [30.0, 0.0, 0.0], "beast")]);
    scene["geometry"] = J::Array(geometry);
    scene["zones"] = J::Array(zones);
    tool(
        "start_combat_encounter_entities",
        json!({
        "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
        "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene]}),
    )
}

/// Walls (and a zone) without `occupies_cells` and `metadata` start the fight. Before
/// 0.3.30 the scene failed deep inside `spatial_query` ("Spatial object uses a closed schema at
/// $.geometry[0]") and the GM got the generic `tool_execution_failed`. The package now fills
/// `occupies_cells` (the engine's own default, true) and `metadata` ({}) before the scene is
/// admitted.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn walls_without_occupies_cells_or_metadata_start_the_fight() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let zone = json!({"id": "yard-puddle", "map_id": "field",
                      "shape": {"kind": "cylinder", "center": [10, 10, 0], "radius": 5, "height": 1}});
    let scenario = json!({
        "id": "walls-start-the-fight",
        "description": "The GM starts a fight in a yard with two walls written without defaults.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
        "steps": [{
            "kind": "gm_turn",
            "message": "I keep my guard up against the wolf.",
            "replies": [
                wolf(),
                walled_fight(vec![yard_wall("yard-facade-west", [0.0, 14.0, 0.0], [10.0, 15.0, 12.0]),
                                  yard_wall("yard-facade-east", [40.0, 14.0, 0.0], [50.0, 15.0, 12.0])],
                             vec![zone]),
                tool("take_dodge_action", json!({"actor": "neri"})),
                {"kind": "narration", "text": "Neri keeps her guard up between the walls."}
            ],
            "expect": [
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "state", "path": ["sylvia.srd-lite.bg3.state", "spatial_scene", "geometry", 0, "id"], "equals": "yard-facade-west"},
                {"subject": "state", "path": ["sylvia.srd-lite.bg3.state", "spatial_scene", "geometry", 0, "occupies_cells"], "equals": true},
                {"subject": "state", "path": ["sylvia.srd-lite.bg3.state", "spatial_scene", "geometry", 1, "metadata"], "equals": {}},
                {"subject": "state", "path": ["sylvia.srd-lite.bg3.state", "spatial_scene", "zones", 0, "metadata"], "equals": {}}
            ]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A wall without its volume is refused before initiative (the scripted dice allow no
/// roll), and the refusal names the field instead of the generic `tool_execution_failed`: the
/// typed `combat_scenes` schema lets the host's input check name the path.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_wall_without_its_volume_is_refused_before_initiative() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut wall = yard_wall("yard-facade-west", [0.0, 14.0, 0.0], [10.0, 15.0, 12.0]);
    wall.as_object_mut().unwrap().remove("volume");
    let scenario = json!({
        "id": "wall-without-volume",
        "description": "The GM starts a fight with a wall that has no volume.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [],
        "steps": [{
            "kind": "gm_turn",
            "message": "I keep my guard up against the wolf.",
            "replies": [
                wolf(),
                walled_fight(vec![wall], vec![]),
                {"kind": "narration", "text": "The yard holds its breath."}
            ],
            "expect": [
                {"subject": "tool_results", "path": [1, "result", "code"], "equals": "mechanics_validation_failed"},
                {"subject": "tool_results", "path": [1, "result", "validation", "field_paths"],
                 "equals": ["combat_scenes[0].geometry[0].volume"]}
            ]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The companion bard casts Dissonant Whispers at a wolf `distance` ft away. `rolls` follow the
/// two initiative rolls; `after` follows the cast's completion.
fn whispers_cast() -> Vec<J> {
    vec![
        tool(
            "begin_srd_spell_action",
            json!({
            "spell": "dissonant_whispers", "caster": "neri", "caster_state": "neri",
            "slot_resource": "spell_slot_1", "verbal_component_available": true, "target": "wolf-1"}),
        ),
        tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
    ]
}

fn whispers_fight(id: &str, wolf: J, distance: f64, rolls: Vec<J>, after: Vec<J>, expect: J) -> JsonMap {
    whispers_fight_after(id, wolf, distance, vec![], rolls, after, expect)
}

/// `whispers_fight` with `before` the cast.
fn whispers_fight_after(
    id: &str,
    wolf: J,
    distance: f64,
    before: Vec<J>,
    rolls: Vec<J>,
    after: Vec<J>,
    expect: J,
) -> JsonMap {
    let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
    let mut replies = vec![
        wolf,
        tool(
            "start_combat_encounter_entities",
            json!({
            "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [distance, 0.0, 0.0], "beast")])]}),
        ),
    ];
    replies.extend(before);
    replies.extend(whispers_cast());
    replies.extend(after);
    replies.push(json!({"kind": "narration", "text": "The whispers find the wolf."}));
    let mut all_rolls = vec![json!({"sides": 20, "value": 15}), json!({"sides": 20, "value": 5})];
    all_rolls.extend(rolls);
    play(json!({
        "id": id,
        "description": "The companion bard casts Dissonant Whispers at a wolf, which fails its save.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": all_rolls,
        "steps": [{"kind": "gm_turn", "message": "I whisper the wolf's doom at it.", "replies": replies,
                   "expect": expect}]
    }))
}

/// The wolf's failed Wisdom save (3 + 1) and the 3d6 Psychic damage.
fn failed_save(damage: [i64; 3]) -> Vec<J> {
    let mut rolls = vec![json!({"sides": 20, "value": 3})];
    rolls.extend(damage.iter().map(|value| json!({"sides": 6, "value": value})));
    rolls
}

fn retreat(id: &str) -> J {
    tool(id, json!({"target_state": "wolf-1"}))
}

fn wolf_moves_to(x: f64) -> J {
    tool("move_srd_scene_creature", json!({"actor_state": "wolf-1", "destination": [x, 0, 0]}))
}

fn ends_the_fight() -> J {
    tool("end_combat_encounter", json!({"end_reason": "fighting_stopped"}))
}

/// `actor` records `toward` as hostile, so it can make Opportunity Attacks against it.
fn hostile(actor: &str, toward: &str) -> J {
    tool(
        "record_srd_creature_relationship",
        json!({"actor_state": actor, "toward_state": toward, "attitude": "hostile"}),
    )
}

const LASTING: &str = "sylvia.srd-lite.bg3.state";
const ENTITIES: &str = "sylvia.srd-lite.bg3.entities";

/// A failed Dissonant Whispers save spends the target's Reaction, and it moves as far from
/// the caster as its Speed allows (SRD 5.2.1). Before 0.3.30 the wolf took the damage and stayed
/// beside the bard. Now the failed save owes a retreat: the GM starts it, moves the wolf with the
/// ordinary scene movement (so Opportunity Attacks apply), and finishes it; the bard's turn then
/// resumes (here, to end the fight).
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn dissonant_whispers_makes_the_target_flee_with_its_reaction() {
    let result = whispers_fight(
        "whispers-flee",
        wolf(),
        10.0,
        failed_save([2, 3, 4]),
        vec![
            retreat("begin_srd_reaction_retreat"),
            wolf_moves_to(50.0),
            retreat("finish_srd_reaction_retreat"),
            ends_the_fight(),
        ],
        json!([
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            {"subject": "tool_results", "path": [6, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 2},
            {"subject": "state", "path": [ENTITIES, "wolf-1", "last_reaction"], "equals": "dissonant_whispers_retreat"},
            {"subject": "state", "path": [LASTING, "reaction_retreat"], "equals": null},
            {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 1, "position"],
             "equals": [50.0, 0.0, 0.0]}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Ending the bard's turn while the retreat
/// is owed ends the retreat where the wolf is (`end_srd_reaction_retreat`) before the turn ends,
/// and the turn's result lists it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn ending_the_turn_resolves_an_owed_retreat_first() {
    let result = whispers_fight(
        "whispers-turn-ends",
        wolf(),
        10.0,
        failed_save([2, 3, 4]),
        vec![tool("end_combat_turn", json!({})), ends_the_fight()],
        json!([
            {"subject": "tool_results", "path": [4, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [4, "result", "result", "resolved_first", 0, "tool"],
             "equals": "end_srd_reaction_retreat"},
            {"subject": "state", "path": [LASTING, "reaction_retreat"], "equals": null},
            {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 1, "position"],
             "equals": [10.0, 0.0, 0.0]}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The retreat can't stop short while the wolf has Speed left and a route away; the refusal
/// says what is missing.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_retreat_cannot_stop_short() {
    let result = whispers_fight(
        "whispers-retreat-short",
        wolf(),
        10.0,
        failed_save([2, 3, 4]),
        vec![
            retreat("begin_srd_reaction_retreat"),
            wolf_moves_to(30.0),
            retreat("finish_srd_reaction_retreat"),
            wolf_moves_to(50.0),
            retreat("finish_srd_reaction_retreat"),
            ends_the_fight(),
        ],
        json!([
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            {"subject": "tool_results", "path": [6, "result", "reason"],
             "equals": "The retreating creature must move its full Speed away from the caster, and it has movement left. If the safest route away ends sooner, pass route_ended true. Check input 'route_ended'."},
            {"subject": "tool_results", "path": [8, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [LASTING, "reaction_retreat"], "equals": null}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The retreating wolf leaves the bard's reach and provokes her Opportunity Attack, which
/// drops it. The retreat then ends where it fell, and the bard's turn resumes. Before 0.3.30 a
/// character never had the Opportunity Attack Reaction.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_opportunity_attack_can_drop_the_retreating_target() {
    let mut rolls = failed_save([2, 3, 4]);
    rolls.extend([json!({"sides": 20, "value": 18}), json!({"sides": 4, "value": 3})]);
    let result = whispers_fight_after(
        "whispers-opportunity",
        wolf(),
        5.0,
        vec![hostile("neri", "wolf-1")],
        rolls,
        vec![
            retreat("begin_srd_reaction_retreat"),
            wolf_moves_to(45.0),
            tool(
                "prepare_srd_coordinate_opportunity",
                json!({
                "reactor_state": "neri", "actor_can_see_target": true, "target_can_see_actor": true,
                "take_reaction": true, "weapon": "dagger"}),
            ),
            tool(
                "resolve_opportunity_attack",
                json!({
                "target_is_charmer": false, "fear_source_in_sight": false, "advantage": false,
                "disadvantage": false}),
            ),
            retreat("finish_srd_reaction_retreat"),
            ends_the_fight(),
        ],
        json!([
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 0},
            {"subject": "state", "path": [LASTING, "reaction_retreat"], "equals": null}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Ending the fight while a retreat is owed releases it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn ending_the_fight_releases_an_owed_retreat() {
    let result = whispers_fight(
        "whispers-fight-ends",
        wolf(),
        10.0,
        failed_save([1, 1, 1]),
        vec![ends_the_fight()],
        json!([
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            {"subject": "tool_results", "path": [4, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 8},
            {"subject": "state", "path": [LASTING, "reaction_retreat"], "equals": null}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A wolf that already spent its Reaction (on an Opportunity Attack as the bard stepped
/// back) owes no retreat after failing its save; the damage still applies.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_target_without_its_reaction_owes_no_retreat() {
    let mut rolls = vec![json!({"sides": 20, "value": 1})];
    rolls.extend(failed_save([1, 1, 1]));
    let result = whispers_fight_after(
        "whispers-no-reaction",
        wolf(),
        5.0,
        vec![
            hostile("wolf-1", "neri"),
            tool("move_srd_scene_creature", json!({"actor_state": "neri", "destination": [-10, 0, 0]})),
            tool(
                "prepare_srd_coordinate_opportunity",
                json!({
                "reactor_state": "wolf-1", "actor_can_see_target": true, "target_can_see_actor": true,
                "take_reaction": true, "attack_ability": "strength", "attack_modifier": 4,
                "damage_dice_count": 2, "damage_die_size": "4", "damage_modifier": 2,
                "damage_type": "piercing"}),
            ),
            tool(
                "resolve_opportunity_attack",
                json!({
                "target_is_charmer": false, "fear_source_in_sight": false, "advantage": false,
                "disadvantage": false}),
            ),
            tool("complete_srd_coordinate_movement", json!({"continue_movement": true})),
        ],
        rolls,
        vec![ends_the_fight()],
        json!([
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 8},
            {"subject": "state", "path": [ENTITIES, "wolf-1", "last_reaction"], "equals": "opportunity_attack"},
            {"subject": "state", "path": [LASTING, "reaction_retreat"], "equals": null}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A target with Speed 0 can't move, so no retreat is owed and its Reaction is kept; the
/// damage still applies.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_target_that_cannot_move_owes_no_retreat() {
    let mut wolf = wolf();
    wolf["arguments"]["speed"] = json!(0);
    let result = whispers_fight(
        "whispers-speed-zero",
        wolf,
        10.0,
        failed_save([2, 3, 4]),
        vec![ends_the_fight()],
        json!([
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 2},
            {"subject": "state", "path": [ENTITIES, "wolf-1", "reaction_available"], "equals": true},
            {"subject": "state", "path": [LASTING, "reaction_retreat"], "equals": null}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Neri (the player bard) and Bram (a companion fighter) from the Rift party.
fn bard_and_fighter() -> (Vec<J>, J) {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let (fighter, fighter_state) = rift_member(1, "bram", None);
    (vec![bard, fighter], json!({"neri": bard_state, "bram": fighter_state}))
}

fn inspire(ally: &str, distance: f64) -> J {
    tool(
        "use_srd_bardic_inspiration",
        json!({"actor": "neri", "actor_state": "neri", "ally_state": ally,
                                              "ally_distance": distance, "ally_can_see_or_hear_bard": true}),
    )
}

/// The player bard gives Bram a Bardic Inspiration die with her Bonus Action in a fight.
/// Before 0.3.30 SRD Lite had no operation for it: the ready bard showed 3 uses, and the GM had to
/// refuse.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_bard_gives_bardic_inspiration_in_a_fight() {
    let (participants, entities) = bard_and_fighter();
    let scenario = json!({
        "id": "bardic-inspiration-grant",
        "description": "The player bard inspires Bram as a Bonus Action at the start of a fight.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": entities}],
        "participants": participants,
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
        "steps": [{
            "kind": "gm_turn",
            "message": "I give Bram a Bardic Inspiration.",
            "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
                inspire("bram", 10.0),
                {"kind": "narration", "text": "Neri sings a bright phrase to Bram."}
            ],
            "expect": [
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "state", "path": [ENTITIES, "bram", "bardic_inspiration_die", "sides"], "equals": 6},
                {"subject": "state", "path": [ENTITIES, "bram", "bardic_inspiration_die", "source"], "equals": "neri"},
                {"subject": "state", "path": [ENTITIES, "neri", "resources", "bardic_inspiration"], "equals": 2},
                {"subject": "state", "path": [ENTITIES, "neri", "bonus_action"], "equals": 0}
            ]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A creature holds one die at a time, and the ally must be within 60 feet; each refusal
/// says why and spends nothing.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn bardic_inspiration_refusals_name_the_rule() {
    let (participants, entities) = bard_and_fighter();
    let scenario = json!({
        "id": "bardic-inspiration-refusals",
        "description": "Out of combat, the bard inspires Bram, then tries again and tries too far away.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": entities}],
        "participants": participants,
        "rolls": [],
        "steps": [{
            "kind": "gm_turn",
            "message": "I inspire Bram before we go in.",
            "replies": [
                inspire("bram", 70.0),
                inspire("bram", 10.0),
                inspire("bram", 10.0),
                {"kind": "narration", "text": "Bram grins."}
            ],
            "expect": [
                {"subject": "tool_results", "path": [0, "result", "reason"],
                 "equals": "The creature must be within 60 feet of the bard. Check input 'ally_distance'."},
                {"subject": "tool_results", "path": [2, "result", "reason"],
                 "equals": "That creature already holds a Bardic Inspiration die."},
                {"subject": "state", "path": [ENTITIES, "neri", "resources", "bardic_inspiration"], "equals": 2}
            ]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bram fails a check while holding the die; as a character he is asked whether to roll it,
/// and the turn waits for the answer.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_character_holding_the_die_is_asked_after_a_failed_check() {
    let (participants, entities) = bard_and_fighter();
    let scenario = json!({
        "id": "bardic-inspiration-ask",
        "description": "Bram holds the die and fails an Athletics check.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": entities}],
        "participants": participants,
        "rolls": [{"sides": 20, "value": 5}],
        "steps": [{
            "kind": "gm_turn",
            "message": "Bram tries to force the gate.",
            "replies": [
                inspire("bram", 10.0),
                tool("d20_test", json!({"actor": "bram", "actor_state": "bram", "kind": "ability_check",
                                        "ability": "strength", "skill": "athletics", "target_number": 15,
                                        "circumstantial_modifier": 0, "advantage": false,
                                        "disadvantage": false})),
            ],
            "expect": [
                {"subject": "receipt", "path": ["choice", "choice_id"], "equals": "srd-bardic-inspiration"}
            ]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A creature that isn't a character uses its die by itself when it could turn a failure
/// into a success. The bard (oddly, but by the rules) inspires the wolf, then casts Dissonant
/// Whispers: its save of 10 + 1 misses DC 13 by 2, the d6 adds 4, and the save succeeds, so it
/// takes half damage and owes no retreat.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_holding_the_die_uses_it_when_it_could_succeed() {
    let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
    let scenario = json!({
        "id": "bardic-inspiration-creature",
        "description": "The wolf holds a Bardic Inspiration die and makes a Wisdom save.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        // Initiative, the wolf's save (10), its Bardic Inspiration d6 (4), then 3d6 Psychic halved.
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 10},
                  {"sides": 6, "value": 4}, {"sides": 6, "value": 2}, {"sides": 6, "value": 3},
                  {"sides": 6, "value": 4}],
        "steps": [{
            "kind": "gm_turn",
            "message": "I whisper at the wolf.",
            "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [10.0, 0.0, 0.0], "beast")])]})),
                inspire("wolf-1", 10.0),
                tool("begin_srd_spell_action", json!({
                    "spell": "dissonant_whispers", "caster": "neri", "caster_state": "neri",
                    "slot_resource": "spell_slot_1", "verbal_component_available": true, "target": "wolf-1"})),
                tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
                ends_the_fight(),
                {"kind": "narration", "text": "The wolf shakes off most of the whispers."}
            ],
            "expect": [
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 7},
                {"subject": "state", "path": [ENTITIES, "wolf-1", "bardic_inspiration_die"], "equals": null},
                {"subject": "state", "path": [LASTING, "reaction_retreat"], "equals": null}
            ]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Sleep begun without any usable material supply is refused before any
/// casting window opens, with the reason the completion would give, and no slot is spent. SRD
/// Lite's begin checks already reach every refusal its completion has; the host's dry run
/// (action_guarantee_runs.rs proves it on a synthetic runtime) keeps it so for any later gap.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_cast_that_cannot_complete_is_refused_when_it_begins() {
    let (bard, mut bard_state) = rift_member(0, "neri", Some("companion"));
    // An unnamed focus now defaults to the caster's saved supply. Exercise a real shortage.
    bard_state["spell_materials"] = json!([]);
    let scenario = json!({
        "id": "doomed-cast-refused",
        "description": "The bard begins Sleep without a focus or pouch and is refused at once.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
        "steps": [{
            "kind": "gm_turn",
            "message": "I cast Sleep on the wolf.",
            "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
                tool("begin_srd_spell_action", json!({
                    "spell": "sleep", "caster": "neri", "caster_state": "neri",
                    "slot_resource": "spell_slot_1", "verbal_component_available": true,
                    "somatic_component_available": true, "material_component_available": true,
                    "spell_arguments": {"environment_origin": [35, 0, 0]}})),
                ends_the_fight(),
                {"kind": "narration", "text": "Neri reaches for her missing lute."}
            ],
            "expect": [
                {"subject": "tool_results", "path": [2, "result", "code"], "equals": "ruleset_precondition_failed"},
                {"subject": "state", "path": [ENTITIES, "neri", "resources", "spell_slot_1"], "equals": 2}
            ]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A fight on a ground slab with the wolf 10 ft above it, and an Earthquake fissure fall saved
/// against the wolf, which the package hands off when a turn ends.
fn fissure_fight(after: Vec<J>, expect: J, id: &str) -> JsonMap {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut scene =
        field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"), body("wolf-1", [30.0, 0.0, 10.0], "beast")]);
    scene["map"]["bounds"]["min"] = json!([-60, -60, -2]);
    scene["map"]["layers"][0]["min_elevation"] = json!(-2);
    scene["geometry"] = json!([{"id": "ground", "map_id": "field", "active": true, "movement": "blocking",
        "visibility": "opaque", "occupies_cells": false,
        "volume": {"kind": "box", "min": [-60.0, -60.0, -1.0], "max": [60.0, 60.0, 0.0]},
        "metadata": {"ground": true, "plane": "material"},
        "destroyed": {"active": false, "movement": "passable", "visibility": "clear"}}]);
    let mut replies = vec![
        wolf(),
        tool(
            "start_combat_encounter_entities",
            json!({"first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                   "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene]}),
        ),
        tool("take_dodge_action", json!({"actor": "neri"})),
    ];
    replies.extend(after);
    replies.push(json!({"kind": "narration", "text": "The ground gives way under the wolf."}));
    let scenario = json!({
        "id": id,
        "description": "A saved Earthquake fissure drops the wolf when the bard's turn ends.",
        "covers": [],
        "initial_state": [
            {"key": "entities", "value": {"neri": bard_state}},
            {"key": "state", "value": {"has_earthquake_fissure_falls": true, "turn_effects": [
                {"kind": "earthquake_fissure_fall", "active": true, "target": "wolf-1",
                 "source_sha256": "17be018e35fb0282e55954f4b5ddb8fb3336e715278c1d31fd854fec8f00cd84"}]}}
        ],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 6, "value": 4}],
        "steps": [{"kind": "gm_turn", "message": "I hold my ground as the earth shakes.",
                   "replies": replies, "expect": expect}]
    });
    play(scenario)
}

/// A turn end that drops a creature into a fall (an Earthquake fissure handed off
/// by `end_combat_turn`) lands it in the same call (`resolved_after`), so the next creature's turn
/// starts with nothing open. Before, completing any fall in a mapped scene failed, and the dry
/// run made the turn end itself fail; and a fall the turn end opened outlived the turn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_fall_the_turn_end_opens_lands_before_the_next_turn() {
    let result = fissure_fight(
        vec![tool("end_combat_turn", json!({})), wolf_moves_to(25.0), ends_the_fight()],
        json!([
            {"subject": "tool_results", "path": [3, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [3, "result", "result", "resolved_after", 0, "tool"],
             "equals": "complete_srd_pending_action"},
            {"subject": "tool_results", "path": [4, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": ["sylvia.srd-lite.bg3.entities", "wolf-1", "hp"], "equals": 7},
            {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 1, "position"],
             "equals": [25.0, 0.0, 0.0]}
        ]),
        "fissure-turn-end",
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The wolf's Bite with the facts the map holds left out: distance and both sight facts.
fn wolf_bites(extra: J) -> J {
    let mut arguments = json!({
        "target": "neri", "attack_mode": "melee", "normal_range": 5, "long_range": 5,
        "target_is_charmer": false, "fear_source_in_sight": false, "attack_name": "Bite",
        "attack_modifier": 4, "damage_expression": "d6", "damage_modifier": 2,
        "damage_type": "piercing", "advantage": false, "disadvantage": false});
    for (key, value) in extra.as_object().unwrap() {
        arguments[key] = value.clone();
    }
    tool("begin_srd_creature_attack", arguments)
}

/// A fight where the bard ends her turn and the wolf, `wolf_x` ft away, acts.
fn wolf_turn(id: &str, wolf_x: f64, after: Vec<J>, rolls: Vec<J>, expect: J) -> JsonMap {
    wolf_turn_at(id, [wolf_x, 0.0, 0.0], after, rolls, expect)
}

/// `wolf_turn` with the wolf at `at`.
fn wolf_turn_at(id: &str, at: [f64; 3], after: Vec<J>, rolls: Vec<J>, expect: J) -> JsonMap {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut replies = vec![
        wolf(),
        tool(
            "start_combat_encounter_entities",
            json!({
            "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", at, "beast")])]}),
        ),
        tool("take_dodge_action", json!({"actor": "neri"})),
        tool("end_combat_turn", json!({})),
    ];
    replies.extend(after);
    replies.push(json!({"kind": "narration", "text": "The wolf lunges."}));
    let mut all_rolls = vec![json!({"sides": 20, "value": 15}), json!({"sides": 20, "value": 5})];
    all_rolls.extend(rolls);
    play(json!({
        "id": id, "description": "The wolf attacks the bard with the map's facts left out.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": all_rolls,
        "steps": [{"kind": "gm_turn", "message": "I wait for the wolf.", "replies": replies, "expect": expect}]
    }))
}

/// The wolf's Bite with its distance and both sight facts left out. On the map the engine
/// measures them (5 ft, gap between the two spaces; each can see the other), the result lists
/// them, and the Bite lands (at Disadvantage: the bard is Dodging).
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_bite_measures_its_distance_and_sight_on_the_map() {
    let result = wolf_turn(
        "measured-bite",
        5.0,
        vec![
            wolf_bites(json!({})),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
            ends_the_fight(),
        ],
        vec![
            json!({"sides": 20, "value": 15}),
            json!({"sides": 20, "value": 14}),
            json!({"sides": 6, "value": 5}),
        ],
        json!([
            {"subject": "tool_results", "path": [4, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [4, "result", "result", "derived_facts"], "equals": [
                {"input": "actor_can_see_target", "value": true, "source": "map"},
                {"input": "attack_distance", "value": 5, "source": "map"},
                {"input": "target_can_see_actor", "value": true, "source": "map"},
                {"input": "target_is_charmer", "value": false, "source": "record"},
                {"input": "witness_state_ids", "value": ["wolf-1"], "source": "map"}]},
            {"subject": "state", "path": [ENTITIES, "neri", "hp"], "equals": 2}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The GM says the wolf is 5 ft away, but on the map it is 30 ft away. The measured
/// distance wins, so the Bite is refused as out of reach before anything is rolled or saved, and
/// the refusal says what was measured (PR 3h): 30 ft from the map, where the GM gave 5.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_measured_distance_wins_over_the_gm_and_decides_reach() {
    let result = wolf_turn(
        "measured-bite-far",
        30.0,
        vec![wolf_bites(json!({"attack_distance": 5})), ends_the_fight()],
        vec![],
        json!([
            {"subject": "tool_results", "path": [4, "result", "code"], "equals": "ruleset_precondition_failed"},
            {"subject": "tool_results", "path": [4, "result", "reason"],
             "equals": "The target must be within this attack's declared reach or range."},
            {"subject": "tool_results", "path": [4, "result", "derived_facts", 1],
             "equals": {"input": "attack_distance", "value": 30, "given": 5, "source": "map"}},
            {"subject": "state", "path": [ENTITIES, "neri", "hp"], "equals": 9}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The grid's diagonal (SRD 5.2.1: on a grid, a diagonal square is 5 ft away): the wolf in the
/// bard's diagonal neighbouring square is within its Bite's 5-ft reach. Before, the gap between
/// the two spaces measured 6 ft and the Bite was refused.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_diagonal_neighbour_is_within_a_five_foot_bite() {
    let result = wolf_turn_at(
        "diagonal-bite",
        [5.0, 5.0, 0.0],
        vec![
            wolf_bites(json!({})),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
            ends_the_fight(),
        ],
        vec![
            json!({"sides": 20, "value": 15}),
            json!({"sides": 20, "value": 14}),
            json!({"sides": 6, "value": 5}),
        ],
        json!([
            {"subject": "tool_results", "path": [4, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [4, "result", "result", "derived_facts", 1],
             "equals": {"input": "attack_distance", "value": 5, "source": "map"}},
            {"subject": "state", "path": [ENTITIES, "neri", "hp"], "equals": 2}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The grid's diagonal for touch: the bard casts Cure Wounds on the fighter in her diagonal
/// neighbouring square, within touch. Before, the centre-to-centre 7.07 ft measured out of touch.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_diagonal_neighbour_is_within_touch() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let (fighter, fighter_state) = rift_member(1, "bram", Some("companion"));
    let result = play(json!({
        "id": "diagonal-touch",
        "description": "The bard touches the fighter in her diagonal neighbouring square.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state}}],
        "participants": [bard, fighter],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5},
                  {"sides": 8, "value": 4}, {"sides": 8, "value": 3}],
        "steps": [{"kind": "gm_turn", "message": "I lay my hand on Bram's wound.", "replies": [
            wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("bram", [5.0, 5.0, 0.0], "humanoid"),
                                             body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
            tool("cast_spell", json!({
                "spell": "cure_wounds", "caster": "neri", "caster_state": "neri", "target": "bram",
                "slot_resource": "spell_slot_1", "verbal_component_available": true,
                "somatic_component_available": true})),
            {"kind": "narration", "text": "Warmth closes Bram's wound."}
        ], "expect": [
            {"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"}
        ]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The grid's diagonal for reach: a 10-ft reach attack on the bard two squares away diagonally
/// lands (10 ft on the grid; 14.1 ft centre to centre, 13 ft by the straight-line gap).
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn two_diagonal_squares_are_within_a_ten_foot_reach() {
    let result = wolf_turn_at(
        "diagonal-reach",
        [10.0, 10.0, 0.0],
        vec![
            wolf_bites(json!({"attack_name": "Lashing Vine", "normal_range": 10, "long_range": 10})),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
            ends_the_fight(),
        ],
        vec![
            json!({"sides": 20, "value": 15}),
            json!({"sides": 20, "value": 14}),
            json!({"sides": 6, "value": 5}),
        ],
        json!([
            {"subject": "tool_results", "path": [4, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [4, "result", "result", "derived_facts", 1, "value"], "equals": 10},
            {"subject": "state", "path": [ENTITIES, "neri", "hp"], "equals": 2}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Oren's Bless on himself and the bard, with the target-list facts left out.
fn oren_blesses(id: &str, extra: J, expect: J) -> JsonMap {
    oren_blesses_edited(id, |_| {}, extra, expect)
}

/// `oren_blesses` with `edit` applied to the cleric's saved state first.
fn oren_blesses_edited(id: &str, edit: impl FnOnce(&mut J), extra: J, expect: J) -> JsonMap {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let (cleric, mut cleric_state) = rift_member(2, "oren", None);
    edit(&mut cleric_state);
    let mut arguments = json!({
        "spell": "bless", "caster": "oren", "caster_state": "oren", "targets": ["neri", "oren"],
        "slot_resource": "spell_slot_1", "verbal_component_available": true,
        "somatic_component_available": true, "material_component_available": true,
        "material_item_ids": ["holy_symbol"]});
    for (key, value) in extra.as_object().unwrap() {
        arguments[key] = value.clone();
    }
    play(json!({
        "id": id, "description": "The cleric blesses himself and the bard.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "oren": cleric_state}}],
        "participants": [bard, cleric],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
        "steps": [{"kind": "gm_turn", "message": "Oren calls a blessing on us.", "replies": [
            wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "oren", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("oren", [0.0, 0.0, 0.0], "humanoid"),
                                             body("neri", [20.0, 15.0, 0.0], "humanoid"),
                                             body("wolf-1", [50.0, 0.0, 0.0], "beast")])]})),
            tool("cast_spell", arguments),
            ends_the_fight(),
            {"kind": "narration", "text": "Light settles on them both."}
        ], "expect": expect}]
    }))
}

/// Bless on a target list with its list facts left out. Sylvia measures each
/// target from the caster and combines them: the farthest is 20 ft (grid), the caster sees and has
/// a clear path to all of them, can't touch them all, and none has cover. No single-target fact is
/// measured, since this cast names no single target.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn bless_measures_its_target_list_on_the_map() {
    let result = oren_blesses(
        "bless-list",
        json!({}),
        json!([
            {"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [2, "result", "result", "derived_facts"], "equals": [
                {"input": "all_targets_have_clear_path", "value": true, "source": "map"},
                {"input": "caster_can_see_all_targets", "value": true, "source": "map"},
                {"input": "caster_can_touch_all_targets", "value": false, "source": "map"},
                {"input": "half_cover_targets", "value": [], "source": "map"},
                {"input": "targets_max_distance", "value": 20, "source": "map"},
                {"input": "three_quarters_cover_targets", "value": [], "source": "map"}]}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// After a fight the map isn't kept current, so Sylvia doesn't measure from it.
/// The fighter stood 30 ft away when the fight ended; the bard's Cure Wounds outside the fight
/// goes by the GM's "within touch". Measured from the old map, it would be out of touch and
/// refused.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn after_a_fight_the_old_map_is_not_measured() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let (fighter, fighter_state) = rift_member(1, "bram", Some("companion"));
    let result = play(json!({
        "id": "after-the-fight", "description": "The bard heals the fighter after the fight.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state}}],
        "participants": [bard, fighter],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5},
                  {"sides": 8, "value": 4}, {"sides": 8, "value": 3}],
        "steps": [{"kind": "gm_turn", "message": "After the fight I tend to Bram.", "replies": [
            wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("bram", [30.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [50.0, 0.0, 0.0], "beast")])]})),
            ends_the_fight(),
            neri_cures("bram", 5),
            {"kind": "narration", "text": "Bram's wound closes."}
        ], "expect": [
            {"subject": "tool_results", "path": [3, "result", "status"], "equals": "action_committed"}
        ]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Neri's Cure Wounds outside a fight, on `target` at `distance` ft.
fn neri_cures(target: &str, distance: i64) -> J {
    tool(
        "cast_spell_outside_combat",
        json!({"spell": "cure_wounds", "caster": "neri", "caster_state": "neri", "target": target,
               "slot_resource": "spell_slot_1", "verbal_component_available": true,
               "somatic_component_available": true, "caster_can_touch_target": true,
               "target_distance": distance}),
    )
}

/// A legal cast that looks wasteful is carried out: the bard's Cure Wounds on the unhurt fighter
/// commits, spends the slot and restores nothing, which the narration says.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_healing_spell_on_an_unhurt_ally_is_cast() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let (fighter, fighter_state) = rift_member(1, "bram", Some("companion"));
    let full = fighter_state["hp"].clone();
    assert_eq!(full, fighter_state["max_hp"]);
    let slots = bard_state["resources"]["spell_slot_1"].as_i64().unwrap();
    let result = play(json!({
        "id": "heal-the-unhurt", "description": "The bard heals the fighter, who is unhurt.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state}}],
        "participants": [bard, fighter],
        "rolls": [{"sides": 8, "value": 4}, {"sides": 8, "value": 3}],
        "steps": [{"kind": "gm_turn", "message": "I cast Cure Wounds on Bram.", "replies": [
            neri_cures("bram", 5),
            {"kind": "narration", "text": "Warmth flows into Bram, who had no wound to close; the spell is spent."}
        ], "expect": [
            {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [ENTITIES, "bram", "hp"], "equals": full},
            {"subject": "state", "path": [ENTITIES, "neri", "resources", "spell_slot_1"], "equals": slots - 1}
        ]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// `witness_state_ids` lists every placed creature, other than the target, that can see the
/// target: here the fighter and the attacking wolf itself. Its one use, Calm Emotions ending when
/// the calm creature witnesses damage to an ally, means "saw the damage happen", which the
/// attacker does.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn witnesses_are_every_other_creature_that_sees_the_target() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let (fighter, fighter_state) = rift_member(1, "bram", Some("companion"));
    let result = play(json!({
        "id": "witnesses", "description": "The fighter and the wolf both see the wolf bite the bard.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state}}],
        "participants": [bard, fighter],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 15},
                  {"sides": 20, "value": 14}, {"sides": 6, "value": 5}],
        "steps": [{"kind": "gm_turn", "message": "I wait for the wolf.", "replies": [
            wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("bram", [0.0, 10.0, 0.0], "humanoid"),
                                             body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
            tool("take_dodge_action", json!({"actor": "neri"})),
            tool("end_combat_turn", json!({})),
            wolf_bites(json!({})),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
            ends_the_fight(),
            {"kind": "narration", "text": "The wolf bites while Bram watches."}
        ], "expect": [
            {"subject": "tool_results", "path": [4, "result", "result", "derived_facts", 4],
             "equals": {"input": "witness_state_ids", "value": ["bram", "wolf-1"], "source": "map"}}
        ]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The bard's dagger attack on the wolf's body `wolf_body`, its distance and sight measured from
/// the map.
fn bard_attacks_wolf_at(id: &str, bard_at: [f64; 3], wolf_body: J, mode: &str, rolls: Vec<J>) -> JsonMap {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut all_rolls = vec![json!({"sides": 20, "value": 15}), json!({"sides": 20, "value": 5})];
    all_rolls.extend(rolls);
    play(json!({
        "id": id, "description": "The bard attacks the wolf with her dagger.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": all_rolls,
        "steps": [{"kind": "gm_turn", "message": "I go for the wolf with my dagger.", "replies": [
            wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", bard_at, "humanoid"), wolf_body])]})),
            tool("resolve_combat_attack", json!({
                "actor": "neri", "target": "wolf-1", "attack_sequence": "primary", "use_graze_on_miss": false,
                "attack_mode": mode, "attack_ability": "dexterity", "mounted": false,
                "circumstantial_modifier": 0, "advantage": false, "disadvantage": false,
                "target_is_charmer": false, "fear_source_in_sight": false})),
            ends_the_fight(),
            {"kind": "narration", "text": "The dagger flashes."}
        ], "expect": [
            {"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [2, "result", "result", "result_card", "summary", 5],
             "equals": {"label": "Attack", "value": if mode == "thrown" { "Thrown" } else { "Melee" }, "emphasis": false}}
        ]}]
    }))
}

/// A diagonal neighbour is within a 5-ft reach on the grid. The weapon attack checks reach
/// with the relation node's distance: 5 ft on the grid, where the straight line (7.07 ft) refused
/// it ("The actual weapon target is beyond range or lacks a clear path on this plane.").
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_dagger_reaches_a_diagonal_neighbour() {
    let result = bard_attacks_wolf_at(
        "dagger-diagonal",
        [0.0, 0.0, 0.0],
        body("wolf-1", [5.0, 5.0, 0.0], "beast"),
        "melee",
        vec![json!({"sides": 20, "value": 15}), json!({"sides": 4, "value": 3})],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A circle footprint's radius bounds its space. The wolf's body is a 5-ft circle (radius
/// 2.5 ft) centred 7.5 ft from the bard, so its space's edge is 5 ft away on the grid and the
/// dagger reaches it. Measured from the circle's centre (10 ft on the grid) it was refused.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_dagger_reaches_the_edge_of_a_circle_footprint() {
    let mut wolf_body = body("wolf-1", [7.5, 0.0, 0.0], "beast");
    wolf_body["footprint"] = json!({"kind": "circle", "radius": 2.5});
    let result = bard_attacks_wolf_at(
        "dagger-circle",
        [0.0, 0.0, 0.0],
        wolf_body,
        "melee",
        vec![json!({"sides": 20, "value": 15}), json!({"sides": 4, "value": 3})],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A throw from 15 ft away needs to read as a throw even with the weapon inferred from the loadout.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_dagger_thrown_from_fifteen_feet_is_named_as_a_throw() {
    let result = bard_attacks_wolf_at(
        "dagger-throw",
        [0.0, 0.0, 0.0],
        body("wolf-1", [15.0, 0.0, 0.0], "beast"),
        "thrown",
        vec![json!({"sides": 20, "value": 17}), json!({"sides": 4, "value": 2})],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A dagger thrown at the wolf 12 squares away diagonally is 60 ft on the
/// grid, exactly its long range (at Disadvantage); the straight line (84.9 ft) refused it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_thrown_dagger_reaches_its_long_range_diagonally() {
    let result = bard_attacks_wolf_at(
        "dagger-long-diagonal",
        [-30.0, -30.0, 0.0],
        body("wolf-1", [30.0, 30.0, 0.0], "beast"),
        "thrown",
        vec![
            json!({"sides": 20, "value": 18}),
            json!({"sides": 20, "value": 17}),
            json!({"sides": 4, "value": 3}),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The bard's dagger attack on the wolf beside her, her saved state changed by `patch`, the
/// attack's arguments by `arguments`.
fn bard_attacks_wolf_with(id: &str, patch: J, arguments: J, rolls: Vec<J>, expect: Vec<J>) -> JsonMap {
    let (bard, mut bard_state) = rift_member(0, "neri", None);
    for (key, value) in patch.as_object().unwrap() {
        bard_state[key] = value.clone();
    }
    let mut attack = json!({
        "actor": "neri", "target": "wolf-1", "attack_sequence": "primary", "use_graze_on_miss": false,
        "attack_mode": "melee", "attack_ability": "dexterity", "circumstantial_modifier": 0,
        "advantage": false, "disadvantage": false, "fear_source_in_sight": false});
    for (key, value) in arguments.as_object().unwrap() {
        attack[key] = value.clone();
    }
    let mut all_rolls = vec![json!({"sides": 20, "value": 15}), json!({"sides": 20, "value": 5})];
    all_rolls.extend(rolls);
    play(json!({
        "id": id, "description": "The bard attacks the wolf with her dagger.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": all_rolls,
        "steps": [{"kind": "gm_turn", "message": "I go for the wolf with my dagger.", "replies": [
            wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
            tool("resolve_combat_attack", attack),
            ends_the_fight(),
            {"kind": "narration", "text": "The dagger flashes."}
        ], "expect": expect}]
    }))
}

/// E3: a Charmed creature's recorded charmer is measured. The bard is Charmed by the wolf
/// (`timed_charm_caster_ids`), the GM does not say so, and the attack is refused as an attack on
/// her charmer.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_recorded_charmer_is_measured() {
    let result = bard_attacks_wolf_with(
        "charmer-recorded",
        json!({"conditions": ["charmed"], "timed_charm_caster_ids": ["wolf-1"]}),
        json!({"mounted": false}),
        vec![],
        vec![
            json!({"subject": "tool_results", "path": [2, "result", "reason"],
                   "equals": "A Charmed creature cannot attack its charmer."}),
            json!({"subject": "tool_results", "path": [2, "result", "derived_facts", 3],
                   "equals": {"input": "target_is_charmer", "value": true, "source": "record"}}),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// E3, no value: the bard is Charmed, but no recorded effect names her charmer, so Sylvia cannot
/// tell whether the wolf is it. The GM's "not her charmer" stands and the attack goes ahead.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_unrecorded_charm_is_left_to_the_gm() {
    let result = bard_attacks_wolf_with(
        "charmer-unrecorded",
        json!({"conditions": ["charmed"]}),
        json!({"target_is_charmer": false, "mounted": false}),
        vec![json!({"sides": 20, "value": 15}), json!({"sides": 4, "value": 3})],
        vec![json!({"subject": "tool_results", "path": [2, "result", "result", "derived_facts"], "equals": [
            json!({"input": "actor_can_see_target", "value": true, "source": "map"}),
            json!({"input": "attack_distance", "value": 5, "source": "map"}),
            json!({"input": "target_can_see_actor", "value": true, "source": "map"}),
            json!({"input": "witness_state_ids", "value": ["neri"], "source": "map"}),
        ]})],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// E3: a summoned steed's rider is recorded as mounted (`otherworldly_steed_mount`), so
/// `mounted` is measured.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_summoned_steeds_rider_is_measured_mounted() {
    let result = bard_attacks_wolf_with(
        "mounted-recorded",
        json!({"otherworldly_steed_mount": "steed-1"}),
        json!({}),
        vec![json!({"sides": 20, "value": 15}), json!({"sides": 4, "value": 3})],
        vec![json!({"subject": "tool_results", "path": [2, "result", "result", "derived_facts", 2],
                    "equals": {"input": "mounted", "value": true, "source": "record"}})],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// E3, no value: riding an ordinary horse is not recorded, so the GM's "mounted" stands and
/// nothing is measured for it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_ordinary_mount_is_left_to_the_gm() {
    let result = bard_attacks_wolf_with(
        "mounted-unrecorded",
        json!({}),
        json!({"mounted": true}),
        vec![json!({"sides": 20, "value": 15}), json!({"sides": 4, "value": 3})],
        vec![json!({"subject": "tool_results", "path": [2, "result", "result", "derived_facts"], "equals": [
            json!({"input": "actor_can_see_target", "value": true, "source": "map"}),
            json!({"input": "attack_distance", "value": 5, "source": "map"}),
            json!({"input": "target_can_see_actor", "value": true, "source": "map"}),
            json!({"input": "target_is_charmer", "value": false, "source": "record"}),
            json!({"input": "witness_state_ids", "value": ["neri"], "source": "map"}),
        ]})],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// E3, nothing said: the bard is no steed's rider and the GM leaves `mounted` out. Nothing is
/// measured for it, and the attack is carried out as not mounted.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_attack_that_says_nothing_of_a_mount_is_carried_out() {
    let result = bard_attacks_wolf_with(
        "mounted-unsaid",
        json!({}),
        json!({}),
        vec![json!({"sides": 20, "value": 15}), json!({"sides": 4, "value": 3})],
        vec![
            json!({"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"}),
            json!({"subject": "tool_results", "path": [2, "result", "result", "derived_facts"], "equals": [
                json!({"input": "actor_can_see_target", "value": true, "source": "map"}),
                json!({"input": "attack_distance", "value": 5, "source": "map"}),
                json!({"input": "target_can_see_actor", "value": true, "source": "map"}),
                json!({"input": "target_is_charmer", "value": false, "source": "record"}),
                json!({"input": "witness_state_ids", "value": ["neri"], "source": "map"}),
            ]}),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The fighter attacks the wolf beside him with a Lance held in one hand (no prepared weapon
/// sets), the attack's arguments extended by `arguments`. A Lance needs two hands unless its
/// wielder is mounted.
fn fighter_lances_wolf(id: &str, arguments: J, rolls: Vec<J>, expect: Vec<J>) -> JsonMap {
    let (fighter, mut fighter_state) = rift_member(1, "bram", None);
    fighter_state["weapon_sets"] = J::Null;
    fighter_state["inventory"].as_array_mut().unwrap().push(json!("lance"));
    fighter_state["inventory_quantities"]["lance"] = json!(1);
    let mut attack = json!({
        "actor": "bram", "target": "wolf-1", "weapon": "lance", "attack_sequence": "primary",
        "use_graze_on_miss": false, "attack_mode": "melee", "attack_ability": "strength",
        "wielding_two_handed": false, "circumstantial_modifier": 0, "advantage": false,
        "disadvantage": false, "fear_source_in_sight": false});
    for (key, value) in arguments.as_object().unwrap() {
        attack[key] = value.clone();
    }
    let mut all_rolls = vec![json!({"sides": 20, "value": 15}), json!({"sides": 20, "value": 5})];
    all_rolls.extend(rolls);
    play(json!({
        "id": id, "description": "The fighter attacks the wolf with a one-handed Lance.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": fighter_state}}],
        "participants": [fighter], "rolls": all_rolls,
        "steps": [{"kind": "gm_turn", "message": "Bram levels his lance at the wolf.", "replies": [
            wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "bram", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("bram", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
            tool("resolve_combat_attack", attack),
            ends_the_fight(),
            {"kind": "narration", "text": "The lance dips."}
        ], "expect": expect}]
    }))
}

/// The GM's `mounted: true` for a horse Sylvia doesn't record is believed: the one-handed Lance
/// attack is carried out as mounted.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_mount_given_from_the_fiction_is_carried_out_as_mounted() {
    let result = fighter_lances_wolf(
        "lance-mounted",
        json!({"mounted": true}),
        vec![json!({"sides": 20, "value": 15}), json!({"sides": 10, "value": 4})],
        vec![
            json!({"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"}),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// With `mounted` left out the fighter is not mounted, so the same one-handed Lance attack is
/// refused for the Lance's own rule, not for the missing input.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_lance_attack_that_says_nothing_of_a_mount_is_not_mounted() {
    let result = fighter_lances_wolf(
        "lance-unsaid",
        json!({}),
        vec![],
        vec![json!({"subject": "tool_results", "path": [2, "result", "reason"],
                    "equals": "A Lance requires two hands while the attacker is not mounted."})],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// E3: a character's Medicine modifier is measured from the saved character, as an ordinary
/// ability check derives it. The cleric (Wisdom 17, proficient in Medicine, level 1: +5) gives the
/// fallen bard first aid outside a fight and the GM does not give the modifier: 5 + 5 stabilizes
/// her.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_characters_medicine_modifier_is_measured_from_the_character() {
    let (bard, mut bard_state) = rift_member(0, "neri", None);
    let (cleric, cleric_state) = rift_member(2, "oren", Some("companion"));
    bard_state["hp"] = json!(0);
    let result = play(json!({
        "id": "medicine-from-character", "description": "The cleric tends the fallen bard.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "oren": cleric_state}}],
        "participants": [bard, cleric], "rolls": [{"sides": 20, "value": 5}, {"sides": 4, "value": 2}],
        "steps": [{"kind": "gm_turn", "message": "Oren kneels beside Neri.", "replies": [
            tool("stabilize_srd_creature", json!({"target": "neri", "actor_state": "oren",
                                                 "advantage": false, "disadvantage": false})),
            {"kind": "narration", "text": "Neri breathes easier."}
        ], "expect": [
            {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [0, "result", "result", "derived_facts"],
             "equals": [{"input": "medicine_modifier", "value": 5, "source": "record"}]},
            {"subject": "state", "path": [ENTITIES, "neri", "stable"], "equals": true}
        ]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// E3, no value: a level 2 bard has Expertise that isn't recorded yet and may include Medicine,
/// so nothing is measured and the GM's +7 stands: 3 + 7 stabilizes the cleric. Measured from her
/// Wisdom (+1) the check would fail.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_medicine_modifier_expertise_could_change_is_left_to_the_gm() {
    let (mut bard, bard_state) = rift_member(0, "neri", None);
    let (cleric, mut cleric_state) = rift_member(2, "oren", Some("companion"));
    bard["data"]["level"] = json!(2);
    bard["data"]["classes"][0]["level"] = json!(2);
    cleric_state["hp"] = json!(0);
    let result = play(json!({
        "id": "medicine-expertise", "description": "The bard tends the fallen cleric.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "oren": cleric_state}}],
        "participants": [bard, cleric], "rolls": [{"sides": 20, "value": 3}, {"sides": 4, "value": 2}],
        "steps": [{"kind": "gm_turn", "message": "Neri kneels beside Oren.", "replies": [
            tool("stabilize_srd_creature", json!({"target": "oren", "actor_state": "neri", "medicine_modifier": 7,
                                                 "advantage": false, "disadvantage": false})),
            {"kind": "narration", "text": "Oren breathes easier."}
        ], "expect": [
            {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [ENTITIES, "oren", "stable"], "equals": true}
        ]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A creature prepared with skill proficiencies but no Proficiency Bonus is refused, and the
/// refusal names the input to give.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_refusal_names_its_field() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut creature = wolf();
    creature["arguments"]["skill_proficiencies"] = json!(["perception", "stealth"]);
    let result = play(json!({
        "id": "creature-refusal-field", "description": "The GM prepares a wolf without its Proficiency Bonus.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": [],
        "steps": [{"kind": "gm_turn", "message": "A wolf pads out of the trees.", "replies": [
            creature,
            {"kind": "narration", "text": "The wolf watches."}
        ], "expect": [
            {"subject": "tool_results", "path": [0, "result", "reason"],
             "equals": "Explicit NPC proficiency facts require the source's actual Proficiency Bonus. Check input 'proficiency_bonus'."},
            {"subject": "tool_results", "path": [0, "result", "validation", "field_paths"],
             "equals": ["proficiency_bonus"]}
        ]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// E3: a prepared creature's recorded Medicine modifier is measured. The wolf, prepared with
/// Medicine +3, gives the bard first aid at 0 Hit Points and the GM does not give the modifier:
/// 12 + 3 stabilizes her.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_recorded_medicine_modifier_is_measured() {
    let (bard, mut bard_state) = rift_member(0, "neri", None);
    bard_state["hp"] = json!(0);
    let mut medic = wolf();
    medic["arguments"]["skill_checks"] = json!([{"skill": "medicine", "modifier": 3}]);
    let result = play(json!({
        "id": "medicine-recorded", "description": "The wolf tends the fallen bard.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": [{"sides": 20, "value": 12}, {"sides": 4, "value": 2}],
        "steps": [{"kind": "gm_turn", "message": "The wolf noses at Neri.", "replies": [
            medic,
            tool("stabilize_srd_creature", json!({"target": "neri", "actor_state": "wolf-1",
                                                "advantage": false, "disadvantage": false})),
            {"kind": "narration", "text": "Neri breathes easier."}
        ], "expect": [
            {"subject": "tool_results", "path": [1, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [1, "result", "result", "derived_facts"],
             "equals": [{"input": "medicine_modifier", "value": 3, "source": "record"}]}
        ]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Combat map attack sends no distance or sight; the map measures them. On her turn the
/// player bard picks Melee (Dex) on the wolf beside her. The panel action's preview, which checks
/// its inputs and the player's checks as execution does, is offered: the measured facts fill the
/// inputs the panel leaves out. Without them it was refused for the missing `attack_distance`.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_combat_map_attack_uses_the_measured_distance_and_sight() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let result = play(json!({
        "id": "map-attack-measured", "description": "The player attacks from the Combat map.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
        "steps": [
            {"kind": "gm_turn", "message": "I keep my guard up against the wolf.", "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
                tool("take_dodge_action", json!({"actor": "neri"})),
                tool("end_combat_turn", json!({})),
                tool("end_combat_turn", json!({})),
                {"kind": "narration", "text": "The wolf circles, wary. Your move, Neri."}
            ], "expect": []},
            {"kind": "player_action",
             "source": melee_attack_control(),
             "selection": {"map_revision": 1, "actor": "neri", "target": "wolf-1"},
             "preview_only": true,
             "expect": [
                 {"subject": "receipt", "path": ["label"], "equals": "Melee (Dex)"},
                 {"subject": "receipt", "path": ["confirmation_required"], "equals": true},
                 {"subject": "receipt", "path": ["map_preview", "ray", "destination"], "equals": [5.0, 0.0, 0.0]}
             ]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Font of Inspiration. A level 5 bard regains her Bardic Inspiration on a Short Rest; the
/// rest reads her level from her classes, since no saved character has `bard_level`. Also:
/// preparing the wolf and starting the rest are activity, not Story cards; Time Passed shows a
/// duration; and the finished rest says what kind it was and leaves out its zero counts.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_level_five_bard_regains_bardic_inspiration_on_a_short_rest() {
    let (mut bard, mut bard_state) = rift_member(0, "neri", None);
    bard["data"]["level"] = json!(5);
    bard["data"]["classes"] = json!([{"id": "bard", "level": 5}]);
    bard_state["resources"]["bardic_inspiration"] = json!(0);
    let result = play(json!({
        "id": "font-of-inspiration", "description": "The bard takes a Short Rest.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": [],
        "steps": [{"kind": "gm_turn", "message": "I rest for an hour.", "replies": [
            wolf(),
            tool("begin_srd_rest", json!({"target_state": "neri", "kind": "short", "activity": "light"})),
            tool("advance_srd_lasting_time", json!({"elapsed_rounds": 600})),
            tool("complete_srd_rest", json!({"target_state": "neri", "target_character": "neri"})),
            {"kind": "narration", "text": "Neri rests and her songs return."}
        ], "expect": [
            {"subject": "tool_results", "path": [0, "result", "result", "activity_label"], "equals": "Prepare creatures"},
            {"subject": "tool_results", "path": [1, "result", "result", "activity_label"], "equals": "Start rest"},
            {"subject": "tool_results", "path": [2, "result", "result", "result_card", "summary"], "equals": [
                {"label": "Duration", "value": "1 h", "emphasis": false}]},
            {"subject": "tool_results", "path": [3, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [3, "result", "result", "result_card", "summary"], "equals": [
                {"label": "Creature", "value": "Neri Vale", "emphasis": false},
                {"label": "Rest", "value": "Short rest", "emphasis": false}]},
            {"subject": "state", "path": [ENTITIES, "neri", "resources", "bardic_inspiration"], "equals": 3}
        ]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A level 2 starter of `kind` with `resource` at `left` of `maximum`.
fn level_two_with(kind: &str, id: &str, resource: &str, left: i64, maximum: i64) -> (J, J) {
    let (mut character, mut state) = starter(kind, id);
    character["data"]["level"] = json!(2);
    character["data"]["classes"] = json!([{"id": kind, "level": 2}]);
    state["resources"][resource] = json!(left);
    state["resource_maxima"][resource] = json!(maximum);
    (character, state)
}

fn spend(target: &str, resource: &str, amount: i64) -> J {
    tool("spend_srd_resource", json!({"target": target, "resource": resource, "amount": amount}))
}

fn rest(target: &str, kind: &str) -> Vec<J> {
    let (activity, rounds) = if kind == "long" { ("sleep", 4800) } else { ("light", 600) };
    vec![
        tool("begin_srd_rest", json!({"target_state": target, "kind": kind, "activity": activity})),
        tool("advance_srd_lasting_time", json!({"elapsed_rounds": rounds})),
        tool("complete_srd_rest", json!({"target_state": target, "target_character": target})),
    ]
}

/// Wild Shape. A level 2 druid spends both uses; a Short Rest brings back one, and the rest card
/// names it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_druid_spends_wild_shape_and_a_short_rest_returns_one_use() {
    let (druid, state) = level_two_with("druid", "sela", "wild_shape", 2, 2);
    let mut resting = rest("sela", "short");
    resting.push(json!({"kind": "narration", "text": "Sela catches her breath."}));
    let result = play(json!({
        "id": "wild-shape-uses", "description": "The druid spends Wild Shape, then takes a Short Rest.",
        "covers": [], "initial_state": [{"key": "entities", "value": {"sela": state}}],
        "participants": [druid], "rolls": [],
        "steps": [
            {"kind": "gm_turn", "message": "I take the shape of a beast, twice today.", "replies": [
                spend("sela", "wild_shape", 1),
                spend("sela", "wild_shape", 1),
                {"kind": "narration", "text": "Sela's shape shifts and settles."}
            ], "expect": [
                committed(1),
                {"subject": "tool_results", "path": [0, "result", "result", "result_card", "summary"], "equals": [
                    {"label": "Actor", "value": "Sela Moss", "emphasis": false},
                    {"label": "Resource", "value": "Wild Shape", "emphasis": false},
                    {"label": "Spent", "value": 1, "emphasis": false},
                    {"label": "Remaining", "value": 1, "emphasis": false},
                    {"label": "Effect", "value": "Resource balance updated", "emphasis": false}]},
                {"subject": "state", "path": [ENTITIES, "sela", "resources", "wild_shape"], "equals": 0}
            ]},
            {"kind": "gm_turn", "message": "I rest for an hour.", "replies": resting, "expect": [
                committed(2),
                {"subject": "tool_results", "path": [2, "result", "result", "result_card", "details"], "equals": [
                    {"label": "Wild Shape", "value": 1, "emphasis": false}]},
                {"subject": "state", "path": [ENTITIES, "sela", "resources", "wild_shape"], "equals": 1}
            ]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Font of Magic. A level 2 sorcerer spends both Sorcery Points; a Short Rest brings none back and
/// a Long Rest brings both, named on the rest card.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn sorcery_points_are_spent_and_come_back_on_a_long_rest() {
    let (sorcerer, state) = level_two_with("sorcerer", "luma", "sorcery_point", 2, 2);
    let mut short = rest("luma", "short");
    short.push(json!({"kind": "narration", "text": "Luma rests for an hour."}));
    let mut long = rest("luma", "long");
    long.push(json!({"kind": "narration", "text": "Luma wakes rested."}));
    let result = play(json!({
        "id": "sorcery-points", "description": "The sorcerer spends Sorcery Points, then rests.",
        "covers": [], "initial_state": [{"key": "entities", "value": {"luma": state}}],
        "participants": [sorcerer], "rolls": [],
        "steps": [
            {"kind": "gm_turn", "message": "I pour two Sorcery Points into the spell.", "replies": [
                spend("luma", "sorcery_point", 2),
                {"kind": "narration", "text": "The magic surges."}
            ], "expect": [
                committed(0),
                {"subject": "tool_results", "path": [0, "result", "result", "result_card", "summary", 1], "equals":
                    {"label": "Resource", "value": "Sorcery Point", "emphasis": false}},
                {"subject": "state", "path": [ENTITIES, "luma", "resources", "sorcery_point"], "equals": 0}
            ]},
            {"kind": "gm_turn", "message": "I rest for an hour.", "replies": short, "expect": [
                committed(2),
                {"subject": "tool_results", "path": [2, "result", "result", "result_card", "details"], "equals": []},
                {"subject": "state", "path": [ENTITIES, "luma", "resources", "sorcery_point"], "equals": 0}
            ]},
            {"kind": "gm_turn", "message": "I sleep through the night.", "replies": long, "expect": [
                committed(2),
                {"subject": "tool_results", "path": [2, "result", "result", "result_card", "details"], "equals": [
                    {"label": "Sorcery Points", "value": 2, "emphasis": false}]},
                {"subject": "state", "path": [ENTITIES, "luma", "resources", "sorcery_point"], "equals": 2}
            ]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Jack of All Trades. A level 2 bard untrained in Arcana adds half their Proficiency Bonus (+1),
/// and the card says why; a trained skill adds the full bonus, and a check with no skill adds none.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_level_two_bard_adds_half_proficiency_to_an_untrained_skill() {
    let (mut bard, state) = starter("bard", "neri");
    bard["data"]["level"] = json!(2);
    bard["data"]["classes"] = json!([{"id": "bard", "level": 2}]);
    let check = |ability: &str, skill: Option<&str>| {
        let mut arguments = json!({"actor": "neri", "actor_state": "neri", "ability": ability,
                                   "target_number": 10, "circumstantial_modifier": 0,
                                   "advantage": false, "disadvantage": false});
        match skill {
            Some(skill) => {
                arguments["kind"] = json!("ability_check");
                arguments["skill"] = json!(skill);
                tool("d20_test", arguments)
            }
            None => tool("ability_check", arguments),
        }
    };
    let result = play(json!({
        "id": "jack-of-all-trades", "description": "A level 2 bard makes checks with and without training.",
        "covers": [], "initial_state": [{"key": "entities", "value": {"neri": state}}],
        "participants": [bard], "rolls": [d20(10), d20(10), d20(10)],
        "steps": [
            step("I try to recall the lore of the old runes.", vec![check("intelligence", Some("arcana"))], json!([
                committed(0),
                {"subject": "tool_results", "path": [0, "result", "result", "result_card", "details"], "equals": [
                    {"label": "D20 results", "value": [10], "emphasis": false},
                    {"label": "Proficiency modifier", "value": 1, "emphasis": false},
                    {"label": "Proficiency from", "value": "Jack of All Trades (half)", "emphasis": false}]}
            ])),
            step("I talk the guard round.", vec![check("charisma", Some("persuasion"))], json!([
                committed(0),
                {"subject": "tool_results", "path": [0, "result", "result", "result_card", "details"], "equals": [
                    {"label": "D20 results", "value": [10], "emphasis": false},
                    {"label": "Ability modifier", "value": 3, "emphasis": false},
                    {"label": "Proficiency modifier", "value": 2, "emphasis": false}]}
            ])),
            step("I push the cart.", vec![check("strength", None)], json!([
                committed(0),
                {"subject": "tool_results", "path": [0, "result", "result", "result_card", "details"], "equals": [
                    {"label": "D20 results", "value": [10], "emphasis": false},
                    {"label": "Ability modifier", "value": -1, "emphasis": false}]}
            ]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A skill check `skill` (`ability`) by `actor`, DC 10.
fn skill_check(actor: &str, ability: &str, skill: &str) -> J {
    tool(
        "d20_test",
        json!({"actor": actor, "actor_state": actor, "kind": "ability_check", "ability": ability,
                            "skill": skill, "target_number": 10, "circumstantial_modifier": 0,
                            "advantage": false, "disadvantage": false}),
    )
}

fn record_expertise(character: &str, skills: J) -> J {
    tool(
        "record_srd_expertise",
        json!({"character": character, "character_state": character, "skills": skills}),
    )
}

/// Expertise from creation. A rogue created with Expertise in Stealth and Perception, as the
/// Builder writes it into the character's starting state, adds double their Proficiency Bonus (+4)
/// to their first Stealth check and the card says why, with nothing recorded first; recording it
/// again is refused.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_rogue_created_with_expertise_has_it_from_the_start() {
    let (rogue, state) = starter_with("rogue", "pip", |_, state| {
        state.insert("expertise_skills".into(), json!(["stealth", "perception"]));
    });
    let result = play(json!({
        "id": "rogue-starts-with-expertise", "description": "A rogue created with Expertise doubles Stealth from the start.",
        "covers": [], "initial_state": [{"key": "entities", "value": {"pip": state}}],
        "participants": [rogue], "rolls": [d20(10)],
        "steps": [
            step("I slip past the guard.", vec![skill_check("pip", "dexterity", "stealth")], json!([
                committed(0),
                {"subject": "state", "path": [ENTITIES, "pip", "expertise_skills"], "equals": ["stealth", "perception"]},
                {"subject": "tool_results", "path": [0, "result", "result", "result_card", "details"], "equals": [
                    {"label": "D20 results", "value": [10], "emphasis": false},
                    {"label": "Ability modifier", "value": 3, "emphasis": false},
                    {"label": "Proficiency modifier", "value": 4, "emphasis": false},
                    {"label": "Proficiency from", "value": "Expertise (double)", "emphasis": false}]}
            ])),
            step("(OOC: Pip's Expertise is Stealth and Perception.)", vec![
                record_expertise("pip", json!(["stealth", "perception"]))
            ], json!([
                {"subject": "tool_results", "path": [0, "result", "reason"], "equals":
                 "This character's Expertise is already recorded. A level-up adds the Expertise it grants."}
            ]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Expertise recorded later. A rogue saved without their Expertise, as characters were before it
/// was recorded at creation, has their two Expertise skills recorded once; their Stealth check then
/// adds double their Proficiency Bonus (+4), and the card says why. A wrong count and a second
/// recording are refused, each naming what to do.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_rogue_with_recorded_expertise_doubles_their_stealth() {
    let (rogue, state) = starter_with("rogue", "pip", |_, state| {
        state.remove("expertise_skills");
    });
    let result = play(json!({
        "id": "rogue-expertise", "description": "The starter rogue's Expertise is recorded and doubles Stealth.",
        "covers": [], "initial_state": [{"key": "entities", "value": {"pip": state}}],
        "participants": [rogue], "rolls": [d20(10)],
        "steps": [
            step("(OOC: Pip's Expertise is Stealth and Perception.)", vec![
                record_expertise("pip", json!(["stealth"])),
                record_expertise("pip", json!(["stealth", "perception"])),
            ], json!([
                {"subject": "tool_results", "path": [0, "result", "reason"], "equals":
                 "This character's class levels grant Expertise in 2 skills. Give exactly that many, chosen from: \
                  Sleight of Hand, Stealth, Acrobatics, Investigation, Perception, Persuasion, History, Insight, \
                  Survival, Deception."},
                committed(1),
                card_summary(1, json!([
                    {"label": "Character", "value": "Pip Venn", "emphasis": false},
                    {"label": "Expertise", "value": "Stealth, Perception", "emphasis": false}])),
                {"subject": "state", "path": [ENTITIES, "pip", "expertise_skills"], "equals": ["stealth", "perception"]}
            ])),
            step("I slip past the guard.", vec![skill_check("pip", "dexterity", "stealth")], json!([
                committed(0),
                {"subject": "tool_results", "path": [0, "result", "result", "result_card", "details"], "equals": [
                    {"label": "D20 results", "value": [10], "emphasis": false},
                    {"label": "Ability modifier", "value": 3, "emphasis": false},
                    {"label": "Proficiency modifier", "value": 4, "emphasis": false},
                    {"label": "Proficiency from", "value": "Expertise (double)", "emphasis": false}]}
            ])),
            step("(OOC: Make it Stealth and Acrobatics instead.)", vec![
                record_expertise("pip", json!(["stealth", "acrobatics"]))
            ], json!([
                {"subject": "tool_results", "path": [0, "result", "reason"], "equals":
                 "This character's Expertise is already recorded. A level-up adds the Expertise it grants."},
                {"subject": "state", "path": [ENTITIES, "pip", "expertise_skills"], "equals": ["stealth", "perception"]}
            ]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A level 2 bard from a 0.4.1 campaign, levelled before Sylvia recorded Expertise: after the rules
/// update the GM records their Expertise once, and their Persuasion check doubles its bonus.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_041_bard_gets_their_expertise_recorded_after_the_update() {
    let (mut bard, bard_state) = rift_member(0, "neri", None);
    bard["data"]["level"] = json!(2);
    bard["data"]["classes"] = json!([{"id": "bard", "level": 2}]);
    let result = play_from_041(json!({
        "id": "expertise-041", "description": "A 0.4.1 level 2 bard has their Expertise recorded.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}},
                          {"key": "state", "value": rift_041_state()}],
        "participants": [bard], "rolls": [d20(10)],
        "steps": [
            {"kind": "rules_update", "expect": [
                {"subject": "receipt", "path": ["preview", "conflicts"], "equals": []},
                {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
                {"subject": "receipt", "path": ["state_kept"], "equals": true}]},
            {"kind": "resume", "expect": []},
            step("(OOC: Neri's Expertise is Performance and Persuasion.)", vec![
                record_expertise("neri", json!(["performance", "persuasion"]))
            ], json!([
                committed(0),
                {"subject": "state", "path": [ENTITIES, "neri", "expertise_skills"], "equals": ["performance", "persuasion"]}
            ])),
            step("I talk the guard round.", vec![skill_check("neri", "charisma", "persuasion")], json!([
                committed(0),
                {"subject": "tool_results", "path": [0, "result", "result", "result_card", "details"], "equals": [
                    {"label": "D20 results", "value": [10], "emphasis": false},
                    {"label": "Ability modifier", "value": 3, "emphasis": false},
                    {"label": "Proficiency modifier", "value": 4, "emphasis": false},
                    {"label": "Proficiency from", "value": "Expertise (double)", "emphasis": false}]}
            ]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Sleeping at the inn must not make the bard collapse on a later turn at full HP.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_completed_long_rest_does_not_knock_out_the_bard_at_turn_end() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut rolls = vec![json!({"sides": 20, "value": 15}), json!({"sides": 20, "value": 5})];
    rolls.extend(failed_save([2, 3, 4]));
    let [cast, complete] = <[J; 2]>::try_from(whispers_cast()).unwrap();
    let result = play(json!({
        "id": "rest-before-combat", "description": "Sleep, wake, cast Dissonant Whispers and end the turn.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": rolls,
        "steps": [
            {"kind": "gm_turn", "message": "I sleep at the inn.", "replies": [
                tool("begin_srd_rest", json!({"target_state": "neri", "kind": "long", "activity": "sleep"})),
                tool("advance_srd_lasting_time", json!({"elapsed_rounds": 4800})),
                tool("complete_srd_rest", json!({"target_state": "neri", "target_character": "neri"})),
                {"kind": "narration", "text": "Neri wakes at the inn."}
            ], "expect": [
                {"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"},
                {"subject": "state", "path": [ENTITIES, "neri", "conditions"], "equals": []}
            ]},
            {"kind": "gm_turn", "message": "I drive the wolf away with Dissonant Whispers.", "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [10.0, 0.0, 0.0], "beast")])]})),
                cast, complete,
                retreat("begin_srd_reaction_retreat"),
                wolf_moves_to(50.0),
                retreat("finish_srd_reaction_retreat"),
                tool("end_combat_turn", json!({})),
                ends_the_fight(),
                {"kind": "narration", "text": "The wolf retreats."}
            ], "expect": [
                {"subject": "tool_results", "path": [7, "result", "status"], "equals": "action_committed"},
                {"subject": "state", "path": [ENTITIES, "neri", "conditions"], "equals": []},
                {"subject": "state", "path": [ENTITIES, "neri", "timed_condition_unowned_unconscious"], "equals": false}
            ]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The player queues a Combat map attack that sends no distance or sight,
/// and runs the queue. Composing it doesn't check required inputs (it binds the step without
/// simulating it) and its warning check sees the measured facts; the step's run measures them as a
/// direct panel action does, previews, confirms and commits. Before, the run's preview and
/// execution bound different parameters ("Preview and confirm the current action first").
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_queued_combat_map_attack_measures_when_it_runs() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let result = play(json!({
        "id": "map-attack-queued", "description": "The player queues a Combat map attack.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 15},
                  {"sides": 4, "value": 3}],
        "steps": [
            {"kind": "gm_turn", "message": "I keep my guard up against the wolf.", "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
                tool("take_dodge_action", json!({"actor": "neri"})),
                tool("end_combat_turn", json!({})),
                tool("end_combat_turn", json!({})),
                {"kind": "narration", "text": "The wolf circles, wary. Your move, Neri."}
            ], "expect": []},
            {"kind": "action_sequence",
             "steps": [{"step_id": "attack",
                        "source": melee_attack_control(),
                        "selection": {"map_revision": 1, "actor": "neri", "target": "wolf-1"}}],
             "expect": [
                 {"subject": "receipt", "path": ["status"], "equals": "completed"},
                 {"subject": "receipt", "path": ["steps", 0, "status"], "equals": "committed"},
                 {"subject": "receipt", "path": ["steps", 0, "warning"], "equals": null},
                 {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 6}
             ]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Confirmed directly: the player presses Combat map Melee (Dex) on the wolf beside her and
/// confirms it. The panel sends no distance or sight; the map measures them, and the preview and
/// the confirmed execution bind the same selection, so the attack commits. Before, the
/// confirmation never matched ("Preview and confirm the current action first").
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_confirmed_combat_map_attack_commits() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let result = play(json!({
        "id": "map-attack-confirmed", "description": "The player confirms a Combat map attack.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 15},
                  {"sides": 4, "value": 3}],
        "steps": [
            {"kind": "gm_turn", "message": "I keep my guard up against the wolf.", "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
                tool("take_dodge_action", json!({"actor": "neri"})),
                tool("end_combat_turn", json!({})),
                tool("end_combat_turn", json!({})),
                {"kind": "narration", "text": "The wolf circles, wary. Your move, Neri."}
            ], "expect": []},
            {"kind": "player_action",
             "source": melee_attack_control(),
             "selection": {"map_revision": 1, "actor": "neri", "target": "wolf-1"},
             "confirm": true,
             "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"},
                        {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 6}]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The Combat map's Melee (Dex) attack, as the page names a control it sends.
fn melee_attack_control() -> J {
    json!({"kind": "panel", "surface_id": "srd-coordinate-map", "action_id": "attack-melee-dexterity"})
}

/// The player bard's fight with a wolf beside her, then `after` (the GM's further calls), then
/// the player's queued Combat map Melee (Dex) attacks on the wolf with `expect` on the queue.
fn queued_attacks_after(id: &str, after: Vec<J>, attacks: usize, rolls: Vec<J>, expect: J) -> JsonMap {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut replies = vec![
        wolf(),
        tool(
            "start_combat_encounter_entities",
            json!({
            "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [5.0, 0.0, 0.0], "beast")])]}),
        ),
    ];
    replies.extend(after);
    replies.push(json!({"kind": "narration", "text": "The wolf circles, wary."}));
    let steps: Vec<J> = (0..attacks)
        .map(|index| {
            json!({"step_id": format!("attack-{index}"),
                            "source": melee_attack_control(),
                            "selection": {"map_revision": 1, "actor": "neri", "target": "wolf-1"}})
        })
        .collect();
    let mut all_rolls = vec![json!({"sides": 20, "value": 15}), json!({"sides": 20, "value": 5})];
    all_rolls.extend(rolls);
    play(json!({
        "id": id, "description": "The player queues an attack the rules refuse.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": all_rolls,
        "steps": [
            {"kind": "gm_turn", "message": "I keep my guard up against the wolf.", "replies": replies,
             "expect": []},
            {"kind": "action_sequence", "steps": steps, "expect": expect}
        ]
    }))
}

/// A queued attack after the turn's Action is spent is refused naming what is missing, never a
/// generic "unavailable".
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_second_attack_names_the_spent_action() {
    let result = queued_attacks_after(
        "refused-action-spent",
        vec![
            tool("take_dodge_action", json!({"actor": "neri"})),
            tool("end_combat_turn", json!({})),
            tool("end_combat_turn", json!({})),
        ],
        2,
        vec![json!({"sides": 20, "value": 15}), json!({"sides": 4, "value": 3})],
        json!([
            {"subject": "receipt", "path": ["steps", 0, "status"], "equals": "committed"},
            {"subject": "receipt", "path": ["steps", 1, "error"], "equals": "No Attack left"}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

// Rows that may not be there: rules that read a saved table by a name the table may not have yet
// (the second creature at a guardian, a rider with no recorded attitude, a resource nobody has),
// and a list that names one creature several times.

/// `members` of the party on a mapped field with the wolf at `wolf_at`, each side in its own light: the
/// fight starts, then the GM's `calls`, in one turn.
fn field_turn(
    id: &str,
    members: Vec<(J, J)>,
    extra: Vec<J>,
    (wolf_at, party_light, wolf_light): ([f64; 3], &str, &str),
    calls: Vec<J>,
    rolls: Vec<J>,
    expect: J,
) -> JsonMap {
    let names: Vec<String> =
        members.iter().map(|(hero, _)| hero["id"].as_str().unwrap().to_owned()).collect();
    let mut bodies: Vec<J> = names
        .iter()
        .enumerate()
        .map(|(at, name)| body(name, [0.0, 5.0 * at as f64, 0.0], "humanoid"))
        .collect();
    let mut wolf_body = body("wolf-1", wolf_at, "beast");
    wolf_body["metadata"]["enemy_of"] = json!(names);
    wolf_body["metadata"]["lighting"] = json!(wolf_light);
    for hero in &mut bodies {
        hero["metadata"]["lighting"] = json!(party_light);
    }
    bodies.push(wolf_body);
    let mut combatants = names.clone();
    combatants.push("wolf-1".into());
    let mut replies = vec![wolf()];
    for more in &extra {
        let name = more["arguments"]["creature_id"].as_str().unwrap();
        let mut second = body(name, [wolf_at[0], wolf_at[1] + 10.0, 0.0], "beast");
        second["metadata"]["enemy_of"] = json!(names);
        bodies.push(second);
        combatants.push(name.into());
        replies.push(more.clone());
    }
    replies.push(tool(
        "start_group_combat_encounter",
        json!({"combatants": combatants, "combat_scenes": [field(bodies)]}),
    ));
    replies.extend(calls);
    replies.push(ends_the_fight());
    replies.push(json!({"kind": "narration", "text": "So it goes."}));
    let states: serde_json::Map<String, J> = members
        .iter()
        .map(|(hero, state)| (hero["id"].as_str().unwrap().to_owned(), state.clone()))
        .collect();
    play(json!({
        "id": id, "description": "A rule reads a row that may not be there.", "covers": [],
        "initial_state": [{"key": "entities", "value": states}],
        "participants": members.into_iter().map(|(hero, _)| hero).collect::<Vec<J>>(),
        "rolls": rolls,
        "steps": [{"kind": "gm_turn", "message": "We hold our ground.", "replies": replies, "expect": expect}]
    }))
}

/// A companion of the Rift Awakening party at `level` in one class, with `spells` prepared and two
/// slots of each level in `slots`.
fn caster(
    index: usize,
    id: &str,
    class: &str,
    ability: &str,
    level: i64,
    spells: &[&str],
    slots: &[i64],
) -> (J, J) {
    let (mut hero, mut state) = rift_member(index, id, Some("companion"));
    hero["data"]["level"] = json!(level);
    hero["data"]["classes"] = json!([{"id": class, "level": level}]);
    hero["data"]["spellcasting_grants"] = json!([{"source": class, "ability": ability, "spells": spells}]);
    if class == "paladin" {
        hero["data"]["fighting_styles"] = json!([{"source": "paladin", "style": "defense"}]);
    }
    if class == "sorcerer" {
        // Nobody casts in armor they aren't trained for.
        state["worn_armor"] = J::Null;
    }
    state["prepared_spells"] = json!(spells);
    state["resources"] = json!({"hit_die": level});
    for slot in slots {
        state["resources"][format!("spell_slot_{slot}")] = json!(2);
    }
    (hero, state)
}

fn said(result: &JsonMap) -> String {
    serde_json::to_string_pretty(result).unwrap()
}

/// Guardian of Faith strikes every enemy that comes within 10 feet, not only the first. The second
/// wolf's move was refused with the guardian's own record named.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_guardian_strikes_the_second_creature_too() {
    let mut second = wolf();
    second["arguments"]["creature_id"] = json!("wolf-2");
    let step_in = |who: &str, y: f64| {
        tool("move_srd_scene_creature", json!({"actor_state": who, "destination": [25.0, y, 0.0]}))
    };
    let result = field_turn(
        "guardian-strikes-the-second",
        vec![caster(2, "oren", "cleric", "wisdom", 7, &["guardian_of_faith"], &[4])],
        vec![second],
        ([40.0, 0.0, 0.0], "bright", "bright"),
        vec![
            tool(
                "begin_srd_spell_action",
                json!({"spell": "guardian_of_faith", "caster": "oren", "caster_state": "oren",
                       "slot_resource": "spell_slot_4", "verbal_component_available": true,
                       "somatic_component_available": true,
                       "spell_arguments": {"created_actor_position": [20, 0, 0], "created_actor_height": 10,
                                           "force_id": "guardian-1"}}),
            ),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
            tool("end_combat_turn", json!({})),
            step_in("wolf-1", 0.0),
            tool("end_combat_turn", json!({})),
            step_in("wolf-2", 10.0),
            tool("end_combat_turn", json!({})),
        ],
        [18, 12, 5, 18, 18].iter().map(|value| json!({"sides": 20, "value": value})).collect(),
        json!([{"subject": "receipt", "path": ["status"], "equals": "committed"},
               {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 1},
               {"subject": "state", "path": [ENTITIES, "wolf-2", "hp"], "equals": 1}]),
    );
    assert!(passed(&result), "{}", said(&result));
}

/// Every beam of `spell` goes at one wolf, `place` as [`field_turn`] takes it. Each rolls two d20s and keeps
/// the higher with `advantage`, the lower without: two hit for 4 each, and a third ray misses. The rules
/// measure each creature once; the cast was refused because the wolf was listed once for each beam.
fn beams_at_one_wolf(id: &str, spell: &str, place: ([f64; 3], &str, &str), advantage: bool) {
    // A ray that hits waits for its Reaction window, so each hit takes one more completion.
    let (class, slot, beams, completions, damage) = match spell {
        "eldritch_blast" => ("warlock", "cantrip", 2, 1, rolled(10, &[4])),
        _ => ("sorcerer", "spell_slot_2", 3, 3, rolled(6, &[2, 2])),
    };
    let mut rolls = rolled(20, &[18, 12, 5]);
    for beam in 0..beams {
        if beam < 2 {
            rolls.extend([rolled(20, if advantage { &[2, 14] } else { &[12, 14] }), damage.clone()].concat());
        } else {
            rolls.extend(rolled(20, if advantage { &[3, 2] } else { &[14, 2] }));
        }
    }
    let result = field_turn(
        &format!("{spell}-{id}"),
        vec![
            caster(0, "neri", class, "charisma", 5, &[spell], &[2]),
            rift_member(2, "oren", Some("companion")),
        ],
        vec![],
        place,
        [
            vec![tool(
                "begin_srd_spell_action",
                json!({"spell": spell, "caster": "neri", "caster_state": "neri",
                       "slot_resource": slot, "attack_targets": vec!["wolf-1"; beams],
                       "verbal_component_available": true, "somatic_component_available": true}),
            )],
            vec![tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})); completions],
        ]
        .concat(),
        rolls,
        json!([{"subject": "receipt", "path": ["status"], "equals": "committed"},
               {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 3}]),
    );
    assert!(passed(&result), "{}", said(&result));
}

/// Being beside the wolf gives every beam Disadvantage.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn every_beam_can_go_at_one_adjacent_enemy() {
    for spell in ["eldritch_blast", "scorching_ray"] {
        beams_at_one_wolf("beside-the-wolf", spell, ([5.0, 0.0, 0.0], "bright", "bright"), false);
    }
}

/// Neri can't see the wolf 30 feet off in the dark: Disadvantage. From the dark herself, unseen by a wolf
/// in the light, she has Advantage.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn every_beam_can_go_at_one_enemy_in_the_dark() {
    for spell in ["eldritch_blast", "scorching_ray"] {
        beams_at_one_wolf("wolf-in-the-dark", spell, ([30.0, 0.0, 0.0], "bright", "darkness"), false);
        beams_at_one_wolf("neri-in-the-dark", spell, ([30.0, 0.0, 0.0], "darkness", "bright"), true);
    }
}

/// Sunburst where nobody stands is still cast: its light is a reason of its own. The cast failed,
/// because the rule asked for the last creature's save.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_sunburst_may_catch_nobody() {
    NeriCast::new("sunburst", "cast-point", "spell_slot_8", json!({"aim_point":[55,55,0]}))
        .wolf_at(-30.0)
        .dice(rolled(6, &[3; 12]))
        .passes("map-cast-sunburst-nobody", json!([wolf_hp_is(11)]));
}

/// A spell cast on yourself needs nobody named, from its card or from the Game Master. Each of
/// these was refused for want of a target, or for not being cast on the caster.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_spell_cast_on_yourself_needs_nobody_named() {
    let holds =
        |field: &str, value: &str| json!({"subject":"state","path":[ENTITIES,"neri",field],"equals":value});
    NeriCast::new("blur", "cast-self", "spell_slot_2", json!({}))
        .passes("self-blur-card", json!([holds("concentration_spell_id", "blur")]));
    for (spell, slot, rounds, choices) in [
        ("blur", "spell_slot_2", 0, json!({})),
        (
            "shillelagh",
            "cantrip",
            0,
            json!({"actor_spell_weapon": "quarterstaff", "actor_spell_weapon_hand": "main"}),
        ),
        ("fire_shield", "spell_slot_4", 0, json!({"actor_spell_choice": "warm"})),
        ("commune", "spell_slot_5", 10, json!({})),
        ("contact_other_plane", "spell_slot_5", 10, json!({"divination_contact_target": "other_entity"})),
    ] {
        let cast = NeriCast::new(spell, "cast-self", slot, json!({}));
        let (neri, state) =
            if spell == "shillelagh" { cast.edit(holds_a_quarterstaff) } else { cast }.caster(None);
        let spoken = json!({"verbal_component_available": true, "somatic_component_available": true,
                            "material_component_available": true});
        let with = |more: &[&J]| {
            let mut inputs = spoken.clone();
            for more in more {
                inputs.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            }
            inputs
        };
        let named = json!({"spell": spell, "caster": "neri", "caster_state": "neri", "slot_resource": slot});
        let mut replies = vec![];
        if rounds > 0 {
            replies.push(tool("begin_srd_spell_cast", with(&[&named, &choices])));
            let on = json!({"caster_state": "neri", "elapsed_rounds": rounds, "uninterrupted": true});
            replies.push(tool("continue_srd_spell_cast", with(&[&on])));
        }
        replies.push(tool("cast_spell_outside_combat", with(&[&named, &choices])));
        let last = replies.len();
        replies.push(json!({"kind": "narration", "text": "It is done."}));
        let result = play(json!({
            "id": format!("self-{spell}"), "description": "The bard casts a spell on herself.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": state}}],
            "participants": [neri], "rolls": rolled(20, if spell == "contact_other_plane" { &[20] } else { &[] }),
            "steps": [{"kind": "gm_turn", "message": "I cast it.", "replies": replies,
                       "expect": (0..last).map(committed).collect::<Vec<J>>()}]
        }));
        assert!(passed(&result), "{spell}: {}", said(&result));
    }
}

/// Whoever has none of a resource is told so. It answered with a Ruleset defect.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_resource_the_target_never_had_is_refused_in_words() {
    let (neri, state) = rift_member(0, "neri", None);
    let result = play_then(
        json!({
            "id": "a-resource-never-had", "description": "The bard tries to Rage.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": state}}],
            "participants": [neri], "rolls": [],
            "steps": [{"kind": "gm_turn", "message": "I rage!",
                       "replies": [spend("neri", "rage", 1), {"kind": "narration", "text": "Nothing comes."}],
                       "expect": []}]
        }),
        |directory| {
            let said = trace(directory).join("\n");
            assert!(said.contains("The target needs the recorded resource"), "{said}");
            assert!(!said.contains("report a Ruleset defect"), "{said}");
        },
    );
    assert!(passed(&result), "{}", said(&result));
}

/// A lamp on the floor that the Game Master gave a creature reference, as the creatures have.
fn lamp() -> J {
    let mut lamp = body("lamp", [5.0, 5.0, 0.0], "object");
    lamp["movement"] = json!("passable");
    lamp["metadata"]["is_object"] = json!(true);
    lamp["metadata"]["player"] = json!({"label": "Lamp", "kind": "object"});
    lamp
}

/// Bram and the wolf, with `more` on the map.
fn bram_faces_the_wolf_beside(more: Vec<J>) -> J {
    let mut bodies =
        vec![body("bram", [0.0, 0.0, 0.0], "humanoid"), body("wolf-1", [30.0, 0.0, 0.0], "beast")];
    bodies.extend(more);
    tool(
        "start_combat_encounter_entities",
        json!({"first_actor": "bram", "second_actor": "wolf-1", "first_surprised": false,
               "second_surprised": false, "tie_winner": "first", "combat_scenes": [field(bodies)]}),
    )
}

fn the_fight_stops() -> J {
    tool("end_combat_encounter", json!({"end_reason": "fighting_stopped"}))
}

/// A lamp is a lamp, whatever reference it came with: turns pass and the fight ends. Both were
/// refused, because the rules took the lamp for a creature.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_lamp_with_a_creature_reference_is_still_a_lamp() {
    let (bram, state) = rift_member(1, "bram", Some("player_character"));
    let result = play(json!({
        "id": "a-lamp-on-the-map", "description": "Bram and a wolf fight beside a lamp.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [bram], "rolls": rolled(20, &[15, 5]),
        "steps": [step("I wait.", vec![
            wolf(),
            bram_faces_the_wolf_beside(vec![lamp()]),
            tool("end_combat_turn", json!({})),
            the_fight_stops()
        ], json!([
            committed(1), committed(2), committed(3),
            {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 2, "id"], "equals": "lamp"},
            {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 2, "metadata", "participant_ref"], "equals": null}
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A creature on the map that nobody has saved is caught before the fight starts. Prepared, it joins.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_nobody_saved_is_caught_before_the_fight() {
    let (bram, state) = rift_member(1, "bram", Some("player_character"));
    let second = || body("wolf-2", [30.0, 10.0, 0.0], "beast");
    let mut other = wolf();
    other["arguments"]["creature_id"] = json!("wolf-2");
    let result = play_then(
        json!({
            "id": "a-wolf-nobody-saved", "description": "A second wolf stands on the map.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"bram": state}}],
            "participants": [bram], "rolls": rolled(20, &[15, 5]),
            "steps": [step("I draw my sword.", vec![
                wolf(),
                bram_faces_the_wolf_beside(vec![second()]),
                other,
                bram_faces_the_wolf_beside(vec![second()]),
                tool("end_combat_turn", json!({})),
                the_fight_stops()
            ], json!([committed(2), committed(3), committed(4), committed(5)]))]
        }),
        |directory| {
            let said = trace(directory).join("\n");
            assert!(said.contains("'wolf-2'"), "the refusal names the wolf: {said}");
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A fight that 0.4.2 saved with `more` on its map takes the rules update, and `then` follows.
fn a_042_fight_goes_on(id: &str, initiative: &[i64], more: Vec<J>, then: Vec<J>) {
    let (bram, state) = rift_member(1, "bram", Some("player_character"));
    let all: Vec<J> = (0..then.len()).map(committed).collect();
    let result = play_updating(
        "shipped-0.4.2",
        json!({
            "id": id, "description": "A saved fight takes the rules update.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"bram": state}},
                              {"key": "state", "value": rift_state("shipped-0.4.2")}],
            "participants": [bram], "rolls": rolled(20, initiative),
            "steps": [
                step("I wait.", vec![wolf(), bram_faces_the_wolf_beside(more)], json!([committed(1)])),
                {"kind": "rules_update", "expect": [
                    {"subject": "receipt", "path": ["preview", "compatible"], "equals": true},
                    {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
                    {"subject": "receipt", "path": ["state_kept"], "equals": true}]},
                {"kind": "resume", "expect": []},
                step("I put my sword away.", then, json!(all))
            ]
        }),
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A fight that 0.4.2 saved beside such a lamp, and a barrel nobody marked as an object, can end
/// after the rules update.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_fight_beside_a_lamp_ends_after_the_rules_update() {
    a_042_fight_goes_on(
        "update-042-lamp",
        &[15, 5],
        vec![lamp(), body("barrel", [5.0, 10.0, 0.0], "object")],
        vec![tool("end_combat_turn", json!({})), the_fight_stops()],
    );
}

/// 0.4.2 also let a fight start with a wolf on the map that nobody had prepared. No turn could end
/// and the fight couldn't either. It ends now; prepared, the wolf joins the next one.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_fight_with_a_wolf_nobody_prepared_ends_after_the_rules_update() {
    let second = || body("wolf-2", [30.0, 10.0, 0.0], "beast");
    let mut other = wolf();
    other["arguments"]["creature_id"] = json!("wolf-2");
    a_042_fight_goes_on(
        "update-042-wolf-nobody-prepared",
        &[15, 5, 15, 5],
        vec![second()],
        vec![
            the_fight_stops(),
            other,
            bram_faces_the_wolf_beside(vec![second()]),
            tool("end_combat_turn", json!({})),
            the_fight_stops(),
        ],
    );
}

/// `play`, starting from SRD Lite 0.3.29 as 0.4.1 shipped it (`tests/fixtures/shipped-0.4.1`), with
/// the live SRD Lite as the update a `rules_update` step takes.
fn play_from_041(scenario: J) -> JsonMap {
    play_from_041_with(
        scenario,
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    )
}

/// [`play_from_041`] with the SRD Lite that `sources` gives as the update, then `saved` reads the
/// scenario's campaign database before it is deleted.
fn play_from_041_with(
    scenario: J,
    sources: impl FnOnce(&Path) -> BundledSources,
    saved: impl FnOnce(&Path),
) -> JsonMap {
    play_updating("shipped-0.4.1", scenario, sources, saved)
}

/// `play`, starting from the SRD Lite in `tests/fixtures/<shipped>`, with the SRD Lite that
/// `sources` gives as the update a `rules_update` step takes; then `saved` reads the scenario's
/// campaign database before it is deleted.
fn play_updating(
    shipped: &str,
    scenario: J,
    sources: impl FnOnce(&Path) -> BundledSources,
    saved: impl FnOnce(&Path),
) -> JsonMap {
    let shipped = repository().join("tests").join("fixtures").join(shipped);
    let archive = || {
        BundledPackages::new(BundledSources::from_repository_root(&shipped)).bundled_srd_archive().unwrap()
    };
    play_updating_archive(archive, scenario, sources, saved)
}

/// [`play_updating`], starting from the package `archive` reads.
fn play_updating_archive(
    archive: impl FnOnce() -> Vec<u8>,
    scenario: J,
    sources: impl FnOnce(&Path) -> BundledSources,
    saved: impl FnOnce(&Path),
) -> JsonMap {
    play_through_updates(archive, scenario, |folder| vec![sources(folder)], saved)
}

/// [`play_updating_archive`] with one SRD Lite for each `rules_update` step, in order.
fn play_through_updates(
    archive: impl FnOnce() -> Vec<u8>,
    scenario: J,
    sources: impl FnOnce(&Path) -> Vec<BundledSources>,
    saved: impl FnOnce(&Path),
) -> JsonMap {
    let id = scenario["id"].as_str().unwrap();
    if !in_this_shard(id) {
        println!("{id}: played in another SYLVIA_SRD_SCENARIO_SHARD");
        return JsonMap::from_iter([("status".to_owned(), json!("passed"))]);
    }
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let archive = archive();
    let scenario = scenario.as_object().unwrap().clone();
    let name = scenario["id"].as_str().unwrap().to_owned();
    let package = Scratch::new(&format!("{name}-package"));
    let updates: Vec<_> = sources(&package.0)
        .into_iter()
        .map(|sources| std::sync::Arc::new(BundledPackages::new(sources)))
        .collect();
    let scratch = Scratch::new(&name);
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
    let result = runtime.block_on(async {
        tokio::time::timeout(
            std::time::Duration::from_secs(300),
            run_scenario_through_updates(&archive, &scenario, &scratch.0, &scenario_owner, &updates),
        )
        .await
        .unwrap_or_else(|_| panic!("{name}: no result after 300 s"))
    });
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    for line in trace(&scratch.0) {
        println!("{line}");
    }
    saved(&scratch.0);
    without_known_gaps(result, true)
}

/// SRD Lite as it ships, copied into `folder`, whose character state schema gains the optional
/// field `field` of shape `shape`.
fn srd_lite_with_character_field(folder: &Path, field: &str, shape: J) -> BundledSources {
    srd_lite_with_character(folder, |declaration| {
        declaration["entity_state_schema"]["properties"][field] = shape;
    })
}

/// SRD Lite as it ships, copied into `folder`, whose character declaration `edit` changes. Its
/// package record takes the character contract's schema hash and the record's content root again.
fn srd_lite_with_character(folder: &Path, edit: impl FnOnce(&mut J)) -> BundledSources {
    let root = folder.join("srd-lite");
    copy_tree(&repository().join("rulesets").join("srd-lite"), &root);
    let record_path = root.join("package-record.json");
    let mut record: J = serde_json::from_slice(&std::fs::read(&record_path).unwrap()).unwrap();
    let declaration = &mut record["participant_artifacts"][0];
    edit(declaration);
    let calculations = declaration["initial_state_calculations"].as_array().unwrap().clone();
    let hash = sylvia_domain::package_library::participant_schema_sha256(
        declaration["schema"].as_object().unwrap(),
        declaration["entity_state_schema"].as_object(),
        &calculations,
        declaration.get("initial_state_validation").and_then(J::as_object),
    )
    .unwrap();
    declaration["schema_sha256"] = json!(hash);
    let claim = sylvia_domain::package_library::content_root_for_record(record.as_object().unwrap());
    record["content_sha256"] = json!(claim);
    std::fs::write(&record_path, serde_json::to_vec_pretty(&record).unwrap()).unwrap();
    BundledSources { srd_root: root, ..BundledSources::from_repository_root(&repository()) }
}

/// A campaign on SRD Lite 0.3.29 (0.4.1's shipped package) takes an update whose only change to the
/// character contract is one new optional state field. The preview has no conflict and names the
/// field in plain words, the adoption commits, play goes on with a skill check, and the saved
/// bard still validates against the updated character state schema, read as a placed character
/// is checked (fields play adds, such as positions, allowed).
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_041_campaign_takes_a_new_optional_character_field() {
    let shape = json!({"type": "array", "items": {"type": "string"}, "uniqueItems": true});
    let (bard, bard_state) = rift_member(0, "neri", None);
    let schema = std::cell::OnceCell::new();
    let result = play_from_041_with(
        json!({
            "id": "added-character-field", "description": "A 0.4.1 campaign takes a new optional character field.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": bard_state}},
                              {"key": "state", "value": rift_041_state()}],
            "participants": [bard], "rolls": [{"sides": 20, "value": 12}],
            "steps": [
                {"kind": "rules_update", "expect": [
                    {"subject": "receipt", "path": ["preview", "conflicts"], "equals": []},
                    {"subject": "receipt", "path": ["preview", "compatible"], "equals": true},
                    {"subject": "receipt", "path": ["preview", "tool_changes", 0, "added_character_fields"], "equals": 1},
                    {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
                    {"subject": "receipt", "path": ["state_kept"], "equals": true}]},
                {"kind": "resume", "expect": []},
                {"kind": "gm_turn", "message": "I look for tracks around the camp.", "replies": [
                    tool("d20_test", json!({
                        "actor": "neri", "actor_state": "neri", "kind": "ability_check", "ability": "wisdom",
                        "skill": "survival", "target_number": 10, "circumstantial_modifier": 0,
                        "advantage": false, "disadvantage": false})),
                    {"kind": "narration", "text": "Neri finds the trail."}
                ], "expect": [
                    {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"}]}
            ]
        }),
        |folder| {
            let sources = srd_lite_with_character_field(folder, "expertise_skills", shape.clone());
            let record: J =
                serde_json::from_slice(&std::fs::read(sources.srd_root.join("package-record.json")).unwrap())
                    .unwrap();
            schema.set(record["participant_artifacts"][0]["entity_state_schema"].clone()).unwrap();
            sources
        },
        |directory| {
            passes_startup_check(directory);
            let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
            let entities: J = connection
                .query_row(
                    "SELECT value_json FROM campaign_state WHERE namespace = ?1 AND state_key = 'entities'",
                    ["sylvia.srd-lite.bg3"],
                    |row| row.get::<_, String>(0),
                )
                .map(|text| serde_json::from_str(&text).unwrap())
                .unwrap();
            let mut schema =
                schema.get().and_then(J::as_object).cloned().expect("the update's character state schema");
            schema.insert("additionalProperties".into(), J::Bool(true));
            sylvia_domain::schema_admission::validate_json_value(&entities["neri"], &schema, "Saved Neri")
                .expect("the saved bard validates against the updated schema");
            reads_the_updated_rules_reference(directory);
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// SRD Lite as it ships, copied into `folder`, with `changes` as what each version changes for the
/// player.
fn srd_lite_with_player_changes(folder: &Path, changes: &J) -> BundledSources {
    use sylvia_domain::player_changes::PLAYER_CHANGES_PATH;
    let root = folder.join("srd-lite");
    copy_tree(&repository().join("rulesets").join("srd-lite"), &root);
    let bytes = serde_json::to_vec(changes).unwrap();
    std::fs::create_dir_all(root.join("ui")).unwrap();
    std::fs::write(root.join(PLAYER_CHANGES_PATH), &bytes).unwrap();
    let declarations = "content/content-declarations.json";
    let mut value: J = serde_json::from_slice(&std::fs::read(root.join(declarations)).unwrap()).unwrap();
    let linked = value["inclusions"][0]["links"]["artifacts"].as_array_mut().unwrap();
    linked.push(PLAYER_CHANGES_PATH.into());
    linked.sort_by_key(|item| item.as_str().unwrap().to_owned());
    let declared = sylvia_domain::package_library::canonical_json_bytes(&value);
    std::fs::write(root.join(declarations), &declared).unwrap();
    let record_path = root.join("package-record.json");
    let mut record: J = serde_json::from_slice(&std::fs::read(&record_path).unwrap()).unwrap();
    let files = record["files"].as_array_mut().unwrap();
    files.retain(|file| file["path"] != declarations);
    for (path, bytes) in [(PLAYER_CHANGES_PATH, &bytes), (declarations, &declared)] {
        let sha256 = sylvia_base::hash::sha256_hex(bytes);
        files.push(json!({"bytes": bytes.len(), "path": path, "sha256": sha256}));
    }
    files.sort_by_key(|file| file["path"].as_str().unwrap().to_owned());
    let claim = sylvia_domain::package_library::content_root_for_record(record.as_object().unwrap());
    record["content_sha256"] = json!(claim);
    std::fs::write(&record_path, serde_json::to_vec_pretty(&record).unwrap()).unwrap();
    BundledSources { srd_root: root, ..BundledSources::from_repository_root(&repository()) }
}

/// A campaign on 0.4.1's SRD Lite updates past a version it never had. The preview tells the player
/// what both versions change, newest first, and nothing they already have. The adoption commits, and
/// the next turn's request to the model holds none of the lines.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_update_says_what_changes_for_the_player_in_every_version_they_skipped() {
    let record = std::fs::read(repository().join("rulesets/srd-lite/package-record.json")).unwrap();
    let live = serde_json::from_slice::<J>(&record).unwrap()["version"].clone();
    let (newest, skipped, had) =
        ("Wading through deep mud is slower.", "You can tie a rope to a post.", "Torches burn for an hour.");
    let told = json!([{"version": live, "lines": [newest]}, {"version": "between", "lines": [skipped]}]);
    let mut changes = told.clone();
    changes.as_array_mut().unwrap().push(json!({"version": "0.3.29", "lines": [had]}));
    let (bard, bard_state) = rift_member(0, "neri", None);
    let result = play_from_041_with(
        json!({
            "id": "update-says-what-changes", "description": "A player reads what an update changes.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": bard_state}},
                              {"key": "state", "value": rift_041_state()}],
            "participants": [bard], "rolls": [],
            "steps": [
                {"kind": "rules_update", "expect": [
                    {"subject": "receipt", "path": ["preview", "conflicts"], "equals": []},
                    {"subject": "receipt", "path": ["preview", "player_changes"], "equals": told},
                    {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
                    {"subject": "receipt", "path": ["state_kept"], "equals": true}]},
                {"kind": "resume", "expect": []},
                {"kind": "gm_turn", "message": "I look around the camp.", "replies": [
                    {"kind": "narration", "text": "The fire has burned low.",
                     "expect_request": {"contains": ["I look around the camp."],
                                        "omits": [newest, skipped, had]}}], "expect": []}
            ]
        }),
        |folder| srd_lite_with_player_changes(folder, &changes),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// After the update the campaign's current lock holds the bundled 5.2.1 reference, and the owner
/// reads its files: the shipped 0.4.1 reference and the bundled one share an id and version but
/// not their bytes. Memberships keep every lock's rows, so the latest load order is the current one.
fn reads_the_updated_rules_reference(directory: &Path) {
    use sylvia_store::AuthorityStore;

    let reference = "pneuma.srd.5.2.1.reference";
    let content = |path: &str| read_json(path)["content_sha256"].as_str().unwrap().to_owned();
    let shipped = content("tests/fixtures/shipped-0.4.1/rulesets/srd-lite/reference-package-record.json");
    let bundled = content("rulesets/srd-lite/reference-package-record.json");
    let database = directory.join("campaign.sqlite3");
    let connection = rusqlite::Connection::open(&database).unwrap();
    let current: String = connection
        .query_row(
            "SELECT sha256 FROM campaign_package_memberships WHERE campaign_id = ?1 AND package_id = ?2 \
             ORDER BY load_order DESC LIMIT 1",
            ["scenario-campaign", reference],
            |row| row.get(0),
        )
        .unwrap();
    drop(connection);
    assert_eq!(current, bundled, "the updated campaign's lock holds the bundled reference");
    let store = AuthorityStore::open_for_application_owner(&database, None).unwrap();
    let lock = store.current_package_lock("scenario-campaign").unwrap();
    let entry = lock.package_lock.entries().iter().find(|entry| entry.package_id() == reference).cloned();
    let entry = entry.expect("the current lock lists the reference");
    assert_eq!(entry.sha256(), bundled, "the current lock reads the bundled reference");
    if shipped != bundled {
        assert_ne!(entry.sha256(), shipped, "the current lock still reads the 0.4.1 reference");
    }
    let (id, version, sha256) = (entry.package_id(), entry.version(), entry.sha256());
    let paths = store.package_file_paths(id, version, sha256, 100_000).unwrap();
    let licence =
        paths.iter().find(|path| path.ends_with("LICENSE")).expect("the reference carries its licence");
    let bytes = store.package_file_bytes(id, version, sha256, licence, 1 << 22).unwrap();
    let text = String::from_utf8(bytes.expect("the reference's licence reads")).unwrap();
    assert!(text.contains("GNU AFFERO GENERAL PUBLIC LICENSE"), "the reference carries the AGPL licence");
}

/// The starting SRD Lite state 0.4.1's Rift Awakening Plan gives a new campaign (its advancement),
/// so the scenario's campaign is shaped like a real 0.4.1 save.
fn rift_041_state() -> J {
    rift_state("shipped-0.4.1")
}

/// The starting SRD Lite state the Rift Awakening Plan in `tests/fixtures/<shipped>` gives.
fn rift_state(shipped: &str) -> J {
    let plan = read_json(&format!("tests/fixtures/{shipped}/campaign-plans/rift-awakening/plan.json"));
    fn find(value: &J) -> Option<J> {
        match value {
            J::Object(map) if map.get("key") == Some(&json!("state")) && map.get("namespace").is_some() => {
                map.get("value").cloned()
            }
            J::Object(map) => map.values().find_map(find),
            J::Array(items) => items.iter().find_map(find),
            _ => None,
        }
    }
    find(&plan).expect("the Plan's starting state")
}

/// Design 11.3, the real-save test: a campaign on SRD Lite 0.3.29 (0.4.1's shipped package) is
/// stopped mid-fight with the companion bard's Vicious Mockery window open (`action-1`). It takes
/// the bundled rules update through the owner's preview and adoption, with the window kept and its
/// parameters as saved, and the player resumes. Then the player's message starts the GM's turn,
/// which plays `after`.
fn updated_mid_cast(id: &str, after: J, rolls: &[J]) -> JsonMap {
    updated_mid_cast_from("shipped-0.4.1", id, after, rolls)
}

/// [`updated_mid_cast`] for a campaign on the SRD Lite in `tests/fixtures/<shipped>`.
fn updated_mid_cast_from(shipped: &str, id: &str, after: J, rolls: &[J]) -> JsonMap {
    let cast = json!({"spell": "vicious_mockery", "caster": "neri", "caster_state": "neri",
                      "slot_resource": "cantrip", "verbal_component_available": true, "target": "wolf-1"});
    updated_with_open_cast(shipped, id, rift_member(0, "neri", Some("companion")), cast, after, rolls)
}

/// [`updated_mid_cast_from`] with the open cast's own caster and `cast`, the call that opens it.
fn updated_with_open_cast(
    shipped: &str,
    id: &str,
    (bard, bard_state): (J, J),
    cast: J,
    after: J,
    rolls: &[J],
) -> JsonMap {
    let pending = |path: &[&str]| {
        let mut full = vec![json!(LASTING), json!("pending_srd_actions"), json!("action-1")];
        full.extend(path.iter().map(|key| json!(key)));
        J::Array(full)
    };
    let mut all_rolls = vec![json!({"sides": 20, "value": 15}), json!({"sides": 20, "value": 5})];
    all_rolls.extend_from_slice(rolls);
    let live = |_: &Path| BundledSources::from_repository_root(&repository());
    let scenario = json!({
        "id": id, "description": "A saved campaign takes the rules update with a cast open.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}},
                          {"key": "state", "value": rift_state(shipped)}],
        "participants": [bard],
        "rolls": all_rolls,
        "steps": [
            {"kind": "gm_turn", "message": "Neri starts a cutting verse at the wolf.", "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
                tool("begin_srd_spell_action", cast)
            ], "stopped": true, "expect": [
                {"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"},
                {"subject": "receipt", "path": ["retry_offered"], "equals": false}]},
            {"kind": "rules_update", "expect": [
                {"subject": "receipt", "path": ["preview", "conflicts"], "equals": []},
                {"subject": "receipt", "path": ["preview", "compatible"], "equals": true},
                {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
                {"subject": "receipt", "path": ["state_kept"], "equals": true},
                {"subject": "state", "path": pending(&["kind"]), "equals": "spell_cast"},
                {"subject": "state", "path": pending(&["actor_state_id"]), "equals": "neri"},
                {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 11}]},
            {"kind": "resume", "expect": [
                {"subject": "receipt", "path": ["retry_offered"], "equals": false}]},
            after
        ]
    });
    play_updating(shipped, scenario, live, passes_startup_check)
}

/// Design 11.3: after the update, the open window completes. The wolf fails its save and takes
/// Vicious Mockery's 4 Psychic damage (HP 7), and the fight ends.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_open_cast_from_0_4_1_completes_after_the_rules_update() {
    let result = updated_mid_cast("update-then-complete", the_cast_settles(), &the_wolf_fails_its_save());
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Design 11.3, the second copy: after the update, the GM releases the open window instead. The
/// cast ends with no effect and the wolf is untouched; the bard's Action stays used and no spell
/// slot is spent (design section 6).
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_open_cast_from_0_4_1_is_released_after_the_rules_update() {
    let result = updated_mid_cast(
        "update-then-release",
        json!({"kind": "gm_turn", "message": "Neri lets the verse go.", "replies": [
            tool("release_srd_unresolved_spell_cast", json!({"pending_action_id": "action-1"})),
            tool("end_combat_encounter", json!({"end_reason": "fighting_stopped"})),
            {"kind": "narration", "text": "Neri swallows the verse, and the wolf slinks away."}
        ], "expect": [
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [0, "result", "result", "result_card", "summary", 0, "value"],
             "equals": "Vicious Mockery: casting released; the spell could not resolve. Its Action stays used and no spell slot is spent."},
            {"subject": "state", "path": [LASTING, "pending_srd_actions"], "equals": {}},
            {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 11}]}),
        &[],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Design 11.3, the third copy: after the update, the GM ends the bard's turn with the window
/// still open. Ending the turn resolves the window first (`resolved_first`), so the wolf takes the
/// damage before the turn passes.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn ending_the_turn_resolves_an_open_cast_from_0_4_1_first() {
    let result = updated_mid_cast(
        "update-then-end-turn",
        json!({"kind": "gm_turn", "message": "Neri's turn is over.", "replies": [
            tool("end_combat_turn", json!({})),
            tool("end_combat_encounter", json!({"end_reason": "fighting_stopped"})),
            {"kind": "narration", "text": "The verse lands as Neri steps back, and the wolf slinks away."}
        ], "expect": [
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [0, "result", "result", "resolved_first", 0, "tool"],
             "equals": "complete_srd_pending_action"},
            {"subject": "state", "path": [LASTING, "pending_srd_actions"], "equals": {}},
            {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 7}]}),
        &the_wolf_fails_its_save(),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A GM turn that opens the companion bard's Vicious Mockery window (`action-1`) at the wolf and
/// is stopped there (`stopped`: true, or "0.4.1" for owners before Stop Session settled it), then `after`.
fn stopped_mid_cast(id: &str, stopped: J, after: Vec<J>) -> J {
    let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
    let mut steps =
        vec![json!({"kind": "gm_turn", "message": "Neri starts a cutting verse at the wolf.", "replies": [
        wolf(),
        tool("start_combat_encounter_entities", json!({
            "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
        tool("begin_srd_spell_action", json!({
            "spell": "vicious_mockery", "caster": "neri", "caster_state": "neri",
            "slot_resource": "cantrip", "verbal_component_available": true, "target": "wolf-1"}))
    ], "stopped": stopped, "expect": [
        {"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"},
        {"subject": "receipt", "path": ["retry_offered"], "equals": false}]})];
    steps.extend(after);
    json!({
        "id": id, "description": "A GM turn is stopped with a cast window open, then play goes on.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5},
                  {"sides": 20, "value": 3}, {"sides": 6, "value": 4}],
        "steps": steps
    })
}

/// The wolf's failed Wisdom save (3) and Vicious Mockery's damage die (4).
fn the_wolf_fails_its_save() -> [J; 2] {
    [json!({"sides": 20, "value": 3}), json!({"sides": 6, "value": 4})]
}

/// The GM's next turn settles the stopped cast (the wolf fails its save and takes 4), then ends
/// the fight.
fn the_cast_settles() -> J {
    json!({"kind": "gm_turn", "message": "Neri finishes the verse.", "replies": [
        tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
        tool("end_combat_encounter", json!({"end_reason": "fighting_stopped"})),
        {"kind": "narration", "text": "The mockery lands, and the wolf slinks away."}
    ], "expect": [
        {"subject": "receipt", "path": ["status"], "equals": "committed"},
        {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
        {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 7}]})
}

/// Stop Session after the GM's turn committed a cast leaves no Retry for the stopped turn,
/// which Stop Session completed. After Resume a stale Retry is refused and changes nothing, and
/// the player's new message starts the resumed turn, where the GM settles the open window.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_stop_after_a_committed_cast_plays_on() {
    let result = play_then(
        stopped_mid_cast(
            "stop-after-cast",
            json!(true),
            vec![
                json!({"kind": "resume", "expect": [
            {"subject": "receipt", "path": ["retry_offered"], "equals": false}]}),
                json!({"kind": "gm_turn", "retry": true, "replies": [
            {"kind": "narration", "text": "Neri's verse hangs in the air."}
        ], "expect": [{"subject": "receipt", "path": ["refused"], "equals": "Interruption already has a different retry identity"},
                      {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 11}]}),
                the_cast_settles(),
            ],
        ),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A campaign an older owner stopped after a committed cast still offers Retry for its
/// completed turn, which nothing could carry on. Resume settles it, and play goes on.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn resume_rescues_a_campaign_stopped_after_a_committed_cast() {
    let mut scenario = stopped_mid_cast(
        "resume-rescues-stop",
        json!("0.4.1"),
        vec![
            json!({"kind": "resume", "expect": [
            {"subject": "receipt", "path": ["retry_offered"], "equals": false}]}),
            the_cast_settles(),
        ],
    );
    scenario["steps"][0]["expect"][1]["equals"] = json!(true);
    let result = play_then(scenario, passes_startup_check);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// One member of a shipped ready campaign's party, as [`rift_member`] builds the Rift Awakening's.
fn ready_member(campaign: &str, index: usize, id: &str, role: Option<&str>) -> (J, J) {
    let ready = read_json("app-data/campaign/ready-campaigns.json");
    let found = ready["campaigns"].as_array().unwrap().iter().find(|c| c["id"] == campaign).unwrap();
    let member = &found["party"][index];
    let character = &member["character"];
    let record = read_json("rulesets/srd-lite/package-record.json");
    let declaration = &record["participant_artifacts"][0];
    let mut data = character["participant"].as_object().unwrap().clone();
    data.insert("party_role".into(), role.map_or_else(|| member["role"].clone(), J::from));
    let calculations: Vec<J> = declaration["initial_state_calculations"].as_array().unwrap().clone();
    let state = verify_initial_character_state(
        &J::Object(data.clone()),
        character["entity_state"].as_object().unwrap(),
        declaration["entity_state_schema"].as_object().unwrap(),
        &calculations,
        declaration.get("initial_state_validation"),
        character.get("setting_data"),
    )
    .unwrap();
    let participant =
        json!({"id": id, "kind": declaration["kind"], "schema_id": declaration["schema_id"], "data": data});
    (participant, J::Object(state))
}

/// The Last Cart Through cleric, played by the player, starts a fight with a wolf 25 ft away.
fn cleric_fight(id: &str, rolls: Vec<J>, after: Vec<J>) -> JsonMap {
    cleric_fight_edited(id, |_| {}, rolls, after)
}

/// `cleric_fight` with `edit` applied to the cleric's saved state first.
fn cleric_fight_edited(id: &str, edit: impl FnOnce(&mut J), rolls: Vec<J>, after: Vec<J>) -> JsonMap {
    let (oren, mut oren_state) = ready_member("last-cart-through", 1, "oren", Some("player_character"));
    edit(&mut oren_state);
    let mut all_rolls = vec![json!({"sides": 20, "value": 15}), json!({"sides": 20, "value": 5})];
    all_rolls.extend(rolls);
    let mut steps =
        vec![json!({"kind": "gm_turn", "message": "I hold my ground against the wolf.", "replies": [
        wolf(),
        tool("start_combat_encounter_entities", json!({
            "first_actor": "oren", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("oren", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [25.0, 0.0, 0.0], "beast")])]})),
            tool("take_dodge_action", json!({"actor": "oren"})),
            tool("end_combat_turn", json!({})),
            tool("end_combat_turn", json!({})),
            {"kind": "narration", "text": "The wolf circles; Oren raises his holy symbol."}
    ], "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}]})];
    steps.extend(after);
    play(json!({
        "id": id, "description": "The party cleric fights a wolf.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"oren": oren_state}}],
        "participants": [oren], "rolls": all_rolls, "steps": steps
    }))
}

/// The Combat map's cast template, on the cleric's turn: `spell` and `slot` are the player's pick.
fn map_cast(spell: &str, slot: &str) -> J {
    json!({"kind": "player_action",
           "source": {"kind": "panel", "surface_id": "srd-coordinate-map", "action_id": "cast-spell"},
           "selection": {"map_revision": 1, "actor": "oren", "target": "wolf-1", "spell": spell, "slot": slot}})
}

/// The combat map lists the acting character's own prepared spells, each with the slots it
/// can use (Command, Light and Mending have other recipients, and no spell the character
/// lacks is offered), and its cast template casts the one the player picks. The wolf fails Sacred Flame's save and takes 6 Radiant damage.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_map_casts_the_clerics_own_spell() {
    let castable = json!([
        {"spell": "guidance", "label": "Guidance", "slots": ["cantrip"], "targeting": {"action":"cast-spell"}},
        {"spell": "sacred_flame", "label": "Sacred Flame", "slots": ["cantrip"], "targeting": {"action":"cast-spell"}},
        {"spell": "bless", "label": "Bless", "slots": ["spell_slot_1"], "targeting": {"action":"cast-group", "limits":{"spell_slot_1":3,"spell_slot_2":4,"spell_slot_3":5,"spell_slot_4":6,"spell_slot_5":7,"spell_slot_6":8,"spell_slot_7":9,"spell_slot_8":10,"spell_slot_9":11}}},
        {"spell": "cure_wounds", "label": "Cure Wounds", "slots": ["spell_slot_1"], "targeting": {"action":"cast-spell"}},
        {"spell": "guiding_bolt", "label": "Guiding Bolt", "slots": ["spell_slot_1"], "targeting": {"action":"cast-spell"}},
        {"spell": "healing_word", "label": "Healing Word", "slots": ["spell_slot_1"], "targeting": {"action":"cast-spell"}},
        {"spell": "spare_the_dying", "label": "Spare the Dying", "slots": ["cantrip"], "targeting": {"action":"cast-spell"}},
        {"spell": "shield_of_faith", "label": "Shield of Faith", "slots": ["spell_slot_1"], "targeting": {"action":"cast-spell"}},
    ]);
    let mut cast = map_cast("sacred_flame", "cantrip");
    cast["confirm"] = json!(true);
    cast["expect"] = json!([
        {"subject": "receipt", "path": ["status"], "equals": "committed"},
        {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 5}]);
    let listed = json!({"kind": "player_action",
        "source": {"kind": "panel", "surface_id": "srd-coordinate-map", "action_id": "cast-spell"},
        "selection": {"map_revision": 1, "actor": "oren", "target": "wolf-1", "spell": "sacred_flame", "slot": "cantrip"},
        "preview_only": true,
        "expect": [{"subject": "state", "path": [LASTING, "castable_spells", "actors", "oren"], "equals": castable}]});
    let result = cleric_fight(
        "map-casts-own-spell",
        vec![json!({"sides": 20, "value": 3}), json!({"sides": 8, "value": 6})],
        vec![listed, cast],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Exercise actual player panel bindings against the bundled party and the saved scene.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_group_cast_uses_the_selected_recipients() {
    let result = cleric_fight(
        "group-bless",
        vec![],
        vec![json!({
            "kind":"player_action", "confirm":true,
            "source":{"kind":"panel","surface_id":"srd-coordinate-map","action_id":"cast-group"},
            "selection":{"map_revision":1,"actor":"oren","targets":["oren","wolf-1"],"spell":"bless","slot":"spell_slot_1"},
            "expect":[{"subject":"receipt","path":["status"],"equals":"committed"}]
        })],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

fn bard_map_cast(spell: &str, action: &str, aim: J, mut dice: Vec<J>) -> JsonMap {
    let (mut bard, mut bard_state) = rift_member(0, "neri", None);
    if spell == "speak_with_animals" {
        // Prepare the self spell in place of Cure Wounds, keeping the normal bard's spell count.
        for list in
            [&mut bard["data"]["spellcasting_grants"][0]["spells"], &mut bard_state["prepared_spells"]]
        {
            let prepared = list.as_array_mut().unwrap().iter_mut().find(|s| **s == "cure_wounds").unwrap();
            *prepared = json!(spell);
        }
    }
    let mut selection = json!({"map_revision":1,"actor":"neri","spell":spell,"slot":"spell_slot_1"});
    selection.as_object_mut().unwrap().extend(aim.as_object().unwrap().clone());
    let mut rolls = vec![json!({"sides":20,"value":15}), json!({"sides":20,"value":5})];
    rolls.append(&mut dice);
    play(json!({"id":format!("mapped-{spell}"),"description":"A bard aims from a spell card.","covers":[],
        "initial_state":[{"key":"entities","value":{"neri":bard_state}}],"participants":[bard],"rolls":rolls,
        "steps":[{"kind":"gm_turn","message":"I face the wolf.","replies":[wolf(),
            tool("start_combat_encounter_entities",json!({"first_actor":"neri","second_actor":"wolf-1",
                "first_surprised":false,"second_surprised":false,"tie_winner":"first",
                "combat_scenes":[field(vec![body("neri",[0.0,0.0,0.0],"humanoid"),body("wolf-1",[10.0,0.0,0.0],"beast")])]})),
            {"kind":"narration","text":"The wolf snarls."}],
            "expect":[{"subject":"receipt","path":["status"],"equals":"committed"}]},
            {"kind":"player_action","confirm":true,
             "source":{"kind":"panel","surface_id":"srd-coordinate-map","action_id":action},
             "selection":selection,
             "expect":[{"subject":"receipt","path":["status"],"equals":"committed"},
                       {"subject":"state","path":[ENTITIES,"neri","resources","spell_slot_1"],"equals":1}]}]}))
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_self_cast_needs_no_other_creature() {
    let result = bard_map_cast("speak_with_animals", "cast-self", json!({}), vec![]);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_point_cast_uses_the_saved_scene() {
    let result = bard_map_cast(
        "sleep",
        "cast-point",
        json!({"aim_point":[10,0,0]}),
        vec![json!({"sides":20,"value":3})],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_direction_cast_uses_the_saved_scene() {
    let result = bard_map_cast(
        "thunderwave",
        "cast-direction",
        json!({"orientation":[1,0]}),
        vec![json!({"sides":8,"value":3}), json!({"sides":8,"value":4}), json!({"sides":20,"value":15})],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// One cast from a Combat map spell card, by the Rift Awakening bard on the fight's first turn.
/// She has also taken levels in a class that grants `spell` (`class`: its id, levels and
/// spellcasting ability), has it prepared, carries a component pouch, and `slot` holds two uses; the wolf stands at
/// `wolf_at`; `aim` is the card's own choice (a target, recipients, a point or a direction).
struct NeriCast {
    spell: &'static str,
    class: (&'static str, i64, &'static str),
    action: &'static str,
    slot: &'static str,
    aim: J,
    wolf_at: [f64; 3],
    dice: Vec<J>,
    /// Her saved state before the fight.
    edit: fn(&mut J),
    /// Other bodies on the map, with their saved states.
    others: Vec<(&'static str, [f64; 3], J)>,
    /// Party members among them, as the campaign's participants.
    members: Vec<J>,
    /// Walls on the map.
    walls: Vec<J>,
    /// Changes to the scene before the fight.
    stage: fn(&mut J),
}

impl NeriCast {
    fn new(spell: &'static str, action: &'static str, slot: &'static str, aim: J) -> Self {
        let class = match spell {
            "eldritch_blast" | "hex" => ("warlock", 1, "charisma"),
            "hunters_mark" => ("ranger", 1, "wisdom"),
            "beacon_of_hope" => ("cleric", 5, "wisdom"),
            "freedom_of_movement" => ("cleric", 7, "wisdom"),
            "power_word_heal" => ("cleric", 17, "wisdom"),
            "zone_of_truth" => ("cleric", 3, "wisdom"),
            "arcane_eye" => ("wizard", 7, "intelligence"),
            "guiding_bolt" => ("cleric", 1, "wisdom"),
            "true_strike" | "false_life" => ("sorcerer", 1, "charisma"),
            "shillelagh" => ("druid", 1, "wisdom"),
            "find_steed" => ("paladin", 5, "charisma"),
            "revivify" => ("cleric", 5, "wisdom"),
            "mass_cure_wounds" | "flame_strike" | "commune" | "insect_plague" => ("cleric", 9, "wisdom"),
            "contact_other_plane" => ("warlock", 9, "charisma"),
            "cone_of_cold" => ("sorcerer", 9, "charisma"),
            "fog_cloud" | "fire_bolt" | "shield" | "chromatic_orb" | "thunderwave" | "burning_hands" => {
                ("sorcerer", 1, "charisma")
            }
            "web" | "cloud_of_daggers" | "scorching_ray" | "dragons_breath" | "blur" | "hold_person"
            | "blindness_deafness" => ("sorcerer", 3, "charisma"),
            "lightning_bolt" | "fireball" | "fear" | "counterspell" => ("sorcerer", 5, "charisma"),
            "fly" | "vitriolic_sphere" | "ice_storm" | "fire_shield" => ("sorcerer", 7, "charisma"),
            "misty_step" => ("sorcerer", 3, "charisma"),
            "summon_dragon" => ("wizard", 9, "intelligence"),
            "freezing_sphere" => ("sorcerer", 11, "charisma"),
            "sunburst" => ("sorcerer", 15, "charisma"),
            _ => panic!("no class grants {spell} here"),
        };
        Self {
            spell,
            class,
            action,
            slot,
            aim,
            wolf_at: [10.0, 0.0, 0.0],
            dice: vec![],
            edit: |_| {},
            others: vec![],
            members: vec![],
            walls: vec![],
            stage: |_| {},
        }
    }

    fn wolf_at(mut self, x: f64) -> Self {
        self.wolf_at = [x, 0.0, 0.0];
        self
    }

    fn dice(mut self, dice: Vec<J>) -> Self {
        self.dice = dice;
        self
    }

    fn edit(mut self, edit: fn(&mut J)) -> Self {
        self.edit = edit;
        self
    }

    fn with(mut self, id: &'static str, at: [f64; 3], state: J) -> Self {
        self.others.push((id, at, state));
        self
    }

    /// Bram, Neri's companion, at `at`, outside the Initiative order.
    fn with_bram(mut self, at: [f64; 3]) -> Self {
        let (member, state) = rift_member(1, "bram", Some("companion"));
        self.members.push(member);
        self.others.push(("bram", at, state));
        self
    }

    fn stage(mut self, stage: fn(&mut J)) -> Self {
        self.stage = stage;
        self
    }

    fn wall(mut self, wall: J) -> Self {
        self.walls.push(wall);
        self
    }

    /// The cast step: it commits, a levelled spell spends one use of its slot, and `expect`
    /// holds the spell's own results.
    fn commits(&self, expect: J) -> J {
        let mut checks = vec![json!({"subject":"receipt","path":["status"],"equals":"committed"})];
        if self.slot != "cantrip" {
            checks.push(json!({"subject":"state","path":[ENTITIES,"neri","resources",self.slot],"equals":1}));
        }
        checks.extend(expect.as_array().unwrap().iter().cloned());
        self.step(J::Array(checks))
    }

    fn step(&self, expect: J) -> J {
        let mut selection = json!({"map_revision":1,"actor":"neri","spell":self.spell,"slot":self.slot});
        selection.as_object_mut().unwrap().extend(self.aim.as_object().unwrap().clone());
        json!({"kind":"player_action","confirm":true,
               "source":{"kind":"panel","surface_id":"srd-coordinate-map","action_id":self.action},
               "selection":selection,"expect":expect})
    }

    /// Neri with the class levels, spell, slots and component pouch the cast needs.
    fn caster(&self, role: Option<&str>) -> (J, J) {
        let (mut bard, mut bard_state) = rift_member(0, "neri", role);
        let (class, levels, ability) = self.class;
        bard["data"]["classes"].as_array_mut().unwrap().push(json!({"id": class, "level": levels}));
        bard["data"]["level"] = json!(1 + levels);
        // One grant holds the spell: with two, a cast must say which.
        let grants = bard["data"]["spellcasting_grants"].as_array_mut().unwrap();
        for grant in grants.iter_mut() {
            grant["spells"].as_array_mut().unwrap().retain(|spell| spell != self.spell);
        }
        grants.push(json!({"ability": ability, "source": class, "spells": [self.spell]}));
        if class == "wizard" {
            bard["data"]["wizard_spellbook"] = json!([self.spell]);
        }
        bard_state["prepared_spells"].as_array_mut().unwrap().push(json!(self.spell));
        bard_state["inventory"].as_array_mut().unwrap().push(json!("component_pouch"));
        bard_state["inventory_quantities"]["component_pouch"] = json!(1);
        bard_state["spell_materials"].as_array_mut().unwrap().push(json!({"components":[],
            "id":"component_pouch","inventory_item":"component_pouch","kind":"component_pouch",
            "quantity":1,"value_cp":2500}));
        if self.slot != "cantrip" {
            bard_state["resources"][self.slot] = json!(2);
            bard_state["resource_maxima"][self.slot] = json!(2);
        }
        (self.edit)(&mut bard_state);
        (bard, bard_state)
    }

    /// Play `id`: the fight starts, then `cast`.
    fn play(&self, id: &str, cast: J) -> JsonMap {
        self.play_steps(id, vec![cast])
    }

    /// Play `id`: the fight starts, then `steps`.
    fn play_steps(&self, id: &str, steps: Vec<J>) -> JsonMap {
        let (bard, bard_state) = self.caster(None);
        let mut entities = json!({"neri": bard_state});
        let mut bodies =
            vec![body("neri", [0.0, 0.0, 0.0], "humanoid"), body("wolf-1", self.wolf_at, "beast")];
        for (other, at, state) in &self.others {
            entities[*other] = state.clone();
            bodies.push(body(other, *at, "humanoid"));
        }
        let mut rolls = vec![json!({"sides":20,"value":15}), json!({"sides":20,"value":5})];
        rolls.extend(self.dice.iter().cloned());
        let mut scene = field(bodies);
        scene["geometry"] = J::Array(self.walls.clone());
        (self.stage)(&mut scene);
        let mut participants = vec![bard];
        participants.extend(self.members.iter().cloned());
        let mut played = vec![json!({"kind":"gm_turn","message":"I face the wolf.","replies":[wolf(),
                tool("start_combat_encounter_entities",json!({"first_actor":"neri","second_actor":"wolf-1",
                    "first_surprised":false,"second_surprised":false,"tie_winner":"first",
                    "combat_scenes":[scene]})),
                {"kind":"narration","text":"The wolf snarls."}],
                "expect":[{"subject":"receipt","path":["status"],"equals":"committed"}]})];
        played.extend(steps);
        play(json!({"id":id,"description":"A bard casts from a Combat map spell card.","covers":[],
            "initial_state":[{"key":"entities","value":entities}],"participants":participants,"rolls":rolls,
            "steps":played}))
    }

    /// Play `id` and require the cast to commit with `expect`.
    fn passes(&self, id: &str, expect: J) {
        let result = self.play(id, self.commits(expect));
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }

    /// Play `id` and require the map to refuse the cast before anything runs.
    fn is_refused(&self, id: &str) {
        self.is_refused_with(id, "");
    }

    /// [`Self::is_refused`] by the spell's own rules, which tell the player why; the scenario
    /// sees only the refusal's code.
    fn is_refused_by_the_rules(&self, id: &str) {
        self.is_refused_with(id, "ruleset_precondition_failed");
    }

    fn is_refused_with(&self, id: &str, code: &str) {
        let result = self.play(id, self.step(json!([])));
        if !in_this_shard(id) {
            return;
        }
        assert_eq!(result["steps"][0]["status"], "passed", "{result:?}");
        assert_eq!(result["steps"][1]["status"], "failed", "{result:?}");
        let told = result["steps"][1]["failures"][0]["message"].as_str().unwrap_or_default();
        assert!(told.contains(code), "{told}");
    }
}

/// Power Word Heal on Bram, who is Prone five feet away: he is asked whether to stand with his
/// Reaction, and no die has been rolled.
fn heals_prone_bram() -> NeriCast {
    let mut cast = NeriCast::new("power_word_heal", "cast-spell", "spell_slot_9", json!({"target":"bram"}))
        .with_bram([5.0, 0.0, 0.0])
        .edit(|state| state["action"] = json!(1));
    let bram = &mut cast.others[0].2;
    bram["conditions"] = json!(["prone"]);
    bram["hp"] = json!(3);
    bram["reaction_available"] = json!(true);
    cast
}

fn entity_is(id: &str, path: &[&str], equals: J) -> J {
    let path: Vec<&str> = [ENTITIES, id].iter().chain(path).copied().collect();
    json!({"subject":"state","path":path,"equals":equals})
}

/// Whether Neri still has her Action. Her state has to start with one written down: a creature that
/// never spent any holds no number.
fn action_is_free(free: bool) -> J {
    entity_is("neri", &["action"], json!(i64::from(free)))
}

/// A question asked before any roll is set aside, though it could have been answered: the cast is
/// taken back. Nothing is spent, it is still her turn, and after the campaign is closed and opened
/// again she casts it anew, Bram answers, and the slot and his Reaction are spent once.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_cast_whose_question_is_set_aside_spends_nothing() {
    let cast = heals_prone_bram();
    let untouched = || {
        vec![
            entity_is("neri", &["resources", "spell_slot_9"], json!(2)),
            action_is_free(true),
            entity_is("bram", &["hp"], json!(3)),
            entity_is("bram", &["conditions"], json!(["prone"])),
            entity_is("bram", &["reaction_available"], json!(true)),
        ]
    };
    let with = |first: J| J::Array([vec![first], untouched()].concat());
    let asked = || {
        cast.step(with(
            json!({"subject":"receipt","path":["choice","choice_id"],"equals":"power-word-heal-stand"}),
        ))
    };
    let result = cast.play_steps(
        "question-set-aside-power-word-heal",
        vec![
            asked(),
            json!({"kind":"set_choice_aside",
                "expect":with(json!({"subject":"receipt","path":["status"],"equals":"failed"}))}),
            json!({"kind":"reopen","expect":untouched()}),
            asked(),
            json!({"kind":"resolve_choice","option":"stand","expect":[
                {"subject":"receipt","path":["status"],"equals":"committed"},
                entity_is("neri", &["resources", "spell_slot_9"], json!(1)), action_is_free(false),
                entity_is("bram", &["conditions"], json!([])),
                entity_is("bram", &["reaction_available"], json!(false))
            ]}),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A roll the player has seen is not taken back: Neri holds a Bardic Inspiration die, her Guiding
/// Bolt misses the wolf by 4 and she is asked whether to roll it. The question can't be set aside,
/// after the campaign is closed and opened again either, so the cast can't be made anew for a better
/// roll. "Keep it for later" lets the miss stand: the slot and the Action are spent, the die is
/// still hers and the wolf is unhurt.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_missed_spell_attack_is_not_taken_back_by_setting_its_question_aside() {
    let die = || json!({"sides":6,"source":"neri","expires_tick":600});
    let cast = NeriCast::new("guiding_bolt", "cast-spell", "spell_slot_1", json!({"target":"wolf-1"}))
        // Cast; twice set aside, carried out to the question and then with the first answer; answered.
        .dice(
            [(20, 5), (20, 5), (20, 5), (6, 1), (20, 5), (20, 5), (6, 1), (20, 5)]
                .map(|(sides, value)| json!({"sides":sides,"value":value}))
                .to_vec(),
        )
        .edit(|state| {
            state["action"] = json!(1);
            state["reaction_available"] = json!(true);
            state["bardic_inspiration_die"] = json!({"sides":6,"source":"neri","expires_tick":600});
        });
    let with = |first: Option<J>, slots: i64, free: bool| {
        let mut expect = vec![
            entity_is("neri", &["resources", "spell_slot_1"], json!(slots)),
            action_is_free(free),
            entity_is("neri", &["reaction_available"], json!(true)),
            entity_is("neri", &["bardic_inspiration_die"], die()),
            wolf_hp_is(11),
        ];
        expect.extend(first);
        J::Array(expect)
    };
    let receipt = |path: J, equals: &str| Some(json!({"subject":"receipt","path":path,"equals":equals}));
    let refused = || json!({"kind":"set_choice_aside","refused":"roll_stands","expect":with(None, 2, true)});
    let result = cast.play_steps(
        "roll-stands-guiding-bolt",
        vec![
            cast.step(with(receipt(json!(["choice", "choice_id"]), "srd-bardic-inspiration"), 2, true)),
            refused(),
            json!({"kind":"reopen"}),
            refused(),
            json!({"kind":"resolve_choice","option":"keep",
                "expect":with(receipt(json!(["status"]), "committed"), 1, false)}),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The same for the other questions SRD Lite asks once a die is known, each one's "no" then letting
/// the roll stand: Heroic Inspiration after a check, Disciplined Survivor after a failed save, and
/// the Temporary Hit Points False Life has rolled.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn no_question_after_a_roll_takes_the_roll_back() {
    let asked = |choice: &str| json!({"subject":"receipt","path":["choice","choice_id"],"equals":choice});
    let committed = || json!({"subject":"receipt","path":["status"],"equals":"committed"});
    let refused = |kept: J| json!({"kind":"set_choice_aside","refused":"roll_stands","expect":[kept]});

    // `d20s`: asked; set aside, carried out to the question and then with the first answer; answered.
    let play_test = |id: &str, asks: J, choice: &str, d20s: usize, edit: fn(&mut J, &mut J), kept: J| {
        let (mut neri, mut state) = rift_member(0, "neri", None);
        edit(&mut neri, &mut state);
        let result = play(json!({"id":id,"description":"A D20 Test that asks once its die is known.",
        "covers":[],"participants":[neri],"initial_state":[{"key":"entities","value":{"neri":state}}],
        "rolls":vec![json!({"sides":20,"value":5}); d20s],
        "steps":[
            {"kind":"gm_turn","message":"I keep my nerve.","replies":[asks],
                "expect":[asked(choice)]},
            refused(kept.clone()),
            {"kind":"resolve_choice","option":"keep","expect":[committed(), kept]},
        ]}));
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    };
    play_test(
        "roll-stands-heroic-inspiration",
        tool(
            "d20_test",
            json!({"actor":"neri","actor_state":"neri","kind":"ability_check","ability":"wisdom",
                "skill":"insight","target_number":15,"circumstantial_modifier":0,"advantage":false,
                "disadvantage":false}),
        ),
        "srd-heroic-inspiration",
        // The first answer rolls the d20 again.
        5,
        |_, state| state["heroic_inspiration"] = json!(true),
        entity_is("neri", &["heroic_inspiration"], json!(true)),
    );
    play_test(
        "roll-stands-disciplined-survivor",
        tool(
            "resolve_srd_condition_saving_throw",
            json!({"target":"neri","ability":"wisdom","condition":"frightened","source_save_dc":15}),
        ),
        "disciplined-survivor",
        4,
        |neri, state| {
            neri["data"]["classes"].as_array_mut().unwrap().push(json!({"id":"monk","level":14}));
            neri["data"]["level"] = json!(15);
            state["resources"]["focus_point"] = json!(14);
            state["resource_maxima"]["focus_point"] = json!(14);
        },
        entity_is("neri", &["resources", "focus_point"], json!(14)),
    );

    let cast = NeriCast::new("false_life", "cast-self", "spell_slot_1", json!({}))
        .dice([3, 2].into_iter().cycle().take(8).map(|value| json!({"sides":4,"value":value})).collect())
        .edit(|state| state["temp_hp"] = json!(3));
    let slots = |left: i64| entity_is("neri", &["resources", "spell_slot_1"], json!(left));
    let result = cast.play_steps(
        "roll-stands-false-life",
        vec![
            cast.step(json!([asked("temporary-hit-point-replacement"), slots(2)])),
            refused(slots(2)),
            json!({"kind":"resolve_choice","option":"take_new",
                "expect":[committed(), slots(1), entity_is("neri", &["temp_hp"], json!(9))]}),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A cast whose question comes before any roll, queued with a move behind it: the queue stops at the
/// question, and once that is set aside it says the cast did not happen, however often it is read.
/// The move behind it was not made.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_queued_cast_whose_question_is_set_aside_did_not_happen() {
    let cast = heals_prone_bram();
    let queued =
        |id: &str, step: J| json!({"step_id":id,"source":step["source"],"selection":step["selection"]});
    let mut walk = cast.step(json!([]));
    walk["source"]["action_id"] = json!("move-walk");
    walk["selection"] = json!({"map_revision":1,"actor":"neri","aim_point":[5,0,0]});
    let queue = |path: J, equals: J| json!({"subject":"receipt","path":path,"equals":equals});
    let read = || {
        json!({"kind":"saved_queue","expect":[
            queue(json!(["status"]), json!("failed")),
            queue(json!(["error"]), json!("You set its question aside, so this action did not happen")),
            queue(json!(["steps",0,"receipt","status"]), json!("failed")),
            queue(json!(["steps",1,"status"]), json!("pending")),
            {"subject":"state","path":[ENTITIES,"neri","resources","spell_slot_9"],"equals":2}
        ]})
    };
    let result = cast.play_steps(
        "queued-question-set-aside",
        vec![
            json!({"kind":"action_sequence","steps":[queued("cast", cast.step(json!([]))), queued("walk", walk)],
                "expect":[
                    queue(json!(["status"]), json!("paused")),
                    queue(json!(["steps",0,"status"]), json!("awaiting_choice"))]}),
            json!({"kind":"set_choice_aside","expect":[queue(json!(["status"]), json!("failed"))]}),
            read(),
            read(),
            json!({"kind":"reopen"}),
            read(),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

fn wolf_hp_is(hp: i64) -> J {
    json!({"subject":"state","path":[ENTITIES,"wolf-1","hp"],"equals":hp})
}

fn bram_hp_is(hp: i64) -> J {
    json!({"subject":"state","path":[ENTITIES,"bram","hp"],"equals":hp})
}

/// Three cards for a friend 10 feet away. The cast asked how far away its area lay, which these
/// spells don't have, or for a Reaction that nobody had recorded.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_friend_takes_beacon_of_hope_freedom_of_movement_and_power_word_heal() {
    for (spell, slot, holds) in [
        ("beacon_of_hope", "spell_slot_3", neri_concentrates_on("beacon_of_hope")),
        ("freedom_of_movement", "spell_slot_4", json!([])),
        ("power_word_heal", "spell_slot_9", json!([bram_hp_is(12)])),
    ] {
        let mut cast = NeriCast::new(spell, "cast-spell", slot, json!({"target": "bram"}))
            .with_bram([5.0, 0.0, 0.0])
            .wolf_at(30.0);
        cast.others[0].2["hp"] = json!(3);
        cast.passes(&format!("card-{spell}"), holds);
    }
}

/// The same outside a fight, in words: the Game Master's first try is enough. The fight before it only
/// gives Neri a map to measure on. Foresight takes a minute to cast.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_spell_without_an_area_is_cast_outside_a_fight_at_the_first_try() {
    for (spell, class, slot, whom) in [
        (
            "beacon_of_hope",
            ("cleric", 5, "wisdom"),
            "spell_slot_3",
            json!({"targets": ["neri"], "targets_max_distance": 0}),
        ),
        ("freedom_of_movement", ("cleric", 7, "wisdom"), "spell_slot_4", json!({"target": "neri"})),
        ("foresight", ("druid", 17, "wisdom"), "spell_slot_9", json!({"target": "neri"})),
    ] {
        let caster = NeriCast { spell, class, ..NeriCast::new("shillelagh", "", slot, json!({})) };
        let (neri, state) = caster.caster(None);
        let cast = |name: &str, more: J| {
            let mut call = json!({"spell": spell, "caster": "neri", "caster_state": "neri", "slot_resource": slot,
                "all_targets_willing": true, "verbal_component_available": true,
                "somatic_component_available": true, "material_component_available": true});
            for part in [&whom, &more] {
                call.as_object_mut().unwrap().extend(part.as_object().unwrap().clone());
            }
            tool(name, call)
        };
        let bodies =
            vec![body("neri", [0.0, 0.0, 0.0], "humanoid"), body("wolf-1", [30.0, 0.0, 0.0], "beast")];
        let mut calls = vec![
            wolf(),
            tool(
                "start_combat_encounter_entities",
                json!({"first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                       "second_surprised": false, "tie_winner": "first", "combat_scenes": [field(bodies)]}),
            ),
            ends_the_fight(),
        ];
        if spell == "foresight" {
            calls.push(cast("begin_srd_spell_cast", json!({})));
            calls.push(tool(
                "continue_srd_spell_cast",
                json!({"caster_state": "neri", "elapsed_rounds": 10, "uninterrupted": true,
                       "verbal_component_available": true, "somatic_component_available": true,
                       "material_component_available": true}),
            ));
        }
        calls.push(cast(
            "cast_spell_outside_combat",
            json!({"target_willing": true, "target_distance": 0, "caster_can_see_target": true,
                   "caster_can_touch_target": true, "cover": "none"}),
        ));
        let mut expect: Vec<J> = (0..calls.len()).map(committed).collect();
        expect.push(json!({"subject": "state", "path": [ENTITIES, "neri", "resources", slot], "equals": 1}));
        let result = play(json!({
            "id": format!("{spell}-outside-a-fight"), "description": "A spell without an area, outside a fight.",
            "covers": [], "initial_state": [{"key": "entities", "value": {"neri": state}}],
            "participants": [neri], "rolls": rolled(20, &[15, 5]),
            "steps": [step("I cast it on myself.", calls, J::Array(expect))]
        }));
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }
}

fn neri_concentrates_on(spell: &str) -> J {
    json!([{"subject": "state", "path": [ENTITIES, "neri", "concentration_spell_id"], "equals": spell}])
}

/// The friend lies Prone and hasn't had a turn, so nobody has recorded a Reaction yet. It is still
/// theirs: Power Word Heal asks whether they stand, and standing spends it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_prone_friend_who_has_not_acted_stands_after_power_word_heal() {
    let mut cast = NeriCast::new("power_word_heal", "cast-spell", "spell_slot_9", json!({"target": "bram"}))
        .with_bram([5.0, 0.0, 0.0])
        .wolf_at(30.0);
    cast.others[0].2["hp"] = json!(3);
    cast.others[0].2["conditions"] = json!(["prone"]);
    let asked = cast.step(json!([
        {"subject": "receipt", "path": ["choice", "choice_id"], "equals": "power-word-heal-stand"}]));
    let stands = json!({"kind": "resolve_choice", "option": "stand", "expect": [
        {"subject": "receipt", "path": ["status"], "equals": "committed"}, bram_hp_is(12),
        {"subject": "state", "path": [ENTITIES, "bram", "conditions"], "equals": []},
        {"subject": "state", "path": [ENTITIES, "bram", "reaction_available"], "equals": false}]});
    let result = cast.play_steps("power-word-heal-stand", vec![asked, stands]);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Zone of Truth fills a place and Arcane Eye floats at one. Neither has a creature to name, and
/// each was refused for the want of one.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_spell_cast_at_a_place_needs_no_target() {
    for (spell, slot, place, holds) in [
        (
            "zone_of_truth",
            "spell_slot_2",
            json!({"dialogue_position": [0, 20, 0]}),
            json!({"subject": "state", "path": [LASTING, "has_truth_zones"], "equals": true}),
        ),
        (
            "arcane_eye",
            "spell_slot_4",
            json!({"information_position": [0, 20, 5], "information_lighting": "bright"}),
            json!({"subject": "state", "path": [ENTITIES, "neri", "concentration_spell_id"], "equals": "arcane_eye"}),
        ),
    ] {
        let mut call = json!({"spell": spell, "caster": "neri", "caster_state": "neri", "slot_resource": slot,
            "verbal_component_available": true, "somatic_component_available": true,
            "material_component_available": true});
        call.as_object_mut().unwrap().extend(place.as_object().unwrap().clone());
        let turn = step(
            "I cast it over there.",
            vec![
                tool("begin_srd_spell_action", call),
                tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
            ],
            json!([
                committed(0),
                committed(1),
                holds,
                {"subject": "state", "path": [ENTITIES, "neri", "resources", slot], "equals": 1}
            ]),
        );
        let result =
            NeriCast::new(spell, "", slot, json!({})).play_steps(&format!("{spell}-no-target"), vec![turn]);
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }
}

fn neri_hp_is(hp: i64) -> J {
    json!({"subject":"state","path":[ENTITIES,"neri","hp"],"equals":hp})
}

/// Scripted rolls of one die size, in order.
fn rolled(sides: i64, values: &[i64]) -> Vec<J> {
    values.iter().map(|value| json!({"sides":sides,"value":value})).collect()
}

/// Summary row `row` of the cast's result card.
fn card_row(row: usize, label: &str, value: J) -> J {
    json!({"subject":"receipt","path":["result","context","_spell_card_summary",row],
           "equals":{"label":label,"value":value}})
}

/// The value of detail row `row` on the cast's result card.
fn card_detail(row: usize, value: J) -> J {
    json!({"subject":"receipt","path":["result","context","_spell_detail_rows",row,"value"],"equals":value})
}

/// `field` of the spell area Neri keeps up by concentration.
fn neri_area(field: &str, value: J) -> J {
    json!({"subject":"state","path":[LASTING,"persistent_spell_areas","neri",field],"equals":value})
}

/// The attack rider from spell cast `source` names the wolf.
fn marks_the_wolf(source: &str) -> J {
    json!({"subject":"state","path":[LASTING,"attack_rider_sources",source,"target"],"equals":"wolf-1"})
}

/// Neri carries `item` as the material component `component`, worth `value_cp`.
fn carries_material(neri: &mut J, item: &str, component: &str, value_cp: i64) {
    if !neri["inventory"].as_array().unwrap().contains(&json!(item)) {
        neri["inventory"].as_array_mut().unwrap().push(json!(item));
        neri["inventory_quantities"][item] = json!(1);
    }
    neri["spell_materials"].as_array_mut().unwrap().push(json!({"components":[component],"id":item,
        "inventory_item":item,"kind":"specific","quantity":1,"value_cp":value_cp}));
}

/// Neri holds a quarterstaff in place of her dagger, and carries mistletoe.
fn holds_a_quarterstaff(neri: &mut J) {
    neri["weapon_sets"]["melee"]["main_hand"] = json!("quarterstaff");
    neri["inventory"].as_array_mut().unwrap().push(json!("quarterstaff"));
    neri["inventory_quantities"]["quarterstaff"] = json!(1);
    carries_mistletoe(neri);
}

fn carries_mistletoe(neri: &mut J) {
    carries_material(neri, "mistletoe", "shillelagh.1", 0);
}

/// Neri carries a diamond worth 300 GP.
fn carries_a_diamond(neri: &mut J) {
    carries_material(neri, "diamond", "revivify.1", 30000);
}

/// Neri is down to 3 hit points.
fn wounded(neri: &mut J) {
    neri["hp"] = json!(3);
}

/// Bram, the party fighter, down to 2 hit points.
fn bram_wounded() -> J {
    let (_, mut bram) = rift_member(1, "bram", Some("companion"));
    bram["hp"] = json!(2);
    bram
}

/// Bram, the party fighter, died this round.
fn bram_just_died() -> J {
    let (_, mut bram) = rift_member(1, "bram", Some("companion"));
    for (key, value) in [
        ("hp", json!(0)),
        ("is_alive", json!(false)),
        ("death_tick", json!(0)),
        ("death_protected_ticks", json!(0)),
        ("soul_willing", json!(true)),
        ("body_available", json!(true)),
        ("death_old_age", json!(false)),
        ("death_was_undead", json!(false)),
    ] {
        bram[key] = value;
    }
    bram
}

/// One beam at level 1: the wolf takes its Force damage, and the card shows the beam's own
/// attack roll.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_eldritch_blast_hits_the_chosen_creature() {
    NeriCast::new("eldritch_blast", "cast-spell", "cantrip", json!({"target":"wolf-1"}))
        .dice([rolled(20, &[15]), rolled(10, &[7])].concat())
        .passes(
            "map-cast-eldritch-blast",
            json!([
                wolf_hp_is(4),
                card_row(2, "Wolf", json!("Hit; damage 7")),
                card_detail(1, json!("Attack roll \u{b7} AC 12 \u{b7} Hit"))
            ]),
        );
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_hex_curses_the_chosen_creature() {
    NeriCast::new("hex", "cast-spell", "spell_slot_1", json!({"target":"wolf-1"})).passes(
        "map-cast-hex",
        json!([marks_the_wolf("srd_cast:1"), card_row(5, "Cursed", json!("Strength checks"))]),
    );
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_hunters_mark_marks_the_chosen_creature() {
    NeriCast::new("hunters_mark", "cast-spell", "spell_slot_1", json!({"target":"wolf-1"}))
        .passes("map-cast-hunters-mark", json!([marks_the_wolf("srd_cast:1")]));
}

/// Neri stabs the wolf for the `nth` time: 1 + 2 Dexterity, and 1 more from the spell on it.
fn stabs_the_marked_wolf(message: &str, mut turn: Vec<J>, nth: usize, hp: i64) -> J {
    let attack = turn.len();
    turn.push(bard_dagger_attack("begin_srd_character_attack", "melee", false));
    turn.push(tool("complete_srd_pending_action", json!({"pending_action_id": format!("action-{nth}")})));
    step(message, turn, json!([committed(attack), committed(attack + 1), wolf_hp_is(hp)]))
}

/// The dice of a dagger hit on a marked creature that dodges: to hit, twice, then the mark and the
/// dagger.
fn stab_of_a_dodger() -> Vec<J> {
    [rolled(20, &[15, 15]), rolled(6, &[1]), rolled(4, &[1])].concat()
}

/// A mark cast as a new campaign's first action lasts its printed hour. It adds its die on the turn
/// it is cast and on the caster's next one, is up 599 rounds after the cast, and gone at 600.
fn a_first_mark_lasts_its_hour(spell: &'static str) {
    let up = |spell: J| holds("neri", "concentration_spell_id", spell);
    let mark = NeriCast::new(spell, "cast-spell", "spell_slot_1", json!({"target":"wolf-1"}))
        .wolf_at(5.0)
        .dice([rolled(20, &[15]), rolled(6, &[1]), rolled(4, &[1]), stab_of_a_dodger()].concat());
    let waits = |message: &str, rounds: i64, spell: J| {
        let time = tool("advance_srd_lasting_time", json!({"elapsed_rounds": rounds}));
        step(message, vec![time], json!([committed(0), up(spell)]))
    };
    let result = mark.play_steps(
        &format!("first-mark-{spell}"),
        vec![
            mark.commits(json!([marks_the_wolf("srd_cast:1"), up(json!(spell))])),
            stabs_the_marked_wolf("I stab it.", vec![], 1, 7),
            stabs_the_marked_wolf(
                "I stab it again.",
                vec![ends_the_turn(), tool("take_dodge_action", json!({"actor":"wolf-1"})), ends_the_turn()],
                2,
                3,
            ),
            step("I let it limp away.", vec![ends_the_fight()], json!([committed(0), up(json!(spell))])),
            waits("I follow its trail.", 598, json!(spell)),
            waits("I sit down.", 1, J::Null),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_first_hex_lasts_its_hour() {
    a_first_mark_lasts_its_hour("hex");
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_first_hunters_mark_lasts_its_hour() {
    a_first_mark_lasts_its_hour("hunters_mark");
}

/// A spell a multiclass Neri knows beside the one a test is about, her levels in the class it comes
/// from, its ability and that class.
type Known = (&'static str, i64, &'static str, &'static str);

const ELDRITCH_BLAST: Known = ("eldritch_blast", 1, "charisma", "warlock");
const FIREBALL: Known = ("fireball", 5, "charisma", "sorcerer");
const DIVINE_SMITE: Known = ("divine_smite", 1, "charisma", "paladin");

fn learns(bard: &mut J, state: &mut J, (spell, levels, ability, class): Known) {
    let data = &mut bard["data"];
    let grants = data["spellcasting_grants"].as_array_mut().unwrap();
    if let Some(grant) = grants.iter_mut().find(|grant| grant["source"] == class) {
        grant["spells"].as_array_mut().unwrap().push(json!(spell));
    } else {
        grants.push(json!({"ability": ability, "source": class, "spells": [spell]}));
        data["classes"].as_array_mut().unwrap().push(json!({"id": class, "level": levels}));
        data["level"] = json!(data["level"].as_i64().unwrap() + levels);
    }
    state["prepared_spells"].as_array_mut().unwrap().push(json!(spell));
}

/// Neri, with `mark` and the `also` spells, and Bram fight two wolves on the map, Neri first and the
/// wolf beside them, `wolf-1`, last. It has `hit_points`; the other stands 20 ft behind them.
struct MarkFight {
    mark: &'static str,
    also: &'static [Known],
    hit_points: i64,
    /// Neri's levels in the class that grants the mark, beside one as a Bard.
    levels: i64,
    bram_hit_points: Option<i64>,
    /// The first wolf's stat block names the mark's damage type here.
    defense: Option<&'static str>,
    /// Where the second wolf stands on the line through Neri and the first.
    second_wolf_at: f64,
    /// What else Neri has with them.
    carries: fn(&mut J),
}

/// The spell cast `srd_cast:1` is on `creature`.
fn is_marked(creature: &str) -> J {
    json!({"subject":"state","path":[LASTING,"attack_rider_sources","srd_cast:1","target"],"equals":creature})
}

fn moves_the_mark() -> J {
    tool(
        "transfer_srd_attack_mark",
        json!({"caster_state":"neri","target_state":"wolf-2","source_id":"srd_cast:1"}),
    )
}

/// The rest of the round after Neri's turn: the other wolf's turn, then Bram's.
fn the_others_act() -> Vec<J> {
    vec![ends_the_turn(), ends_the_turn(), ends_the_turn()]
}

impl MarkFight {
    fn new(mark: &'static str, also: &'static [Known]) -> Self {
        Self {
            mark,
            also,
            hit_points: 1,
            levels: 1,
            bram_hit_points: None,
            defense: None,
            second_wolf_at: -20.0,
            carries: |_| {},
        }
    }

    fn cast(&self, target: &str) -> NeriCast {
        let mut cast = NeriCast::new(self.mark, "cast-spell", "spell_slot_1", json!({"target":target}));
        cast.class.1 = self.levels;
        cast
    }

    /// The step in which Neri casts the mark on `target`.
    fn marks(&self, target: &str) -> J {
        self.cast(target).commits(json!([is_marked(target)]))
    }

    /// The step in which Neri casts `spell` from the map.
    fn blasts(&self, spell: &'static str, slot: &'static str, action: &'static str, aim: J, expect: J) -> J {
        NeriCast::new(spell, action, slot, aim).commits(expect)
    }

    fn play(&self, id: &str, dice: Vec<J>, steps: Vec<J>) -> JsonMap {
        let (mut bard, mut state) = self.cast("wolf-1").caster(None);
        for spell in self.also {
            learns(&mut bard, &mut state, *spell);
        }
        (self.carries)(&mut state);
        state["resources"]["spell_slot_3"] = json!(2);
        state["resource_maxima"]["spell_slot_3"] = json!(2);
        let (bram, mut bram_state) = rift_member(1, "bram", Some("companion"));
        if let Some(hit_points) = self.bram_hit_points {
            bram_state["hp"] = json!(hit_points);
        }
        let a_wolf = |id: &str, hit_points: i64| {
            let mut wolf = wolf();
            wolf["arguments"]["creature_id"] = json!(id);
            wolf["arguments"]["hit_points"] = json!(hit_points);
            wolf
        };
        let start = tool(
            "start_group_combat_encounter",
            json!({"combatants": ["neri", "wolf-2", "bram", "wolf-1"],
                   "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                body("bram", [0.0, 5.0, 0.0], "humanoid"),
                                                body("wolf-1", [5.0, 0.0, 0.0], "beast"),
                                                body("wolf-2", [self.second_wolf_at, 0.0, 0.0], "beast")])]}),
        );
        let mut first_wolf = a_wolf("wolf-1", self.hit_points);
        if let Some(defense) = self.defense {
            first_wolf["arguments"][defense] = json!([mark_kind(self.mark).1]);
        }
        let opening = vec![first_wolf, a_wolf("wolf-2", 11), start];
        let steps = [vec![step("Two wolves. I'm ready.", opening, json!([committed(2)]))], steps].concat();
        let dice = [rolled(20, &[18, 14, 9, 2]), dice].concat();
        play(json!({
            "id": id, "covers": [], "description": "A mark on one of two wolves.",
            "initial_state": [{"key": "entities", "value": {"neri": state, "bram": bram_state}}],
            "participants": [bard, bram], "steps": steps,
            "rolls": dice,
        }))
    }
}

fn all_pass(results: Vec<JsonMap>) {
    for result in results {
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// Neri's Chromatic Orb hits the first wolf with `first` on its dice, then the Game Master makes
/// `replies`. A leap to the second wolf rolls 1, 2 and 3 once its hit is completed.
fn orb_fight(id: &str, second_wolf_at: f64, first: [i64; 3], replies: Vec<J>, expect: J) -> JsonMap {
    let hit = |orb: [i64; 3]| [rolled(20, &[15]), rolled(8, &orb)].concat();
    let fight = MarkFight {
        hit_points: 40,
        second_wolf_at,
        carries: |neri| carries_material(neri, "diamond", "chromatic_orb.1", 5000),
        ..MarkFight::new("chromatic_orb", &[])
    };
    let orb = tool(
        "cast_spell",
        json!({"spell": "chromatic_orb", "caster": "neri", "caster_state": "neri", "target": "wolf-1",
               "slot_resource": "spell_slot_1", "selected_damage_type": "fire",
               "verbal_component_available": true, "somatic_component_available": true,
               "material_component_available": true, "material_item_ids": ["diamond"]}),
    );
    let leaps = expect[0]["equals"] == json!(5);
    let dice = if leaps { [hit(first), hit([1, 2, 3])].concat() } else { hit(first) };
    let thrown = step("I throw the Orb.", vec![orb], json!([wolf_hp_is(40 - first.iter().sum::<i64>())]));
    fight.play(id, dice, vec![thrown, step("Can it reach the other wolf?", replies, expect)])
}

/// The Orb's earned leap goes to `target`, or is given up without one.
fn orb_leaps(target: Option<&str>) -> J {
    let mut choice = json!({"caster_state": "neri", "pending_action_id": "action-1"});
    if let Some(target) = target {
        choice["target"] = json!(target);
    }
    tool("choose_srd_chromatic_orb_leap", choice)
}

/// Chromatic Orb leaps when two of its dice match, to a creature within 30 feet of the one it hit.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_chromatic_orb_with_two_matching_dice_leaps_to_a_creature_within_reach() {
    let other_wolf = |hit_points: i64| json!({"subject": "state", "path": [ENTITIES, "wolf-2", "hp"], "equals": hit_points});
    let settled = json!({"subject": "state", "path": [LASTING, "pending_srd_action_stack"], "equals": []});
    let reason =
        |text: &str| json!({"subject": "tool_results", "path": [0, "result", "reason"], "equals": text});
    all_pass(vec![
        orb_fight(
            "orb-leaps",
            -20.0,
            [3, 3, 2],
            vec![
                orb_leaps(Some("wolf-2")),
                tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
            ],
            json!([other_wolf(5), settled]),
        ),
        orb_fight(
            "orb-out-of-reach",
            -40.0,
            [3, 3, 2],
            vec![orb_leaps(Some("wolf-2")), orb_leaps(None)],
            json!([
                other_wolf(11),
                settled,
                reason("Record the actual hop distance (at most 30 feet) and caster distance.")
            ]),
        ),
        orb_fight(
            "orb-dice-differ",
            -20.0,
            [1, 4, 3],
            vec![orb_leaps(Some("wolf-2"))],
            json!([
                other_wolf(11),
                reason("Choose only the top original pending Orb action. Check input 'pending_action_id'.")
            ]),
        ),
    ]);
}

const MARKS: [&str; 2] = ["hex", "hunters_mark"];

/// A mark's name and its damage type.
fn mark_kind(mark: &str) -> (&'static str, &'static str) {
    if mark == "hex" {
        ("Hex", "necrotic")
    } else {
        ("Hunter’s Mark", "force")
    }
}

/// What a hit's result says of a mark's `dice` d6s, each showing 1.
fn mark_line(mark: &str, dice: usize) -> String {
    let (name, kind) = mark_kind(mark);
    format!("{name} dice {}; {dice} {kind}.", vec!["1"; dice].join(", "))
}

/// The last result's detail rows hold `value` at `row`.
fn detail_says(row: usize, value: String) -> J {
    json!({"subject": "tool_results", "path": [0, "result", "result", "result_card", "details", row, "value"],
           "equals": value})
}

/// A mark adds its die to the Attack button's hit, and two dice to a critical hit. 1 + 2 Dexterity
/// and 1 from the mark; then 1 + 1 + 2 Dexterity and 1 + 1.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_mark_adds_its_die_to_the_attack_button() {
    for mark in MARKS {
        let fight = MarkFight { hit_points: 11, ..MarkFight::new(mark, &[]) };
        let stab = |hp: i64, dice: usize| {
            let attack = bard_dagger_attack("resolve_combat_attack", "melee", false);
            let says = detail_says(5, mark_line(mark, dice));
            step("I stab it.", vec![attack], json!([committed(0), wolf_hp_is(hp), says]))
        };
        let hit = [rolled(20, &[15]), rolled(4, &[1]), rolled(6, &[1])].concat();
        let critical = [rolled(20, &[20]), rolled(4, &[1, 1]), rolled(6, &[1, 1])].concat();
        all_pass(vec![
            fight.play(&format!("{mark}-attack-button"), hit, vec![fight.marks("wolf-1"), stab(7, 1)]),
            fight.play(&format!("{mark}-critical-hit"), critical, vec![fight.marks("wolf-1"), stab(5, 2)]),
        ]);
    }
}

/// Against a creature that resists the mark's damage, is immune or is vulnerable, the result says
/// what the mark's die left. The knife's 1 + 2 is Piercing and stays whole. The Attack button rolls
/// the knife's die first, the attack in two steps the mark's.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_marks_line_says_what_the_creatures_defenses_left() {
    let [to_hit, knife, curse] = [rolled(20, &[15]), rolled(4, &[1]), rolled(6, &[5])];
    let knife_first = [to_hit.clone(), knife.clone(), curse.clone()].concat();
    let mark_first = [to_hit, curse, knife].concat();
    for mark in MARKS {
        let (name, kind) = mark_kind(mark);
        for (defense, left) in
            [("damage_resistances", 2), ("damage_immunities", 0), ("damage_vulnerabilities", 10)]
        {
            let fight = MarkFight { hit_points: 20, defense: Some(defense), ..MarkFight::new(mark, &[]) };
            let says = |row: usize| {
                let line = format!("{name} dice 5; 5 {kind}, {left} after defenses.");
                json!([committed(0), wolf_hp_is(20 - 3 - left), detail_says(row, line)])
            };
            let attack = |action: &str| bard_dagger_attack(action, "melee", false);
            let button = step("I stab it.", vec![attack("resolve_combat_attack")], says(5));
            let begins =
                step("I stab it.", vec![attack("begin_srd_character_attack")], json!([committed(0)]));
            let finish = tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"}));
            let finishes = step("And the knife goes in.", vec![finish], says(2));
            all_pass(vec![
                fight.play(
                    &format!("{mark}-{defense}"),
                    knife_first.clone(),
                    vec![fight.marks("wolf-1"), button],
                ),
                fight.play(
                    &format!("{mark}-{defense}-two-steps"),
                    mark_first.clone(),
                    vec![fight.marks("wolf-1"), begins, finishes],
                ),
            ]);
        }
    }
}

/// A mark adds its die to each beam of Eldritch Blast that hits: one at level 2, two at level 5.
/// 1 Force and 1 from the mark, each time.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_mark_adds_its_die_to_each_beam_of_eldritch_blast() {
    for mark in MARKS {
        for (levels, beams, hp) in [(1, 1, 9), (4, 2, 7)] {
            let fight = MarkFight { hit_points: 11, levels, ..MarkFight::new(mark, &[ELDRITCH_BLAST]) };
            let beam = [rolled(20, &[15]), rolled(10, &[1]), rolled(6, &[1])].concat();
            let mut expect = vec![wolf_hp_is(hp)];
            // Each beam has three rows: what it did, its attack roll and its own dice.
            expect.extend((0..beams).map(|beam| {
                let bonus = 4 + beams;
                let says = format!(
                    "Hit. D20 15; selected 15 + ({bonus}) = {}. Damage 2 (HP 2; temporary HP 0). Damage dice 1; \
                     rolled 1. {}",
                    15 + bonus,
                    mark_line(mark, 1)
                );
                json!({"subject": "receipt", "path": ["result", "result_card", "details", 3 * beam, "value"],
                       "equals": says})
            }));
            let aim = json!({"target":"wolf-1"});
            let blast = fight.blasts("eldritch_blast", "cantrip", "cast-spell", aim, J::Array(expect));
            let id = format!("{mark}-eldritch-blast-{beams}");
            all_pass(vec![fight.play(&id, vec![beam; beams].concat(), vec![fight.marks("wolf-1"), blast])]);
        }
    }
}

/// The marked wolf dies to `kill`, and on Neri's next turn the mark moves to the other wolf.
fn the_mark_moves_after(id: &str, fight: &MarkFight, dice: Vec<J>, kill: Vec<J>) -> JsonMap {
    let steps = [
        vec![fight.marks("wolf-1")],
        kill,
        vec![step("Now the other one.", vec![moves_the_mark()], json!([committed(0), is_marked("wolf-2")]))],
    ];
    fight.play(id, dice, steps.concat())
}

/// A mark moves after its wolf dies to the Attack button or to Eldritch Blast.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_mark_moves_after_its_casters_kill() {
    for mark in MARKS {
        let stab = bard_dagger_attack("resolve_combat_attack", "melee", false);
        let fight = MarkFight::new(mark, &[ELDRITCH_BLAST]);
        let dies = json!([wolf_hp_is(0)]);
        let blast =
            fight.blasts("eldritch_blast", "cantrip", "cast-spell", json!({"target":"wolf-1"}), dies.clone());
        let round = || step("I wait for my moment.", the_others_act(), json!([committed(2)]));
        all_pass(vec![
            the_mark_moves_after(
                &format!("{mark}-moves-after-attack-button"),
                &fight,
                [rolled(20, &[15]), rolled(4, &[1]), rolled(6, &[1])].concat(),
                vec![step("I stab it.", vec![stab], dies), round()],
            ),
            the_mark_moves_after(
                &format!("{mark}-moves-after-eldritch-blast"),
                &fight,
                [rolled(20, &[15]), rolled(10, &[1]), rolled(6, &[1])].concat(),
                vec![blast, round()],
            ),
        ]);
    }
}

/// A mark moves after someone else's hit, or an area spell, drops its wolf.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_mark_moves_after_a_companions_kill_or_an_area_spells() {
    let fight = MarkFight::new("hex", &[FIREBALL]);
    let bram_kills = vec![step(
        "Bram, now!",
        vec![ends_the_turn(), ends_the_turn(), bram_swings_at_wolf(), ends_the_turn()],
        json!([committed(2), wolf_hp_is(0)]),
    )];
    let a_round = [the_others_act(), vec![ends_the_turn()]].concat();
    let burns = fight.blasts(
        "fireball",
        "spell_slot_3",
        "cast-point",
        json!({"aim_point":[24,0,0]}),
        json!([wolf_hp_is(0)]),
    );
    all_pass(vec![
        the_mark_moves_after("mark-moves-after-companion", &fight, vec![d20(15), d6(1), d6(1)], bram_kills),
        the_mark_moves_after(
            "mark-moves-after-fireball",
            &fight,
            [rolled(6, &[1; 8]), rolled(20, &[1])].concat(),
            vec![
                step("I hold.", a_round, json!([committed(3)])),
                burns,
                step("I wait.", the_others_act(), json!([committed(2)])),
            ],
        ),
    ]);
}

/// A mark moves once its creature has dropped to 0 Hit Points, though it lives: Bram, marked by
/// Neri, falls to the wolf's Bite and lies dying when the mark goes to the other wolf.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_mark_moves_after_its_creature_drops_and_lives() {
    for mark in MARKS {
        let fight = MarkFight { hit_points: 11, bram_hit_points: Some(3), ..MarkFight::new(mark, &[]) };
        let bite = wolf_attacks(json!({"target": "bram"}));
        let falls = json!([
            committed(3),
            holds("bram", "hp", json!(0)),
            holds("bram", "is_alive", json!(true)),
            is_marked("bram")
        ]);
        all_pass(vec![fight.play(
            &format!("{mark}-moves-after-a-fall"),
            [rolled(20, &[15]), rolled(6, &[2])].concat(),
            vec![
                fight.marks("bram"),
                step(
                    "I wait.",
                    vec![ends_the_turn(), ends_the_turn(), ends_the_turn(), bite, ends_the_turn()],
                    falls,
                ),
                step(
                    "The other wolf, then.",
                    vec![moves_the_mark()],
                    json!([committed(0), is_marked("wolf-2")]),
                ),
            ],
        )]);
    }
}

/// A campaign saved by 0.4.2 in the turn its first action cast Hex. The end time it saved is text.
/// The campaign loads on these rules and plays on. That one Hex adds no die and ends with the turn, as
/// it does on 0.4.2; the next one adds its die and lasts.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_first_hex_saved_by_0_4_2_ends_with_its_turn_and_the_next_one_lasts() {
    let neri = NeriCast::new("hex", "cast-spell", "spell_slot_1", json!({"target":"wolf-1"}));
    let (bard, bard_state) = neri.caster(None);
    let hex = || {
        tool(
            "cast_spell",
            json!({"spell": "hex", "caster": "neri", "caster_state": "neri", "slot_resource": "spell_slot_1",
                   "target": "wolf-1", "rider_ability": "strength", "verbal_component_available": true,
                   "somatic_component_available": true, "material_component_available": true}),
        )
    };
    let up = |spell: J| holds("neri", "concentration_spell_id", spell);
    let ends = |source: &str, equals: J| json!({"subject":"state","path":[LASTING,"attack_rider_sources",source,"expires_tick"],"equals":equals});
    let rolls = [rolled(20, &[15, 5, 15]), rolled(4, &[1]), stab_of_a_dodger()].concat();
    let [update, resume] = takes_the_update();
    let scenario = json!({
        "id": "first-hex-saved-by-0-4-2", "covers": [],
        "description": "A 0.4.2 campaign takes the rules update in the turn its first action cast Hex.",
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}},
                          {"key": "state", "value": rift_state("shipped-0.4.2")}],
        "participants": [bard],
        "rolls": rolls,
        "steps": [
            step("I curse the wolf.", vec![
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
                hex(),
            ], json!([committed(2), ends("srd_cast:1", J::Null)])),
            update,
            resume,
            stabs_the_marked_wolf("I stab it.", vec![], 1, 8),
            step("I wait.", vec![
                ends_the_turn(), tool("take_dodge_action", json!({"actor":"wolf-1"})), ends_the_turn(),
            ], json!([committed(0), up(J::Null)])),
            stabs_the_marked_wolf("I curse it again and stab it.", vec![hex()], 2, 4),
            step("I wait again.", vec![
                ends_the_turn(), tool("take_dodge_action", json!({"actor":"wolf-1"})), ends_the_turn(),
            ], json!([committed(0), up(json!("hex")), marks_the_wolf("srd_cast:2")]))
        ]
    });
    let live = |_: &Path| BundledSources::from_repository_root(&repository());
    let result = play_updating("shipped-0.4.2", scenario, live, passes_startup_check);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// An attack saved half-way on 0.4.2, its hit made and Hex's die already rolled as 5, waits for
/// Neri's word on Divine Smite. After the update it finishes with that die and rolls no other:
/// 1 + 2 Dexterity and 5.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_attack_saved_half_way_by_0_4_2_keeps_the_marks_die() {
    let neri = NeriCast::new("hex", "cast-spell", "spell_slot_1", json!({"target":"wolf-1"}));
    let (mut bard, mut bard_state) = neri.caster(None);
    learns(&mut bard, &mut bard_state, DIVINE_SMITE);
    let hex = tool(
        "cast_spell",
        json!({"spell": "hex", "caster": "neri", "caster_state": "neri", "slot_resource": "spell_slot_1",
               "target": "wolf-1", "rider_ability": "strength", "verbal_component_available": true,
               "somatic_component_available": true, "material_component_available": true}),
    );
    let mut attack = bard_dagger_attack("begin_srd_character_attack", "melee", false);
    attack["arguments"]["request_after_hit_smite"] = json!(true);
    let finish = || tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"}));
    let rolls = [rolled(20, &[15, 5, 15]), rolled(6, &[5]), rolled(4, &[1])].concat();
    let [update, resume] = takes_the_update();
    let scenario = json!({
        "id": "half-way-attack-saved-by-0-4-2", "covers": [],
        "description": "A 0.4.2 campaign takes the rules update between a marked hit and its damage.",
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}},
                          {"key": "state", "value": rift_state("shipped-0.4.2")}],
        "participants": [bard],
        "rolls": rolls,
        "steps": [
            step("I circle the wolf, curse it and stab it.", vec![
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
                ends_the_turn(),
                ends_the_turn(),
                hex,
                attack,
                finish(),
            ], json!([
                committed(6),
                wolf_hp_is(11),
                {"subject":"state","path":[LASTING,"pending_srd_actions","action-1","rider_mark_components",0,"amount"],
                 "equals":5}
            ])),
            update,
            resume,
            step("No smite. Just the knife.", vec![finish()],
                 json!([committed(0), wolf_hp_is(3), detail_says(2, "Hex dice 5; 5 necrotic.".into())]))
        ]
    });
    let live = |_: &Path| BundledSources::from_repository_root(&repository());
    let result = play_updating("shipped-0.4.2", scenario, live, passes_startup_check);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// With nothing recorded about her hands or materials, True Strike swings the dagger in her
/// main hand, and the dagger is its material.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_true_strike_swings_the_dagger_in_her_hand() {
    NeriCast::new("true_strike", "cast-spell", "cantrip", json!({"target":"wolf-1"}))
        .wolf_at(5.0)
        .dice([rolled(20, &[15]), rolled(4, &[3])].concat())
        .passes("map-cast-true-strike", json!([]));
}

/// Her saved held items say the dagger is put away; that record wins over her weapon set,
/// so True Strike has nothing in hand to attack with.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_true_strike_follows_her_recorded_empty_hands() {
    NeriCast::new("true_strike", "cast-spell", "cantrip", json!({"target":"wolf-1"}))
        .wolf_at(5.0)
        .edit(|neri| neri["held_items"] = json!([]))
        .is_refused_by_the_rules("map-refuse-true-strike-sheathed");
}

/// A bard isn't proficient with a greataxe, so True Strike can't use it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_true_strike_refuses_a_weapon_she_is_not_proficient_with() {
    NeriCast::new("true_strike", "cast-spell", "cantrip", json!({"target":"wolf-1"}))
        .wolf_at(5.0)
        .edit(holds_a_greataxe)
        .is_refused_by_the_rules("map-refuse-true-strike-greataxe");
}

/// Neri holds a greataxe in both hands in place of her dagger.
fn holds_a_greataxe(neri: &mut J) {
    neri["weapon_sets"]["melee"]["main_hand"] = json!("greataxe");
    neri["weapon_sets"]["melee"]["off_hand"] = json!("greataxe");
    neri["inventory"].as_array_mut().unwrap().push(json!("greataxe"));
    neri["inventory_quantities"]["greataxe"] = json!(1);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_revivify_returns_the_fallen_ally() {
    NeriCast::new("revivify", "cast-spell", "spell_slot_3", json!({"target":"bram"}))
        .edit(carries_a_diamond)
        .with("bram", [5.0, 0.0, 0.0], bram_just_died())
        .passes(
            "map-cast-revivify",
            json!([
            {"subject":"state","path":[ENTITIES,"bram","is_alive"],"equals":true},
            {"subject":"state","path":[ENTITIES,"bram","hp"],"equals":1},
            card_row(4, "Material consumed", json!("diamond: 1; 0 remaining"))]),
        );
}

/// Without a diamond worth 300 GP, Revivify is refused and the slot is kept.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_revivify_is_refused_without_its_diamond() {
    NeriCast::new("revivify", "cast-spell", "spell_slot_3", json!({"target":"bram"}))
        .with("bram", [5.0, 0.0, 0.0], bram_just_died())
        .is_refused_by_the_rules("map-refuse-revivify-diamond");
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_shillelagh_empowers_the_held_staff() {
    NeriCast::new("shillelagh", "cast-self", "cantrip", json!({}))
        .edit(holds_a_quarterstaff)
        .passes("map-cast-shillelagh", json!([card_row(3, "Neri Vale", json!("shillelagh: active"))]));
}

/// Shillelagh needs a Club or Quarterstaff in hand; a dagger won't do.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_shillelagh_is_refused_without_a_staff() {
    NeriCast::new("shillelagh", "cast-self", "cantrip", json!({}))
        .edit(carries_mistletoe)
        .is_refused_by_the_rules("map-refuse-shillelagh-dagger");
}

/// The Sphere centres on Bram, the first creature chosen, and Neri stands inside it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_mass_cure_wounds_heals_the_chosen_creatures() {
    NeriCast::new("mass_cure_wounds", "cast-group", "spell_slot_5", json!({"targets":["bram","neri"]}))
        .edit(wounded)
        .with("bram", [10.0, 5.0, 0.0], bram_wounded())
        .dice(rolled(8, &[1, 1, 1, 1, 1]))
        .passes(
            "map-cast-mass-cure-wounds",
            json!([neri_hp_is(9),
            {"subject":"state","path":[ENTITIES,"bram","hp"],"equals":8},
            card_detail(0, json!([10, 5, 0]))]),
        );
}

/// The Sphere centres on Bram, the first creature chosen, and Oren stands 40 feet from him: "Oren
/// Reed is more than 30 ft from Bram Alder, the center of Mass Cure Wounds."
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_mass_cure_wounds_is_refused_for_a_creature_outside_its_sphere() {
    let (_, oren) = rift_member(2, "oren", Some("companion"));
    NeriCast::new("mass_cure_wounds", "cast-group", "spell_slot_5", json!({"targets":["bram","oren"]}))
        .with("bram", [10.0, 5.0, 0.0], bram_wounded())
        .with("oren", [50.0, 5.0, 0.0], oren)
        .is_refused_by_the_rules("map-cast-mass-cure-wounds-too-far");
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_fly_grants_flight_to_the_chosen_creatures() {
    NeriCast::new("fly", "cast-group", "spell_slot_3", json!({"targets":["neri"]}))
        .passes("map-cast-fly", json!([card_row(5, "Neri Vale", json!("Fly Speed 60 feet; can hover"))]));
}

/// The ground a saved Earthquake shakes is Difficult Terrain: 10 ft over it take 20 of Neri's 30.
/// No spell in SRD Lite lays such ground, so the campaign starts with it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_move_over_earthquake_ground_costs_double() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut scene =
        field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"), body("wolf-1", [30.0, 0.0, 0.0], "beast")]);
    scene["map"]["bounds"]["min"][2] = json!(-2);
    scene["map"]["layers"][0]["min_elevation"] = json!(-2);
    scene["geometry"] = json!([{"id": "ground", "map_id": "field", "active": true, "movement": "blocking",
        "visibility": "opaque", "occupies_cells": false,
        "volume": {"kind": "box", "min": [-60.0, -60.0, -1.0], "max": [60.0, 60.0, 0.0]},
        "metadata": {"ground": true, "plane": "material"},
        "destroyed": {"active": false, "movement": "passable", "visibility": "clear"}}]);
    scene["zones"] = json!([{"id": "environment:quake", "map_id": "field",
        "shape": {"kind": "box", "min": [-50.0, -50.0, -1.0], "max": [50.0, 50.0, 1.0]},
        "metadata": {"source_environment_id": "quake", "source_spell": "earthquake", "plane": "material",
                     "difficult": true, "ground_environment": true, "magical_effect": true}}]);
    let quake = json!({"id": "quake", "profile": "earthquake", "spell": "earthquake", "active": true,
        "expires_tick": 100, "plane": "material", "ground_id": "ground",
        "source_sha256": "17be018e35fb0282e55954f4b5ddb8fb3336e715278c1d31fd854fec8f00cd84"});
    let replies = vec![
        wolf(),
        tool(
            "start_combat_encounter_entities",
            json!({"first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                   "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene]}),
        ),
        tool("move_srd_scene_creature", json!({"actor_state": "neri", "destination": [0, 10, 0]})),
    ];
    let expect = json!([
        committed(2),
        {"subject": "state", "path": [ENTITIES, "neri", "movement_remaining"], "equals": 10.0}
    ]);
    let result = play(json!({
        "id": "earthquake-ground", "description": "The bard walks over shaken ground.", "covers": [],
        "initial_state": [
            {"key": "entities", "value": {"neri": bard_state}},
            {"key": "state", "value": {"lasting_tick": 0, "persistent_spell_areas": {"quake": quake}}}
        ],
        "participants": [bard], "rolls": rolled(20, &[15, 5]),
        "steps": [step("I step aside while the ground shakes.", replies, expect)]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Neri lifts herself and Bram from the map, and nobody has said whether either is willing:
/// party characters count as willing.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_fly_lifts_neri_and_her_companion() {
    NeriCast::new("fly", "cast-group", "spell_slot_4", json!({"targets":["neri","bram"]}))
        .with_bram([5.0, 0.0, 0.0])
        .passes(
            "map-cast-fly-party",
            json!([
                card_row(5, "Neri Vale", json!("Fly Speed 60 feet; can hover")),
                card_row(6, "Bram Alder", json!("Fly Speed 60 feet; can hover"))
            ]),
        );
}

/// The wolf isn't in Neri's party, so whether it is willing is the GM's call, and nobody has
/// made it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_fly_needs_the_gm_for_a_creature_outside_the_party() {
    NeriCast::new("fly", "cast-group", "spell_slot_3", json!({"targets":["wolf-1"]}))
        .wolf_at(5.0)
        .is_refused_by_the_rules("map-cast-fly-outsider");
}

/// The GM says Bram won't take Fly, and the cast is refused.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn fly_on_a_companion_who_refuses_is_refused() {
    let cast = NeriCast::new("fly", "cast-group", "spell_slot_3", json!({"targets":["bram"]}))
        .with_bram([5.0, 0.0, 0.0]);
    let refused = json!({"kind": "gm_turn", "message": "Neri offers Bram flight.", "replies": [
        tool("cast_spell", json!({"spell": "fly", "caster": "neri", "caster_state": "neri",
            "slot_resource": "spell_slot_3", "targets": ["bram"], "verbal_component_available": true,
            "somatic_component_available": true, "material_component_available": true,
            "material_item_ids": [], "all_targets_willing": false})),
        {"kind": "narration", "text": "Bram shakes his head."}
    ], "expect": [
        {"subject": "tool_results", "path": [0, "result", "status"], "equals": "rejected"},
        {"subject": "state", "path": [ENTITIES, "neri", "resources", "spell_slot_3"], "equals": 2}
    ]});
    let result = cast.play("gm-cast-fly-refused", refused);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A level 3 Fly takes one creature, not two.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_fly_is_refused_beyond_its_creature_count() {
    NeriCast::new("fly", "cast-group", "spell_slot_3", json!({"targets":["neri","wolf-1"]}))
        .is_refused("map-refuse-fly-two");
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_web_fills_the_chosen_point() {
    NeriCast::new("web", "cast-point", "spell_slot_2", json!({"aim_point":[30,0,0]})).wolf_at(30.0).passes(
        "map-cast-web",
        json!([
            neri_area("spell", json!("web")),
            neri_area("active", json!(true)),
            neri_area("volume", json!({"kind": "box", "min": [20, -10, 0], "max": [40, 10, 20]}))
        ]),
    );
}

/// A wolf that starts its turn in Web and fails its save is Restrained, and the saved condition
/// names no caster, because Web passes none. This Web has nothing to hang from, so it ends as
/// Neri's next turn starts: the wolf's conditions are read as it ends its own turn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_wolf_restrained_by_web_saves_no_made_up_caster() {
    let neri = NeriCast::new("web", "cast-point", "spell_slot_2", json!({"aim_point":[30,0,0]}))
        .wolf_at(30.0)
        .dice(rolled(20, &[1]));
    let source = |field: &str, equals: J| json!({"subject":"state","path":[LASTING,"timed_condition_sources","tc01",field],"equals":equals});
    let cast = neri.commits(json!([neri_area("active", json!(true))]));
    let turn = step(
        "I hold it there.",
        vec![tool("end_combat_turn", json!({})), tool("end_combat_turn", json!({}))],
        json!([
            {"subject": "tool_results", "path": [1, "result", "result", "context", "actor", "conditions"],
             "equals": ["restrained"]},
            holds("wolf-1", "conditions", json!([])),
            source("spell_id", json!("web")),
            source("source_caster_id", J::Null)
        ]),
    );
    let result = neri.play_steps("web-restrains-the-wolf", vec![cast, turn]);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_cloud_of_daggers_fills_the_chosen_point() {
    NeriCast::new("cloud_of_daggers", "cast-point", "spell_slot_2", json!({"aim_point":[30,0,0]}))
        .wolf_at(30.0)
        .dice(rolled(4, &[1, 2, 3, 4]))
        .passes(
            "map-cast-cloud-of-daggers",
            json!([
                wolf_hp_is(1),
                neri_area("spell", json!("cloud_of_daggers")),
                card_row(4, "Wolf", json!("Cloud of Daggers: 10 slashing"))
            ]),
        );
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_fog_cloud_fills_the_chosen_point() {
    NeriCast::new("fog_cloud", "cast-point", "spell_slot_1", json!({"aim_point":[30,0,0]}))
        .wolf_at(30.0)
        .passes(
            "map-cast-fog-cloud",
            json!([neri_area("spell", json!("fog_cloud")), neri_area("active", json!(true))]),
        );
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_vitriolic_sphere_bursts_at_the_chosen_point() {
    NeriCast::new("vitriolic_sphere", "cast-point", "spell_slot_4", json!({"aim_point":[40,0,0]}))
        .wolf_at(40.0)
        .dice([rolled(4, &[1; 10]), rolled(20, &[1])].concat())
        .passes(
            "map-cast-vitriolic-sphere",
            json!([wolf_hp_is(1), card_row(7, "Wolf", json!("Save failure; damage 10"))]),
        );
}

/// The 60-foot Sphere reaches the wolf and stops short of Neri; the wolf saves for half.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_freezing_sphere_bursts_at_the_chosen_point() {
    NeriCast::new("freezing_sphere", "cast-point", "spell_slot_6", json!({"aim_point":[55,55,0]}))
        .wolf_at(55.0)
        .dice([rolled(6, &[2; 10]), rolled(20, &[18])].concat())
        .passes(
            "map-cast-freezing-sphere",
            json!([wolf_hp_is(1), neri_hp_is(9), card_row(7, "Wolf", json!("Save success; damage 10"))]),
        );
}

/// Bram, the party fighter, unhurt.
/// Fireball centred on the wolf reaches Bram beside it: the wolf's body is no wall.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_fireball_on_a_creature_reaches_the_creature_beside_it() {
    NeriCast::new("fireball", "cast-point", "spell_slot_3", json!({"aim_point":[30,0,0]}))
        .wolf_at(30.0)
        .with_bram([40.0, 5.0, 0.0])
        .dice([rolled(6, &[1; 8]), rolled(20, &[1, 1])].concat())
        .passes("map-cast-fireball-on-a-creature", json!([wolf_hp_is(3), bram_hp_is(4)]));
}

/// The wolf stands between Fireball's point and Bram, and the flames still reach him.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_fireball_spreads_past_a_creature_in_the_way() {
    NeriCast::new("fireball", "cast-point", "spell_slot_3", json!({"aim_point":[25,0,0]}))
        .wolf_at(33.0)
        .with_bram([41.0, 0.0, 0.0])
        .dice([rolled(6, &[1; 8]), rolled(20, &[1, 1])].concat())
        .passes("map-cast-fireball-past-a-creature", json!([wolf_hp_is(3), bram_hp_is(4)]));
}

/// A wall between Fireball's point and Bram keeps the flames off him.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_fireball_stops_at_a_wall() {
    NeriCast::new("fireball", "cast-point", "spell_slot_3", json!({"aim_point":[25,0,0]}))
        .wolf_at(15.0)
        .with_bram([40.0, 0.0, 0.0])
        .wall(yard_wall("wall-1", [34.0, -10.0, 0.0], [35.0, 10.0, 20.0]))
        .dice([rolled(6, &[1; 8]), rolled(20, &[1])].concat())
        .passes("map-cast-fireball-wall", json!([wolf_hp_is(3), bram_hp_is(12)]));
}

/// A wall hides part of Bram from Fireball's point: the flames still reach him, and the Half Cover
/// turns his 12 on the Dexterity save into a 14, so he takes half damage.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_fireball_partial_wall_gives_half_cover() {
    NeriCast::new("fireball", "cast-point", "spell_slot_3", json!({"aim_point":[25,0,0]}))
        .wolf_at(15.0)
        .with_bram([40.0, 0.0, 0.0])
        .wall(yard_wall("wall-1", [34.0, -10.0, 0.0], [35.0, 0.1, 20.0]))
        .dice([rolled(6, &[1; 8]), rolled(20, &[1, 10])].concat())
        .passes("map-cast-fireball-partial-wall", json!([wolf_hp_is(3), bram_hp_is(8)]));
}

/// The map's point is Sunburst's origin; the 60-foot Sphere stops short of Neri.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_sunburst_bursts_at_the_chosen_point() {
    NeriCast::new("sunburst", "cast-point", "spell_slot_8", json!({"aim_point":[55,55,0]}))
        .wolf_at(55.0)
        .dice([rolled(6, &[1; 12]), rolled(20, &[18])].concat())
        .passes(
            "map-cast-sunburst",
            json!([
                wolf_hp_is(5),
                neri_hp_is(9),
                card_row(7, "Wolf", json!("Save success; damage 6")),
                card_row(8, "Origin", json!("Point 55, 55, 0"))
            ]),
        );
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_flame_strike_falls_on_the_chosen_point() {
    NeriCast::new("flame_strike", "cast-point", "spell_slot_5", json!({"aim_point":[40,0,0]}))
        .wolf_at(40.0)
        .dice([rolled(6, &[1; 10]), rolled(20, &[1])].concat())
        .passes(
            "map-cast-flame-strike",
            json!([wolf_hp_is(1), card_row(9, "Wolf", json!("Save failure; damage 10"))]),
        );
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_ice_storm_falls_on_the_chosen_point() {
    NeriCast::new("ice_storm", "cast-point", "spell_slot_4", json!({"aim_point":[40,0,0]}))
        .wolf_at(40.0)
        .dice([rolled(10, &[1, 1]), rolled(6, &[1; 4]), rolled(20, &[1])].concat())
        .passes(
            "map-cast-ice-storm",
            json!([wolf_hp_is(5), card_row(9, "Wolf", json!("Save failure; damage 6"))]),
        );
}

/// A Flame Strike point beyond its 60-foot range is refused.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_flame_strike_is_refused_beyond_its_range() {
    NeriCast::new("flame_strike", "cast-point", "spell_slot_5", json!({"aim_point":[-55,-55,0]}))
        .wolf_at(40.0)
        .is_refused_by_the_rules("map-refuse-flame-strike-range");
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_lightning_bolt_runs_along_the_chosen_direction() {
    NeriCast::new("lightning_bolt", "cast-direction", "spell_slot_3", json!({"orientation":[1,0]}))
        .wolf_at(30.0)
        .dice([rolled(6, &[1; 8]), rolled(20, &[1])].concat())
        .passes(
            "map-cast-lightning-bolt",
            json!([wolf_hp_is(3), card_row(7, "Wolf", json!("Save failure; damage 8"))]),
        );
}

/// Four ways to turn an area that aren't along the map's grid, each with the wolf in its path.
type Turn = (&'static str, fn(&mut J), [i64; 3]);
const TURNS: [Turn; 4] = [
    ("slantwise", |scene| scene["entities"][1]["position"] = json!([10, 5, 0]), [2, 1, 0]),
    ("steep", |scene| scene["entities"][1]["position"] = json!([5, 10, 0]), [1, 2, 0]),
    ("corner", |scene| scene["entities"][1]["position"] = json!([10, 10, 0]), [1, 1, 0]),
    ("back", |scene| scene["entities"][1]["position"] = json!([-10, -5, 0]), [-2, -1, 0]),
];

/// An area that starts at its caster leaves her out, whichever way she turns it: only the wolf is hit,
/// and only the wolf rolls a save. The wolf makes its save.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_area_that_starts_at_its_caster_leaves_her_out() {
    let hp = rift_member(0, "neri", None).1["hp"].clone();
    let spells: [(&str, &str, Vec<J>, i64); 5] = [
        ("thunderwave", "spell_slot_1", rolled(8, &[1, 2]), 10),
        ("burning_hands", "spell_slot_1", rolled(6, &[1; 3]), 10),
        ("lightning_bolt", "spell_slot_3", rolled(6, &[1; 8]), 7),
        ("fear", "spell_slot_3", vec![], 11),
        ("cone_of_cold", "spell_slot_5", rolled(8, &[1; 8]), 7),
    ];
    for (spell, slot, damage, left) in spells {
        for (turn, stage, [x, y, _]) in TURNS {
            NeriCast::new(spell, "cast-direction", slot, json!({"orientation": [x, y]}))
                .stage(stage)
                .dice([damage.clone(), rolled(20, &[19])].concat())
                .passes(
                    &format!("caster-left-out-{spell}-{turn}"),
                    json!([wolf_hp_is(left), holds("neri", "hp", hp.clone())]),
                );
        }
    }
}

/// So does Dragon's Breath, which Neri casts on herself and breathes the same turn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn dragons_breath_leaves_out_the_one_who_breathes_it() {
    let hp = rift_member(0, "neri", None).1["hp"].clone();
    for (turn, stage, direction) in TURNS {
        let calls = vec![
            tool(
                "begin_srd_spell_action",
                json!({"spell": "dragons_breath", "caster": "neri", "caster_state": "neri", "target": "neri",
                    "slot_resource": "spell_slot_2", "selected_damage_type": "fire",
                    "verbal_component_available": true, "somatic_component_available": true,
                    "material_component_available": true}),
            ),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
            tool("use_srd_dragon_breath", json!({"breather_state": "neri", "breath_direction": direction})),
        ];
        let result = NeriCast::new("dragons_breath", "", "spell_slot_2", json!({}))
            .stage(stage)
            .dice([rolled(6, &[1; 3]), rolled(20, &[19])].concat())
            .play_steps(
                &format!("caster-left-out-dragons-breath-{turn}"),
                vec![step(
                    "I breathe fire at the wolf.",
                    calls,
                    json!([committed(1), committed(2), wolf_hp_is(10), holds("neri", "hp", hp.clone())]),
                )],
            );
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// So does the breath of a dragon Neri summons beside the wolf, on the dragon's own turn. The wolf makes
/// its save: half of 4.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_summoned_dragons_breath_leaves_the_dragon_out() {
    for (turn, stage, direction) in TURNS {
        let calls = vec![
            tool(
                "begin_srd_spell_action",
                json!({"spell": "summon_dragon", "caster": "neri", "caster_state": "neri",
                    "slot_resource": "spell_slot_5", "selected_damage_type": "fire", "summon_id": "dragon-1",
                    "created_actor_placement": "In the open.", "created_actor_position": [0, 30, 0],
                    "created_actor_height": 8, "created_actor_distance": 30,
                    "created_actor_space_unoccupied": true, "created_actor_space_visible": true,
                    "created_actor_clear_path": true, "verbal_component_available": true,
                    "somatic_component_available": true, "material_component_available": true}),
            ),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
            tool(
                "command_srd_summoned_creature",
                json!({"caster_state": "neri", "summon_state": "dragon-1", "command": "attack"}),
            ),
            tool("end_combat_turn", json!({})),
            tool("resolve_srd_summon_breath", json!({"breath_direction": direction})),
            ends_the_fight(),
        ];
        let mut neri = NeriCast::new("summon_dragon", "", "spell_slot_5", json!({}))
            .edit(|neri| carries_material(neri, "engraved_dragon", "summon_dragon.1", 50000))
            .stage(|scene| {
                scene["zones"] = json!([{"id": "daylight", "map_id": "field",
                    "shape": {"kind": "box", "min": [-60, -60, 0], "max": [60, 60, 20]},
                    "metadata": {"plane": "material", "lighting": "bright"}}]);
            })
            .dice([rolled(6, &[1, 3]), rolled(20, &[19])].concat());
        let mut beside_neri = json!({"entities": [{}, {}]});
        stage(&mut beside_neri);
        let at = &beside_neri["entities"][1]["position"];
        neri.wolf_at = [at[0].as_f64().unwrap(), at[1].as_f64().unwrap() + 30.0, 0.0];
        let result = neri.play_steps(
            &format!("caster-left-out-summoned-dragon-{turn}"),
            vec![step(
                "I call a dragon, and it breathes fire at the wolf.",
                calls,
                json!([
                    committed(1),
                    committed(2),
                    committed(3),
                    committed(4),
                    wolf_hp_is(9),
                    holds("dragon-1", "hp", json!(50))
                ]),
            )],
        );
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// Fear's range is Self and it lands on others: the wolf and Bram, both in the Cone, are Frightened. The
/// caster it starts from isn't.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_self_range_cone_catches_the_others_in_it() {
    let cone = json!({"orientation": [1, 0]});
    let fear =
        NeriCast { spell: "fear", ..NeriCast::new("fireball", "cast-direction", "spell_slot_3", cone) };
    fear.with_bram([15.0, 0.0, 0.0]).dice(rolled(20, &[1, 1])).passes(
        "a-self-range-cone",
        json!([{"subject": "state", "path": [ENTITIES, "wolf-1", "conditions"], "equals": ["frightened"]},
               {"subject": "state", "path": [ENTITIES, "bram", "conditions"], "equals": ["frightened"]},
               {"subject": "state", "path": [ENTITIES, "neri", "conditions"], "equals": []}]),
    );
}

/// Every ray at the one chosen creature, each its own attack roll: the second misses.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn map_scorching_ray_fires_every_ray_at_the_chosen_creature() {
    NeriCast::new("scorching_ray", "cast-spell", "spell_slot_2", json!({"target":"wolf-1"}))
        .wolf_at(30.0)
        .dice(
            [rolled(20, &[15]), rolled(6, &[3, 3]), rolled(20, &[2]), rolled(20, &[15]), rolled(6, &[2, 2])]
                .concat(),
        )
        .passes(
            "map-cast-scorching-ray",
            json!([
                wolf_hp_is(1),
                card_row(4, "Wolf", json!("Hit; damage 6")),
                card_row(5, "Wolf", json!("Miss; damage 0")),
                card_row(6, "Wolf", json!("Hit; damage 4"))
            ]),
        );
}

/// Three rays at a wolf that can't see Neri: each rolls two d20s and keeps the higher.
fn rays_with_advantage() -> Vec<J> {
    [rolled(20, &[3, 15]), rolled(6, &[3, 3]), rolled(20, &[2, 4]), rolled(20, &[15, 3]), rolled(6, &[2, 2])]
        .concat()
}

/// Neri stands in the dark, beside a hostile wolf in the light. It can't see her, so her rays have
/// Advantage, and being beside it gives them no Disadvantage.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn rays_from_the_dark_have_advantage_beside_an_enemy() {
    NeriCast::new("scorching_ray", "cast-spell", "spell_slot_2", json!({"target":"wolf-1"}))
        .wolf_at(5.0)
        .stage(|scene| {
            scene["entities"][0]["metadata"]["lighting"] = json!("darkness");
            scene["entities"][1]["metadata"]["enemy_of"] = json!(["neri"]);
        })
        .dice(rays_with_advantage())
        .passes(
            "map-cast-rays-from-the-dark",
            json!([
                wolf_hp_is(1),
                card_row(4, "Wolf", json!("Hit; damage 6")),
                card_row(5, "Wolf", json!("Miss; damage 0")),
                card_row(6, "Wolf", json!("Hit; damage 4"))
            ]),
        );
}

/// Before any fight, Neri casts `cast` at the wolf five feet away, which can't see her.
fn casts_unseen(id: &str, cast: &NeriCast, aim: J, dice: Vec<J>, wolf_hp: i64) {
    let (bard, bard_state) = cast.caster(None);
    let mut call = json!({"spell": cast.spell, "caster": "neri", "caster_state": "neri", "slot_resource": cast.slot,
        "verbal_component_available": true, "somatic_component_available": true, "enemy_within_5_feet": true,
        "close_enemy_can_see_caster": false, "close_enemy_incapacitated": false});
    call.as_object_mut().unwrap().extend(aim.as_object().unwrap().clone());
    let result = play(json!({
        "id": id, "description": "A bard casts at a wolf that can't see her.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": dice,
        "steps": [step("I cast at the wolf from the dark.",
                       vec![wolf(), tool("cast_spell_outside_combat", call)],
                       json!([committed(1), wolf_hp_is(wolf_hp)]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Outside a fight the GM says who sees whom, for each target of the rays.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn rays_at_a_creature_that_cannot_see_the_caster_have_advantage() {
    casts_unseen(
        "unseen-caster-rays",
        &NeriCast::new("scorching_ray", "cast-spell", "spell_slot_2", json!({})),
        json!({"attack_targets": ["wolf-1", "wolf-1", "wolf-1"], "attack_targets_within_5_feet": ["wolf-1"],
               "attack_targets_unable_to_see_caster": ["wolf-1"], "caster_unseen_attack_targets": [],
               "targets_max_distance": 5, "all_attack_targets_have_clear_path": true}),
        rays_with_advantage(),
        1,
    );
}

/// The same for a spell with one target.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_bolt_at_a_creature_that_cannot_see_the_caster_has_advantage() {
    casts_unseen(
        "unseen-caster-bolt",
        &NeriCast::new("fire_bolt", "cast-spell", "cantrip", json!({})),
        json!({"target": "wolf-1", "target_distance": 5, "caster_can_see_target": true,
               "target_can_see_caster": false}),
        [rolled(20, &[3, 15]), rolled(10, &[4])].concat(),
        7,
    );
}

/// Neri's first ray, whose d20 shows `face`, hits the mage behind `walls`, who answers with Shield.
/// The mage has let a first turn pass, or (`before_a_turn`) hasn't had one in any fight yet.
/// The mage's AC is 13, and Shield and the cover both raise it: the ray misses, and so do the other two.
fn a_ray_meets_shield_behind(id: &str, walls: &[J], face: i64, before_a_turn: bool) {
    let (bard, bard_state) =
        NeriCast::new("scorching_ray", "cast-spell", "spell_slot_2", json!({})).caster(Some("companion"));
    let (mut mage, mage_state) =
        NeriCast::new("shield", "cast-self", "spell_slot_1", json!({})).caster(Some("companion"));
    mage["id"] = json!("mage");
    let hp = mage_state["hp"].clone();
    let mut scene =
        field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"), body("mage", [30.0, 0.0, 0.0], "humanoid")]);
    scene["geometry"] = json!(walls);
    let neri_rolls = if before_a_turn { 15 } else { 5 };
    let completes = || tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"}));
    let result = play(json!({
        "id": id, "description": "A mage behind cover answers a ray with Shield.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "mage": mage_state}}],
        "participants": [bard, mage], "rolls": rolled(20, &[neri_rolls, 20 - neri_rolls, face, 2, 2]),
        "steps": [step("I loose three rays at the mage.", [vec![
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "mage", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene]}))],
            if before_a_turn { vec![] } else { vec![ends_the_turn()] }, vec![
            tool("begin_srd_spell_action", json!({
                "spell": "scorching_ray", "caster": "neri", "caster_state": "neri",
                "slot_resource": "spell_slot_2", "attack_targets": ["mage", "mage", "mage"],
                "verbal_component_available": true, "somatic_component_available": true})),
            completes(),
            tool("cast_srd_reaction_spell", json!({
                "spell": "shield", "caster": "mage", "caster_state": "mage", "slot_resource": "spell_slot_1",
                "reaction_trigger_id": "action-1", "verbal_component_available": true,
                "somatic_component_available": true})),
            completes(),
            ends_the_fight(),
        ]].concat(), json!([
            committed(2), committed(3), committed(4), committed(if before_a_turn { 1 } else { 5 }),
            {"subject": "state", "path": [LASTING, "pending_srd_actions"], "equals": {}},
            {"subject": "state", "path": [ENTITIES, "mage", "resources", "spell_slot_1"], "equals": 1},
            {"subject": "state", "path": [ENTITIES, "mage", "hp"], "equals": hp}
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Half Cover's +2 counts with Shield's +5: AC 20, and the ray's total is 19.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn half_cover_and_shield_both_stop_a_ray() {
    a_ray_meets_shield_behind(
        "ray-shield-half-cover",
        &[yard_wall("wall-1", [14.0, -10.0, 0.0], [15.0, 0.06, 20.0])],
        14,
        false,
    );
}

/// Three-Quarters Cover's +5 counts with Shield's +5: AC 23, and the ray's total is 21.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn three_quarters_cover_and_shield_both_stop_a_ray() {
    a_ray_meets_shield_behind(
        "ray-shield-three-quarters-cover",
        &[
            yard_wall("wall-1", [14.0, -10.0, 0.0], [15.0, 0.06, 20.0]),
            yard_wall("wall-2", [16.0, -10.0, 0.0], [17.0, 10.0, 2.0]),
        ],
        16,
        false,
    );
}

/// The mage has never been in a fight and Neri goes first: the mage's Reaction is there to answer.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn shield_answers_before_the_mages_first_turn() {
    a_ray_meets_shield_behind("ray-shield-before-a-turn", &[], 10, true);
}

/// Neri's dagger hits the wolf and she smites it: 1 + 2 Dexterity from the dagger, 3 + 4 from the smite.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_divine_smite_adds_its_dice_to_the_hit() {
    let neri = NeriCast::new("hex", "cast-spell", "spell_slot_1", json!({"target":"wolf-1"}));
    let (mut bard, mut bard_state) = neri.caster(None);
    learns(&mut bard, &mut bard_state, DIVINE_SMITE);
    let slots = bard_state["resources"]["spell_slot_1"].as_i64().unwrap();
    let mut attack = bard_dagger_attack("begin_srd_character_attack", "melee", false);
    attack["arguments"]["request_after_hit_smite"] = json!(true);
    let finish = |action: &str| tool("complete_srd_pending_action", json!({"pending_action_id": action}));
    let rolls = [rolled(20, &[15, 5, 15]), rolled(8, &[3, 4]), rolled(4, &[1])].concat();
    let result = play(json!({
        "id": "divine-smite-on-a-hit", "description": "A hit is answered with Divine Smite.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": rolls,
        "steps": [step("I stab the wolf and smite it.", vec![
            wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
            attack,
            finish("action-1"),
            tool("begin_srd_after_hit_smite", json!({
                "spell": "divine_smite", "caster": "neri", "caster_state": "neri", "target": "wolf-1",
                "slot_resource": "spell_slot_1", "rider_pending_action_id": "action-1",
                "verbal_component_available": true})),
            finish("action-2"),
            finish("action-1"),
        ], json!([
            committed(4), committed(6), wolf_hp_is(1),
            {"subject": "state", "path": [ENTITIES, "neri", "resources", "spell_slot_1"], "equals": slots - 1}
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// An enemy who casts from their stat block. Their Constitution save is +1 and their spell save DC 14.
fn cult_mage() -> J {
    tool(
        "prepare_srd_creature",
        json!({"creature_id": "mage-1", "name": "Cult Mage", "source": "Authored stat block.",
               "armor_class": 12, "hit_points": 40, "speed": 30, "size_rank": 2,
               "initiative_modifier": 2, "creature_type": "humanoid",
               "strength_score": 10, "dexterity_score": 14, "constitution_score": 12,
               "intelligence_score": 16, "wisdom_score": 12, "charisma_score": 10,
               "strength_save": 0, "dexterity_save": 2, "constitution_save": 1,
               "intelligence_save": 3, "wisdom_save": 1, "charisma_save": 0,
               "spellcasting_ability": "intelligence", "spellcasting_modifier": 3,
               "spell_attack_bonus": 6, "spell_save_dc": 14,
               "spells": [{"spell": "scorching_ray", "uses_per_day": 3},
                          {"spell": "counterspell", "uses_per_day": 3}]}),
    )
}

/// Three rays are cast and answered with Counterspell: by Neri against the Cult Mage (`neri_counters`), or
/// by the Cult Mage against Neri. The caster of the rays makes one Constitution save, whose d20 shows
/// `face`. A failed one loses the rays; a made one looses them, and the first hits for 3 + 3. Either way
/// the Counterspell is paid for once, and the card shows its one save in one row.
fn counterspell_answers_rays(id: &str, neri_counters: bool, face: i64, saved: bool) {
    let (spell, slot) =
        if neri_counters { ("counterspell", "spell_slot_3") } else { ("scorching_ray", "spell_slot_2") };
    let (bard, bard_state) = NeriCast::new(spell, "cast-spell", slot, json!({})).caster(None);
    let neri_hp = bard_state["hp"].as_i64().unwrap();
    let (first, second) = if neri_counters { ("mage-1", "neri") } else { ("neri", "mage-1") };
    // A character names the slot they spend; a creature's uses are in its stat block.
    let cast = |tool_name: &str, by: &str, mut call: J| {
        call["caster_state"] = json!(by);
        call["somatic_component_available"] = json!(true);
        if by == "neri" {
            call["caster"] = json!("neri");
            call["slot_resource"] = json!(slot);
        }
        tool(tool_name, call)
    };
    let completes = || tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"}));
    let scene =
        field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"), body("mage-1", [30.0, 0.0, 0.0], "humanoid")]);
    let mut replies = vec![
        cult_mage(),
        tool(
            "start_combat_encounter_entities",
            json!({
            "first_actor": first, "second_actor": second, "first_surprised": false,
            "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene]}),
        ),
        cast(
            "begin_srd_spell_action",
            first,
            json!({
            "spell": "scorching_ray", "attack_targets": [second, second, second],
            "verbal_component_available": true}),
        ),
        cast(
            "cast_srd_reaction_spell",
            second,
            json!({
            "spell": "counterspell", "reaction_trigger_id": "action-1"}),
        ),
        completes(),
    ];
    let mut rolls = rolled(20, &[15, 5, face]);
    if saved {
        // The first ray's hit waits for an answer before its damage.
        replies.push(completes());
        rolls.extend([rolled(20, &[15]), rolled(6, &[3, 3]), rolled(20, &[2, 2])].concat());
    }
    if neri_counters {
        // The Cult Mage's turn can't be left open for the player.
        replies.push(ends_the_fight());
    }
    let hurt = if saved { 6 } else { 0 };
    let slot_left = if neri_counters || saved { 1 } else { 2 };
    let save = format!(
        "Constitution save {}; roll {face}; total {}; DC 14.",
        if saved { "success" } else { "failure" },
        face + 1
    );
    let paid = if neri_counters {
        vec![
            ("Caster", json!("Neri Vale")),
            ("Spell slots spent", json!(1)),
            ("Slot level", json!(3)),
            ("Slots remaining", json!(1)),
            ("Cult Mage", json!(save)),
        ]
    } else {
        vec![
            ("Caster", json!("Cult Mage")),
            ("Spell level", json!(3)),
            ("Uses spent", json!(1)),
            ("Uses remaining", json!(2)),
            ("Neri Vale", json!(save)),
        ]
    };
    let rows: Vec<J> = paid
        .into_iter()
        .map(|(label, value)| json!({"label": label, "value": value, "emphasis": false}))
        .collect();
    let mut expect: Vec<J> = (1..replies.len()).map(committed).collect();
    expect.extend([
        json!({"subject": "state", "path": [LASTING, "pending_srd_actions"], "equals": {}}),
        json!({"subject": "state", "path": [ENTITIES, "neri", "resources", slot], "equals": slot_left}),
        json!({"subject": "tool_results",
               "path": [3, "result", "current_entities", second, "reaction_available"], "equals": false}),
        holds("neri", "hp", json!(if neri_counters { neri_hp - hurt } else { neri_hp })),
        holds("mage-1", "hp", json!(if neri_counters { 40 } else { 40 - hurt })),
        // A daily use isn't a slot: the Cult Mage's is spent on the lost rays too.
        json!({"subject": "state", "path": [ENTITIES, "mage-1", "spell_uses_remaining"],
               "equals": if neri_counters { json!({"scorching_ray": 2, "counterspell": 3}) }
                         else { json!({"scorching_ray": 3, "counterspell": 2}) }}),
        json!({"subject": "tool_results", "path": [3, "result", "result", "result_card", "summary"],
               "equals": rows}),
        json!({"subject": "tool_results", "path": [3, "result", "result", "result_card", "details"],
               "equals": []}),
    ]);
    if !neri_counters {
        // Neri's action is gone, whether the rays fly or not.
        expect.push(holds("neri", "action", json!(0)));
    }
    let result = play(json!({
        "id": id, "description": "A cast is answered with Counterspell.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": rolls,
        "steps": [step("I watch the mage's hands.", replies, J::Array(expect))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The player's Counterspell, and the Cult Mage fails the save: no ray flies.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_players_counterspell_stops_a_spell() {
    counterspell_answers_rays("counterspell-player-stops", true, 2, false);
}

/// The Cult Mage makes the save against the player's Counterspell: the rays fly.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_spell_goes_on_through_a_players_counterspell() {
    counterspell_answers_rays("counterspell-player-resisted", true, 18, true);
}

/// The Cult Mage's Counterspell, and Neri fails the save: no ray flies, and Neri keeps the slot.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_enemys_counterspell_stops_a_spell() {
    counterspell_answers_rays("counterspell-enemy-stops", false, 2, false);
}

/// Neri makes the save against the Cult Mage's Counterspell: the rays fly and spend the slot.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_spell_goes_on_through_an_enemys_counterspell() {
    counterspell_answers_rays("counterspell-enemy-resisted", false, 18, true);
}

/// Bram strikes the wolf as it leaves him.
fn bram_strikes_as_it_leaves() -> Vec<J> {
    let mut replies = vec![answers_the_leaving_wolf("bram", true, json!({"weapon": "greatsword"}))];
    replies.extend(strikes_and_the_wolf_goes_on());
    replies
}

/// In Bram's first fight the wolf goes first and walks away from him twice: he strikes it once
/// (4 + 4 + 3 Strength), and has no Reaction for the second time. After his own turn he has it back,
/// and misses as the wolf leaves again, which still costs it his 3 Strength (Graze). A companion's
/// turn comes within the Game Master's reply; the player's character waits for the player.
fn bram_has_one_reaction_a_round(id: &str, role: &str) {
    let (bram, state) = ready_member("the-cartographers-wake", 1, "bram", Some(role));
    assert!(state.get("reaction_available").is_none(), "a new character");
    let first = [
        vec![
            sturdy_wolf(),
            tool(
                "start_combat_encounter_entities",
                json!({
                "first_actor": "bram", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("bram", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [5.0, 0.0, 0.0], "beast")])]}),
            ),
            hostile("bram", "wolf-1"),
            wolf_moves_to(12.0),
        ],
        bram_strikes_as_it_leaves(),
        vec![wolf_moves_to(5.0), wolf_moves_to(12.0), wolf_moves_to(5.0), ends_the_turn()],
    ]
    .concat();
    let second =
        [vec![ends_the_turn(), wolf_moves_to(12.0)], bram_strikes_as_it_leaves(), vec![ends_the_fight()]]
            .concat();
    let strikes_once = [
        committed(5),
        committed(6),
        committed(7),
        committed(8),
        committed(9),
        committed(10),
        // A companion's second strike comes in the same step.
        wolf_hp(if role == "companion" { 26 } else { 29 }),
        holds("bram", "reaction_available", json!(true)),
    ];
    let steps = if role == "companion" {
        let again = (12..17).map(committed);
        vec![step(
            "I hold my ground.",
            [first, second].concat(),
            strikes_once.into_iter().chain(again).collect(),
        )]
    } else {
        let again = [committed(1), committed(2), committed(3), committed(4), wolf_hp(26)];
        vec![
            step("I hold my ground.", first, J::Array(strikes_once.to_vec())),
            step("I let it come.", second, J::Array(again.to_vec())),
        ]
    };
    let result = play(json!({
        "id": id, "description": "Bram strikes a wolf that leaves him, once a round.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [bram],
        "rolls": [d20(5), d20(15), d20(15), d6(4), d6(4), d20(2)],
        "steps": steps
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_companion_strikes_before_their_first_turn_and_once_a_round() {
    bram_has_one_reaction_a_round("reaction-companion", "companion");
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_players_character_strikes_before_their_first_turn_and_once_a_round() {
    bram_has_one_reaction_a_round("reaction-player", "player_character");
}

/// Every rule that takes a creature's Reaction asks only whether it is there: any Reaction the rules
/// have works for whoever holds one.
#[test]
fn every_rule_that_takes_a_reaction_asks_whether_it_is_there() {
    /// Whether an effect at any depth of `value` spends the acting creature's own Reaction.
    fn takes_it(value: &J) -> bool {
        match value {
            J::Object(map) => {
                map.get("set").is_some_and(|set| {
                    set["value"] == json!(false) && set["field"] == json!("actor_state.reaction_available")
                }) || map.values().any(takes_it)
            }
            J::Array(items) => items.iter().any(takes_it),
            _ => false,
        }
    }
    let text = std::fs::read_to_string(repository().join("rulesets/srd-lite/runtime/ruleset.yaml")).unwrap();
    let rules = sylvia_base::yaml::safe_load(&text).unwrap().to_json().unwrap();
    let taking: Vec<(&String, &J)> =
        rules["tools"].as_object().unwrap().iter().filter(|(_, rule)| takes_it(rule)).collect();
    assert!(!taking.is_empty());
    for (name, rule) in taking {
        let asks = [&rule["pre_conditions"], &rule["effects"]].into_iter().any(|steps| {
            steps.as_array().is_some_and(|steps| {
                steps.iter().any(|step| {
                    [&step["condition"], &step["require"]["condition"]].into_iter().any(|condition| {
                        condition.as_str().is_some_and(|text| text.contains(".reaction_available == true"))
                    })
                })
            })
        });
        assert!(asks, "{name}");
    }
}

/// However a fight starts, the player's character, a companion and an enemy each have their Reaction
/// before anyone has had a turn, so every Reaction the rules have is theirs to take.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn everyone_in_a_new_fight_has_their_reaction() {
    let (pip, pip_state) = ready_member("the-cartographers-wake", 0, "pip", Some("player_character"));
    let (bram, bram_state) = ready_member("the-cartographers-wake", 1, "bram", Some("companion"));
    assert!([&pip_state, &bram_state].iter().all(|state| state.get("reaction_available").is_none()));
    let scene = || {
        field(vec![
            body("pip", [0.0, 0.0, 0.0], "humanoid"),
            body("bram", [10.0, 0.0, 0.0], "humanoid"),
            body("wolf-1", [30.0, 0.0, 0.0], "beast"),
        ])
    };
    let two = |other: &str| {
        tool(
            "start_combat_encounter_entities",
            json!({"first_actor": "pip", "second_actor": other, "first_surprised": false,
                   "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene()]}),
        )
    };
    let group = tool(
        "start_group_combat_encounter",
        json!({"combatants": ["pip", "bram", "wolf-1"], "combat_scenes": [scene()]}),
    );
    for (id, start, rolls, there) in [
        ("reaction-group", group, vec![d20(18), d20(10), d20(2)], vec!["pip", "bram", "wolf-1"]),
        ("reaction-enemy", two("wolf-1"), vec![d20(15), d20(5)], vec!["pip", "wolf-1"]),
        ("reaction-duel", two("bram"), vec![d20(15), d20(5)], vec!["pip", "bram"]),
    ] {
        let mut expected = vec![committed(0), committed(1)];
        expected.extend(there.into_iter().map(|actor| holds(actor, "reaction_available", json!(true))));
        let result = play(json!({
            "id": id, "description": "A fight starts and nobody has had a turn.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"pip": pip_state, "bram": bram_state}}],
            "participants": [pip, bram], "rolls": rolls,
            "steps": [step("I draw my blade.", vec![sturdy_wolf(), start], J::Array(expected))]
        }));
        assert!(passed(&result), "{id}: {}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// `reactor`'s choice as the wolf leaves them; `extra` adds the weapon and any numbers.
fn answers_the_leaving_wolf(reactor: &str, strikes: bool, extra: J) -> J {
    let mut arguments = json!({"reactor_state": reactor, "actor_can_see_target": true,
        "target_can_see_actor": true, "take_reaction": strikes});
    arguments.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    tool("prepare_srd_coordinate_opportunity", arguments)
}

/// The prepared strike, then the wolf goes on its way.
fn strikes_and_the_wolf_goes_on() -> [J; 2] {
    [
        tool(
            "resolve_opportunity_attack",
            json!({"target_is_charmer": false, "fear_source_in_sight": false, "advantage": false,
                   "disadvantage": false}),
        ),
        tool("complete_srd_coordinate_movement", json!({"continue_movement": true})),
    ]
}

/// The wolf stands 5 ft from Neri as she casts Shillelagh on her quarterstaff and ends her turn.
fn beside_the_wolf_with_shillelagh(id: &str, dice: Vec<J>, then: Vec<J>, expect: J) {
    let neri = NeriCast::new("shillelagh", "cast-self", "cantrip", json!({}))
        .edit(holds_a_quarterstaff)
        .wolf_at(5.0)
        .dice(dice);
    let replies = [vec![hostile("neri", "wolf-1"), ends_the_turn(), wolf_moves_to(30.0)], then].concat();
    let steps = vec![neri.commits(json!([])), step("I keep my guard up.", replies, expect)];
    let result = neri.play_steps(id, steps);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Shillelagh's staff strikes a creature that walks away with Neri's Wisdom and a d8: 9 + 1 + 2
/// meets AC 12, where her Strength (-1) would miss, and deals 5 + 1.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_shillelagh_staff_strikes_a_creature_that_leaves() {
    beside_the_wolf_with_shillelagh(
        "reaction-shillelagh",
        [rolled(20, &[9]), rolled(8, &[5])].concat(),
        [
            vec![answers_the_leaving_wolf("neri", true, json!({"weapon": "quarterstaff"}))],
            strikes_and_the_wolf_goes_on().to_vec(),
            vec![ends_the_turn(), ends_the_fight()],
        ]
        .concat(),
        json!([committed(3), committed(4), committed(5), committed(6), wolf_hp_is(5)]),
    );
}

/// Neri chooses to strike, then lets the wolf go: her Reaction is still hers, the wolf finishes its
/// move and its turn ends.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_chosen_reaction_can_be_let_go_before_the_roll() {
    beside_the_wolf_with_shillelagh(
        "reaction-let-go",
        vec![],
        vec![
            answers_the_leaving_wolf("neri", true, json!({"weapon": "quarterstaff"})),
            answers_the_leaving_wolf("neri", false, json!({})),
            tool("complete_srd_coordinate_movement", json!({"continue_movement": true})),
            tool("end_combat_turn", json!({})),
        ],
        json!([
            committed(3),
            committed(4),
            committed(5),
            committed(6),
            wolf_hp_is(11),
            holds("neri", "reaction_available", json!(true)),
            {"subject": "state", "path": [LASTING, "pending_srd_movement"], "equals": null}
        ]),
    );
}

/// Neri chooses to strike with her fist, then with her staff before the roll: the staff strikes,
/// with Shillelagh's Wisdom and d8 (5 + 1; a fist deals 1 - 1).
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_chosen_reaction_can_change_weapon_before_the_roll() {
    beside_the_wolf_with_shillelagh(
        "reaction-other-weapon",
        [rolled(20, &[9]), rolled(8, &[5])].concat(),
        [
            vec![
                answers_the_leaving_wolf("neri", true, json!({"weapon": "unarmed_strike"})),
                answers_the_leaving_wolf("neri", true, json!({"weapon": "quarterstaff"})),
            ],
            strikes_and_the_wolf_goes_on().to_vec(),
            vec![ends_the_turn(), ends_the_fight()],
        ]
        .concat(),
        json!([committed(3), committed(4), committed(5), committed(6), committed(7), wolf_hp_is(5)]),
    );
}

/// Neri calls her steed in the middle of a fight: it stands after her in the turn order and has its
/// Reaction before its first turn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_called_into_a_fight_has_its_reaction() {
    let neri = NeriCast::new("find_steed", "cast-spell", "spell_slot_2", json!({}));
    let calls = tool(
        "begin_srd_spell_action",
        json!({"spell": "find_steed", "caster": "neri", "caster_state": "neri", "slot_resource": "spell_slot_2",
               "verbal_component_available": true, "somatic_component_available": true,
               "created_individual_id": "steed-1", "created_creature_type": "celestial",
               "created_actor_placement": "Beside Neri.", "created_actor_distance": 10,
               "created_actor_position": [0, 10, 0], "created_actor_height": 5, "created_actor_lighting": "bright", "created_actor_space_unoccupied": true, "created_actor_space_visible": true,
               "created_actor_clear_path": true}),
    );
    let steps = vec![step(
        "I call my steed.",
        vec![calls, tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"}))],
        json!([
            committed(1),
            holds("steed-1", "reaction_available", json!(true)),
            {"subject": "state", "path": ["sylvia.srd-lite.bg3.combat", "order", 1, "entity_id"], "equals": "steed-1"}
        ]),
    )];
    let result = neri.play_steps("reaction-called-in", steps);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bram has made up his mind about the wolf only. Asked how he feels about Neri, he is indifferent.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_feeling_about_one_creature_says_nothing_about_another() {
    let (neri, neri_state) = rift_member(0, "neri", None);
    let (bram, bram_state) = rift_member(1, "bram", Some("companion"));
    let result = play(json!({
        "id": "attitude-other", "description": "A companion's feeling toward the player is read.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": neri_state, "bram": bram_state}}],
        "participants": [neri, bram], "rolls": [],
        "steps": [step("Bram, what do you make of me?", vec![
            wolf(),
            hostile("bram", "wolf-1"),
            tool("read_srd_creature_attitude", json!({"actor_state": "bram", "toward_state": "neri"})),
        ], json!([committed(2),
            {"subject": "tool_results", "path": [2, "result", "result", "result_card", "summary"],
             "equals": [{"label": "Attitude", "value": "indifferent", "emphasis": false}]}]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Neri's steed carries her friends. Bram has made up his mind about the wolf only, so he is told
/// why he may not mount; as her friend, he mounts.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_summoned_steed_carries_only_its_casters_friends() {
    let (neri, neri_state) =
        NeriCast::new("find_steed", "cast-spell", "spell_slot_2", json!({})).caster(None);
    let (bram, bram_state) = rift_member(1, "bram", Some("companion"));
    let mounts = || {
        tool(
            "mount_srd_otherworldly_steed",
            json!({"rider_state": "bram", "steed_state": "steed-1", "mount_placement": "Beside the gate.",
                   "mount_current_plane": "material", "mount_same_plane": true, "mount_distance_feet": 5,
                   "mount_clear_path": true, "mount_space_unoccupied": true}),
        )
    };
    let result = play(json!({
        "id": "steed-friend", "description": "A companion mounts the player's summoned steed.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": neri_state, "bram": bram_state}}],
        "participants": [neri, bram], "rolls": [],
        "steps": [step("I call my steed for Bram.", vec![
            wolf(),
            hostile("bram", "wolf-1"),
            tool("cast_spell_outside_combat", json!({
                "spell": "find_steed", "caster": "neri", "caster_state": "neri", "slot_resource": "spell_slot_2",
                "verbal_component_available": true, "somatic_component_available": true,
                "created_individual_id": "steed-1", "created_creature_type": "celestial",
                "created_actor_placement": "Beside the gate.", "created_actor_distance": 5,
                "created_actor_space_unoccupied": true, "created_actor_space_visible": true,
                "created_actor_clear_path": true})),
            mounts(),
            tool("record_srd_creature_relationship", json!({
                "actor_state": "bram", "toward_state": "neri", "attitude": "friendly"})),
            mounts(),
        ], json!([committed(2),
            refused(3, "This loyal steed accepts its actual caster or an actual friendly ally."),
            committed(5)]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Neri wins Initiative and looses three rays at Bram, who has never been in a fight.
/// The first hits for 3 + 3, and the other two miss his AC of 17.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn rays_strike_a_character_in_their_first_fight() {
    let (bard, bard_state) =
        NeriCast::new("scorching_ray", "cast-spell", "spell_slot_2", json!({})).caster(Some("companion"));
    let (bram, bram_state) = rift_member(1, "bram", Some("companion"));
    let hp = bram_state["hp"].as_i64().unwrap();
    let scene =
        field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"), body("bram", [30.0, 0.0, 0.0], "humanoid")]);
    let dice = [rolled(20, &[15, 5, 15]), rolled(6, &[3, 3]), rolled(20, &[2, 2])].concat();
    let completes = || tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"}));
    let result = play(json!({
        "id": "ray-first-fight", "description": "Rays strike a character in their first fight.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": bram_state}}],
        "participants": [bard, bram],
        "rolls": dice,
        "steps": [step("Neri looses three rays at Bram.", vec![
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "bram", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene]})),
            tool("begin_srd_spell_action", json!({
                "spell": "scorching_ray", "caster": "neri", "caster_state": "neri",
                "slot_resource": "spell_slot_2", "attack_targets": ["bram", "bram", "bram"],
                "verbal_component_available": true, "somatic_component_available": true})),
            completes(),
            completes(),
            ends_the_fight(),
        ], json!([committed(1), committed(2), committed(3), bram_hp_is(hp - 6)]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A spell the acting character can't cast is refused on the map before anything runs.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_map_refuses_a_spell_the_character_lacks() {
    let mut cast = map_cast("fire_bolt", "cantrip");
    cast["preview_only"] = json!(true);
    cast["expect"] = json!([]);
    let result = cleric_fight("map-refuses-foreign-spell", vec![], vec![cast]);
    if !in_this_shard("map-refuses-foreign-spell") {
        return;
    }
    assert_eq!(result["steps"][0]["status"], "passed", "{result:?}");
    assert_eq!(
        result["steps"][1]["failures"][0]["message"], "CommandRejected (panel_action_invalid)",
        "{result:?}"
    );
}

/// The cleric queues `casts` (spell, slot, target) on his turn, from the Combat map's cast
/// template; `expect` reads the queue's receipt.
fn cleric_queues(id: &str, casts: &[(&str, &str, &str)], rolls: Vec<J>, expect: J) -> JsonMap {
    cleric_queues_edited(id, |_| {}, casts, rolls, expect)
}

/// `cleric_queues` with `edit` applied to the cleric's saved state first.
fn cleric_queues_edited(
    id: &str,
    edit: impl FnOnce(&mut J),
    casts: &[(&str, &str, &str)],
    rolls: Vec<J>,
    expect: J,
) -> JsonMap {
    let steps: Vec<J> = casts
        .iter()
        .enumerate()
        .map(|(index, (spell, slot, target))| json!({"step_id": format!("cast-{index}"),
            "source": {"kind": "panel", "surface_id": "srd-coordinate-map", "action_id": "cast-spell"},
            "selection": {"map_revision": 1, "actor": "oren", "target": target, "spell": spell, "slot": slot}}))
        .collect();
    cleric_fight_edited(
        id,
        edit,
        rolls,
        vec![json!({"kind": "action_sequence", "steps": steps, "expect": expect})],
    )
}

/// With the action spent on Sacred Flame, Healing Word still casts with the bonus action.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_bonus_action_spell_casts_after_the_action_is_spent() {
    let result = cleric_queues(
        "bonus-spell-after-action",
        &[("sacred_flame", "cantrip", "wolf-1"), ("healing_word", "spell_slot_1", "oren")],
        vec![
            json!({"sides": 20, "value": 3}),
            json!({"sides": 8, "value": 6}),
            json!({"sides": 4, "value": 3}),
            json!({"sides": 4, "value": 2}),
        ],
        json!([
            {"subject": "receipt", "path": ["steps", 0, "status"], "equals": "committed"},
            {"subject": "receipt", "path": ["steps", 1, "status"], "equals": "committed"}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// With the action spent, an action spell is refused even though the bonus action is free.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_action_spell_is_refused_once_the_action_is_spent() {
    let result = cleric_queues(
        "action-spell-after-action",
        &[("sacred_flame", "cantrip", "wolf-1"), ("cure_wounds", "spell_slot_1", "oren")],
        vec![json!({"sides": 20, "value": 3}), json!({"sides": 8, "value": 6})],
        json!([
            {"subject": "receipt", "path": ["steps", 0, "status"], "equals": "committed"},
            {"subject": "receipt", "path": ["steps", 1, "error"], "equals": "No Action left"}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// With the bonus action spent on one Healing Word, a second is refused for the bonus action,
/// the first reason the player can act on.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_bonus_action_spell_is_refused_once_the_bonus_action_is_spent() {
    let result = cleric_queues(
        "bonus-spell-after-bonus",
        &[("healing_word", "spell_slot_1", "oren"), ("healing_word", "spell_slot_1", "oren")],
        vec![json!({"sides": 4, "value": 3}), json!({"sides": 4, "value": 2})],
        json!([
            {"subject": "receipt", "path": ["steps", 0, "status"], "equals": "committed"},
            {"subject": "receipt", "path": ["steps", 1, "error"], "equals": "No Bonus Action left"}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// One spell slot a turn: after Healing Word from a slot, Cure Wounds from a slot is refused,
/// though the action is still free.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_second_slot_spell_on_one_turn_is_refused() {
    let result = cleric_queues(
        "second-slot-spell",
        &[("healing_word", "spell_slot_1", "oren"), ("cure_wounds", "spell_slot_1", "oren")],
        vec![json!({"sides": 4, "value": 3}), json!({"sides": 4, "value": 2})],
        json!([
            {"subject": "receipt", "path": ["steps", 0, "status"], "equals": "committed"},
            {"subject": "receipt", "path": ["steps", 1, "error"], "equals": "You've already used a spell slot this turn."}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// After Healing Word from a slot, a cantrip still casts with the action.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_cantrip_casts_after_a_bonus_action_slot_spell() {
    let result = cleric_queues(
        "cantrip-after-bonus-slot",
        &[("healing_word", "spell_slot_1", "oren"), ("sacred_flame", "cantrip", "wolf-1")],
        vec![
            json!({"sides": 4, "value": 3}),
            json!({"sides": 4, "value": 2}),
            json!({"sides": 20, "value": 3}),
            json!({"sides": 8, "value": 6}),
        ],
        json!([
            {"subject": "receipt", "path": ["steps", 0, "status"], "equals": "committed"},
            {"subject": "receipt", "path": ["steps", 1, "status"], "equals": "committed"}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Shield of Faith from the panels: the player picks no supply, so the cleric's own holy symbol
/// stands in for its cost-free material.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_panel_spell_with_a_material_uses_the_casters_own_focus() {
    let result = cleric_queues(
        "panel-material-focus",
        &[("shield_of_faith", "spell_slot_1", "oren")],
        Vec::new(),
        json!([{"subject": "receipt", "path": ["steps", 0, "status"], "equals": "committed"}]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A caster with no pouch, focus or the material itself is refused in plain words.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_panel_spell_without_a_pouch_or_focus_names_what_is_missing() {
    let result = cleric_queues_edited(
        "panel-material-missing",
        |state| state["spell_materials"] = json!([]),
        &[("shield_of_faith", "spell_slot_1", "oren")],
        Vec::new(),
        json!([{"subject": "receipt", "path": ["steps", 0, "error"],
                "equals": "You need a component pouch or a spellcasting focus to cast this."}]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bless named with no supply uses the cleric's saved holy symbol, the costly material it names.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn bless_with_no_supply_named_uses_the_saved_holy_symbol() {
    let result = oren_blesses(
        "bless-own-symbol",
        json!({"material_item_ids": []}),
        json!([{"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"}]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A costly material can't be stood in for: without the holy symbol saved, Bless is refused.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn bless_without_its_costly_material_is_refused() {
    let result = oren_blesses_edited(
        "bless-no-symbol",
        |state| {
            state["spell_materials"] = json!([{"components": ["mending.1"], "id": "lodestones",
                "inventory_item": "lodestones", "kind": "specific", "quantity": 1, "value_cp": 0}]);
        },
        json!({"material_item_ids": []}),
        json!([{"subject": "tool_results", "path": [2, "result", "reason"],
                "equals": "You don't have the costly material this spell needs."}]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Sleep named with no supply: the bard's lute, a permitted focus, stands in for the sand.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn sleep_with_no_supply_named_uses_the_bards_instrument() {
    let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
    let result = play(json!({
        "id": "sleep-own-lute",
        "description": "The ready bard casts Sleep naming no material supply.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 3}],
        "steps": [{
            "kind": "gm_turn",
            "message": "I cast Sleep on the wolf.",
            "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
                tool("begin_srd_spell_action", json!({
                    "spell": "sleep", "caster": "neri", "caster_state": "neri",
                    "slot_resource": "spell_slot_1", "verbal_component_available": true,
                    "somatic_component_available": true, "material_component_available": true,
                    "material_item_ids": [], "spell_arguments": {"environment_origin": [35, 0, 0]}})),
                tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
                ends_the_fight(),
                {"kind": "narration", "text": "Sleep drifts over the wolf."}
            ],
            "expect": [
                {"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"},
                {"subject": "tool_results", "path": [3, "result", "status"], "equals": "action_committed"}
            ]
        }]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A creature is prepared with its six ability scores. Without them the call is refused
/// before it runs, naming the six fields, so the GM corrects it in one round; the corrected call
/// commits, and the saves follow from the scores.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_is_prepared_with_its_ability_scores() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let result = play(json!({
        "id": "creature-needs-scores", "description": "The GM prepares a hound from a partial stat block.",
        "covers": [], "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": [],
        "steps": [{"kind": "gm_turn", "message": "A thin hound watches from the trees.", "replies": [
            tool("prepare_srd_creature", json!({"creature_id": "hound-1", "name": "Hound", "source": "authored",
                "armor_class": 12, "hit_points": 9, "speed": 40, "size_rank": 2, "initiative_modifier": 2,
                "creature_type": "monstrosity"})),
            tool("prepare_srd_creature", json!({"creature_id": "hound-1", "name": "Hound", "source": "authored",
                "armor_class": 12, "hit_points": 9, "speed": 40, "size_rank": 2, "initiative_modifier": 2,
                "creature_type": "monstrosity", "strength_score": 12, "dexterity_score": 15, "constitution_score": 12,
                "intelligence_score": 3, "wisdom_score": 12, "charisma_score": 6})),
            {"kind": "narration", "text": "The hound watches."}
        ], "expect": [
            {"subject": "tool_results", "path": [0, "result", "code"], "equals": "missing_required_arguments"},
            {"subject": "tool_results", "path": [0, "result", "missing"], "equals": [
                "charisma_score", "constitution_score", "dexterity_score", "intelligence_score", "strength_score", "wisdom_score"]},
            {"subject": "state", "path": [ENTITIES, "hound-1", "saving_throw_modifiers"], "equals":
                {"strength": 1, "dexterity": 2, "constitution": 1, "intelligence": -4, "wisdom": 1, "charisma": -2}}]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A saved campaign: on SRD Lite 0.3.29, the package 0.4.1 shipped, the GM prepared a hound
/// from a partial stat block, with no ability scores and so no saves. The campaign takes the rules
/// update; when the fight starts, the hound's saves are filled at +0 and the hound says so, and
/// the bard's Vicious Mockery (a Wisdom save) resolves against it instead of failing.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_saved_creature_without_ability_scores_takes_saves_at_zero() {
    let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
    let result = play_from_041(json!({
        "id": "saved-creature-saves", "description": "A 0.4.1 hound without ability scores after the update.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}},
                          {"key": "state", "value": rift_041_state()}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 3}, {"sides": 6, "value": 4}],
        "steps": [
            {"kind": "gm_turn", "message": "A thin hound watches us from the trees.", "replies": [
                tool("prepare_srd_creature", json!({"creature_id": "wolf-1", "name": "Hound", "source": "authored",
                    "armor_class": 12, "hit_points": 9, "speed": 40, "size_rank": 2, "initiative_modifier": 2,
                    "creature_type": "monstrosity"})),
                {"kind": "narration", "text": "The hound watches, ribs heaving."}
            ], "expect": [
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "state", "path": [ENTITIES, "wolf-1", "saving_throw_modifiers"], "equals": {}}]},
            {"kind": "rules_update", "expect": [
                {"subject": "receipt", "path": ["preview", "conflicts"], "equals": []},
                {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
                {"subject": "receipt", "path": ["state_kept"], "equals": true}]},
            {"kind": "resume", "expect": []},
            {"kind": "gm_turn", "message": "Neri mocks the hound.", "replies": [
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 0.0, 0.0], "monstrosity")])]})),
                tool("begin_srd_spell_action", json!({
                    "spell": "vicious_mockery", "caster": "neri", "caster_state": "neri",
                    "slot_resource": "cantrip", "verbal_component_available": true, "target": "wolf-1"})),
                tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
                tool("end_combat_encounter", json!({"end_reason": "fighting_stopped"})),
                {"kind": "narration", "text": "The mockery stings; the hound slinks off."}
            ], "expect": [
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "state", "path": [ENTITIES, "wolf-1", "saving_throw_modifiers"], "equals":
                    {"strength": 0, "dexterity": 0, "constitution": 0, "intelligence": 0, "wisdom": 0, "charisma": 0}},
                {"subject": "state", "path": [ENTITIES, "wolf-1", "saving_throw_note"],
                 "equals": "Saves filled at +0: no ability scores recorded."},
                {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 5}]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A group fight's turn reaches every combatant: the turn start loops over the Initiative order
/// (`combat.order`, a path into the saved fight), recording each combatant's castable spells and
/// completing its saves. In a group fight the two-combatant fallback (`order_first`,
/// `order_second`) is empty, so the loop alone must reach the bard for the map to offer her spells.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_group_fight_turn_reaches_every_combatant() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut hound = wolf();
    hound["arguments"]["creature_id"] = json!("hound-1");
    let scenario = json!({
        "id": "group-turn-every-combatant",
        "description": "A three-creature group fight: the wolf's turn, then the bard's; the second wolf acts last.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 18}, {"sides": 20, "value": 4}, {"sides": 20, "value": 1}],
        "steps": [{
            "kind": "gm_turn",
            "message": "Two wolves close on me.",
            "replies": [
                wolf(),
                hound,
                tool("start_group_combat_encounter", json!({
                    "combatants": ["wolf-1", "neri", "hound-1"],
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 0.0, 0.0], "beast"),
                                                 body("hound-1", [-30.0, 0.0, 0.0], "beast")])]})),
                tool("end_combat_turn", json!({})),
                {"kind": "narration", "text": "The wolf circles, and it's Neri's turn."}
            ],
            "expect": [
                {"subject": "receipt", "path": ["status"], "equals": "committed"}
            ]
        }]
    });
    // Empty when another `SYLVIA_SRD_SCENARIO_SHARD` plays the scenario.
    let mut saved = None;
    let result = play_then(scenario, |directory| {
        passes_startup_check(directory);
        let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
        let read = |key: &str| -> J {
            connection
                .query_row("SELECT value_json FROM campaign_state WHERE state_key = ?1", [key], |row| {
                    row.get::<_, String>(0)
                })
                .map_or(J::Null, |text| serde_json::from_str(&text).unwrap())
        };
        saved = Some((read("combat"), read("state")));
    });
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    let Some((combat, state)) = saved else { return };
    assert_eq!(combat["active_actor"], json!("neri"), "the bard's turn, after the wolf's");
    let castable = &state["castable_spells"]["actors"]["neri"];
    assert!(
        castable.as_array().is_some_and(|spells| !spells.is_empty()),
        "the bard's castable spells: {castable}"
    );
}

/// The bard with a sorcerer level that grants Ice Knife, the spell's material and `slots`
/// 1st-level slots.
fn ice_knife_bard(slots: i64) -> (J, J) {
    let (mut bard, mut bard_state) = rift_member(0, "neri", Some("companion"));
    bard["data"]["classes"].as_array_mut().unwrap().push(json!({"id": "sorcerer", "level": 1}));
    bard["data"]["level"] = json!(2);
    bard["data"]["spellcasting_grants"]
        .as_array_mut()
        .unwrap()
        .push(json!({"ability": "charisma", "source": "sorcerer", "spells": ["ice_knife"]}));
    bard_state["prepared_spells"].as_array_mut().unwrap().push(json!("ice_knife"));
    bard_state["inventory"].as_array_mut().unwrap().push(json!("ice_shard"));
    bard_state["inventory_quantities"]["ice_shard"] = json!(1);
    bard_state["spell_materials"].as_array_mut().unwrap().push(json!({
        "components": ["ice_knife.1"], "id": "ice_shard", "inventory_item": "ice_shard",
        "kind": "specific", "quantity": 1, "value_cp": 0}));
    bard_state["resources"]["spell_slot_1"] = json!(slots);
    (bard, bard_state)
}

/// Ice Knife on the caster's last slot of its level. Its tool checked for a remaining slot again
/// after the cast had spent it, so the last slot was refused ("The caster has no selected spell
/// slot remaining"). The bard is given a sorcerer level that grants Ice Knife, one 1st-level slot
/// and the spell's material.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn ice_knife_can_spend_the_last_slot_of_its_level() {
    let (bard, bard_state) = ice_knife_bard(1);
    let scenario = json!({
        "id": "ice-knife-last-slot",
        "description": "The bard throws Ice Knife at a wolf with her last 1st-level slot.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 15},
                  {"sides": 10, "value": 5}, {"sides": 6, "value": 3}, {"sides": 6, "value": 3},
                  {"sides": 20, "value": 2}],
        "steps": [{
            "kind": "gm_turn",
            "message": "I throw Ice Knife at the wolf.",
            "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
                tool("begin_srd_spell_action", json!({
                    "spell": "ice_knife", "caster": "neri", "caster_state": "neri", "target": "wolf-1",
                    "targets": ["wolf-1"], "target_distance": 30, "slot_resource": "spell_slot_1",
                    "verbal_component_available": true, "somatic_component_available": true,
                    "material_component_available": true, "material_item_ids": ["ice_shard"]})),
                tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
                tool("end_combat_encounter", json!({"end_reason": "fighting_stopped"})),
                {"kind": "narration", "text": "The shard bursts into freezing splinters."}
            ],
            "expect": [
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "tool_results", "path": [3, "result", "result", "result_card", "summary"], "equals": [
                    {"label": "Caster", "value": "Neri Vale", "emphasis": false},
                    {"label": "Spell slots spent", "value": 1, "emphasis": false},
                    {"label": "Slot level", "value": 1, "emphasis": false},
                    {"label": "Slots remaining", "value": 0, "emphasis": false},
                    {"label": "Area damage rolled", "value": 6, "emphasis": false},
                    {"label": "Material used", "value": "ice_shard (retained)", "emphasis": false},
                    {"label": "Wolf", "value": "Hit; damage 5", "emphasis": false},
                    {"label": "Wolf", "value": "Save failure; damage 6", "emphasis": false}]}
            ]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Ice Knife with no 1st-level slot left is still refused, when it begins and before anything is
/// spent: `cast_spell` checks the slot it will spend ("The caster has no selected spell slot
/// remaining") before it spends it and before it calls the spell's family tool, which is not a
/// package tool the GM can call on its own.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn ice_knife_with_no_slot_of_its_level_left_is_refused() {
    let (bard, bard_state) = ice_knife_bard(0);
    let scenario = json!({
        "id": "ice-knife-no-slot",
        "description": "The bard tries Ice Knife with no 1st-level slot left; the cast is refused.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
        "steps": [{
            "kind": "gm_turn",
            "message": "I throw Ice Knife at the wolf.",
            "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
                tool("begin_srd_spell_action", json!({
                    "spell": "ice_knife", "caster": "neri", "caster_state": "neri", "target": "wolf-1",
                    "targets": ["wolf-1"], "target_distance": 30, "slot_resource": "spell_slot_1",
                    "verbal_component_available": true, "somatic_component_available": true,
                    "material_component_available": true, "material_item_ids": ["ice_shard"]})),
                ends_the_fight(),
                {"kind": "narration", "text": "Neri reaches for magic that isn't there."}
            ],
            "expect": [
                {"subject": "tool_results", "path": [2, "result", "code"], "equals": "ruleset_precondition_failed"},
                {"subject": "tool_results", "path": [2, "result", "reason"],
                 "equals": "The caster has no selected spell slot remaining."},
                {"subject": "state", "path": [ENTITIES, "neri", "resources", "spell_slot_1"], "equals": 0}
            ]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The saved fight state has no empty key, where a write whose field has no `.` lands.
fn no_empty_combat_key(directory: &Path) {
    passes_startup_check(directory);
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let combat: Option<String> = connection
        .query_row("SELECT value_json FROM campaign_state WHERE state_key = 'combat'", [], |row| row.get(0))
        .ok();
    let combat: J = combat.map_or(J::Null, |text| serde_json::from_str(&text).unwrap());
    assert!(combat.get("").is_none(), "the fight state has an empty key: {}", combat[""]);
}

/// The fighter's greatsword hit drops the wolf, and the hit saves nothing under an empty key in
/// the fight state.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_weapon_hit_saves_nothing_under_an_empty_key() {
    let (fighter, fighter_state) = rift_member(1, "bram", Some("companion"));
    let result = play_then(
        json!({
            "id": "weapon-hit-no-empty-key",
            "description": "The fighter hits the wolf with his greatsword.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": {"bram": fighter_state}}],
            "participants": [fighter],
            "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 18},
                      {"sides": 6, "value": 4}, {"sides": 6, "value": 4}],
            "steps": [{"kind": "gm_turn", "message": "Bram swings at the wolf.", "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "bram", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("bram", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
                tool("begin_srd_character_attack", json!({
                    "actor": "bram", "target": "wolf-1", "weapon": "greatsword", "attack_sequence": "primary",
                    "use_graze_on_miss": false, "attack_mode": "melee", "attack_ability": "strength",
                    "mounted": false, "circumstantial_modifier": 0, "advantage": false, "disadvantage": false,
                    "actor_can_see_target": true, "target_can_see_actor": true, "target_is_charmer": false,
                    "fear_source_in_sight": false, "attack_distance": 5, "wielding_two_handed": true})),
                tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
                ends_the_fight(),
                {"kind": "narration", "text": "The wolf falls."}
            ], "expect": [
                {"subject": "tool_results", "path": [3, "result", "status"], "equals": "action_committed"},
                {"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": 0}
            ]}]
        }),
        no_empty_combat_key,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The player's bard with a sorcerer level and Mage Armor granted, wearing no armour, carrying
/// the cured leather Mage Armor needs.
fn mage_armor_bard() -> (J, J) {
    let (mut bard, mut bard_state) = rift_member(0, "neri", None);
    bard["data"]["classes"].as_array_mut().unwrap().push(json!({"id": "sorcerer", "level": 1}));
    bard["data"]["level"] = json!(2);
    bard["data"]["spellcasting_grants"]
        .as_array_mut()
        .unwrap()
        .push(json!({"ability": "charisma", "source": "sorcerer", "spells": ["mage_armor"]}));
    bard_state["prepared_spells"].as_array_mut().unwrap().push(json!("mage_armor"));
    bard_state["resources"]["spell_slot_1"] = json!(2);
    bard_state["inventory"].as_array_mut().unwrap().push(json!("cured_leather"));
    bard_state["inventory_quantities"]["cured_leather"] = json!(1);
    bard_state["worn_armor"] = J::Null;
    bard_state["armor_class"] = json!(12);
    bard_state["spell_materials"].as_array_mut().unwrap().push(json!({
        "components": ["mage_armor.1"], "id": "cured_leather", "inventory_item": "cured_leather",
        "kind": "specific", "quantity": 1, "value_cp": 0}));
    (bard, bard_state)
}

/// A Mage Armor call on the bard herself, naming the spell `spell`.
fn mage_armor_call(tool_name: &str, spell: &str) -> J {
    tool(
        tool_name,
        json!({
        "spell": spell, "caster": "neri", "caster_state": "neri", "target": "neri",
        "slot_resource": "spell_slot_1", "verbal_component_available": true,
        "somatic_component_available": true, "material_component_available": true,
        "material_item_ids": ["cured_leather"], "target_willing": true, "all_targets_willing": true,
        "caster_can_touch_all_targets": true, "targets": ["neri"], "caster_can_touch_target": true,
        "target_distance": 0}),
    )
}

/// Mage Armor named by its alias (`mage_armour`) casts out of a fight and, in one, begins and
/// completes as an action, and leaves no empty key in the fight state, which is still running
/// when it is read.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_spell_named_by_its_alias_is_cast() {
    let (bard, bard_state) = mage_armor_bard();
    let result = play_then(
        json!({
            "id": "alias-cast",
            "description": "The bard casts Mage Armour, then again in a fight.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
            "participants": [bard],
            "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
            "steps": [
                {"kind": "gm_turn", "message": "I cast Mage Armour on myself.", "replies": [
                    mage_armor_call("cast_spell_outside_combat", "mage_armour"),
                    {"kind": "narration", "text": "A shimmer settles over Neri."}
                ], "expect": [
                    {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
                    {"subject": "state", "path": [ENTITIES, "neri", "resources", "spell_slot_1"], "equals": 1},
                    {"subject": "state", "path": [ENTITIES, "neri", "has_timed_actor_defenses"], "equals": true}
                ]},
                {"kind": "gm_turn", "message": "A wolf! I cast Mage Armour again.", "replies": [
                    wolf(),
                    tool("start_combat_encounter_entities", json!({
                        "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                        "second_surprised": false, "tie_winner": "first",
                        "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                     body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
                    mage_armor_call("begin_srd_spell_action", "mage_armour"),
                    tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
                    {"kind": "narration", "text": "The shimmer renews."}
                ], "expect": [
                    {"subject": "tool_results", "path": [3, "result", "status"], "equals": "action_committed"},
                    {"subject": "state", "path": [ENTITIES, "neri", "resources", "spell_slot_1"], "equals": 0}
                ]}
            ]
        }),
        no_empty_combat_key,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The follow-up spell tools take a spell's alias like its id. Named `mage_armour`, each passes
/// the catalogue check and answers with its own reason: Mage Armor isn't a spell any of them
/// dismisses.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn follow_up_spell_tools_take_a_spells_alias() {
    let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
    let calls = [
        ("dismiss_srd_senses_spell", "This caster has no saved effect of the selected spell to dismiss."),
        ("dismiss_srd_information_spell", "This caster has no active selected information spell."),
        ("dismiss_srd_divination_spell", "There is no active selected source instance."),
        ("dismiss_srd_illumination_spell", "This caster has no selected illumination spell to dismiss."),
    ];
    let steps: Vec<J> = calls
        .iter()
        .map(|(name, reason)| {
            json!({
                "kind": "gm_turn", "message": "Neri lets her Mage Armour go.",
                "replies": [tool(name, json!({"spell": "mage_armour", "caster_state": "neri"})),
                            {"kind": "narration", "text": "Nothing changes."}],
                "expect": [{"subject": "tool_results", "path": [0, "result", "reason"], "equals": reason}]
            })
        })
        .collect();
    let result = play(json!({
        "id": "alias-follow-ups",
        "description": "The GM names Mage Armour by its alias to each dismissal tool.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [],
        "steps": steps
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A standard action for the wolf, named by its entity ID.
fn wolf_takes(action: &str, extra: J) -> J {
    let mut arguments = json!({"actor": "wolf-1"});
    for (key, value) in extra.as_object().unwrap() {
        arguments[key] = value.clone();
    }
    tool(action, arguments)
}

/// The GM ends the active creature's turn.
fn ends_the_turn() -> J {
    tool("end_combat_turn", json!({}))
}

/// `reply`, checking first which operations the GM is offered at that point.
fn offered(mut reply: J, available: &[&str], withheld: &[&str]) -> J {
    reply["expect_request"] = json!({"available_tools": available, "unavailable_tools": withheld});
    reply
}

/// [`wolf_turn_at`] with the wolf prepared by `prepare` instead of the plain wolf.
fn prepared_wolf_turn(id: &str, prepare: J, wolf_x: f64, after: Vec<J>, rolls: Vec<J>, expect: J) -> JsonMap {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut replies = vec![
        prepare,
        tool(
            "start_combat_encounter_entities",
            json!({
            "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [wolf_x, 0.0, 0.0], "beast")])]}),
        ),
        tool("take_dodge_action", json!({"actor": "neri"})),
        tool("end_combat_turn", json!({})),
    ];
    replies.extend(after);
    replies.push(json!({"kind": "narration", "text": "The wolf acts."}));
    let mut all_rolls = vec![json!({"sides": 20, "value": 15}), json!({"sides": 20, "value": 5})];
    all_rolls.extend(rolls);
    play(json!({
        "id": id, "description": "The wolf takes a standard action on its own turn.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": all_rolls,
        "steps": [{"kind": "gm_turn", "message": "I wait for the wolf.", "replies": replies, "expect": expect}]
    }))
}

/// The wolf beside the bard Disengages and moves away: its turn stays open for the move, her
/// Opportunity Attack is never offered, so the move completes with nothing pending and her
/// Reaction unspent; then the GM ends its turn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_monster_disengages_and_moves_away_unopposed() {
    let result = prepared_wolf_turn(
        "monster-disengages",
        wolf(),
        5.0,
        vec![
            hostile("neri", "wolf-1"),
            wolf_takes("take_disengage_action", json!({})),
            wolf_moves_to(30.0),
            ends_the_turn(),
        ],
        vec![],
        json!([
            {"subject": "tool_results", "path": [5, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [6, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [7, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [LASTING, "pending_srd_movement"], "equals": null},
            {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 1, "position"],
             "equals": [30.0, 0.0, 0.0]},
            {"subject": "state", "path": [ENTITIES, "neri", "reaction_available"], "equals": true}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The wolf Dashes and runs 55 ft, past its 40 ft Speed; then the GM ends its turn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_monster_dashes() {
    let result = prepared_wolf_turn(
        "monster-dashes",
        wolf(),
        30.0,
        vec![
            wolf_takes("dash_combat_action", json!({})),
            tool("move_srd_scene_creature", json!({"actor_state": "wolf-1", "destination": [30, -55, 0]})),
            ends_the_turn(),
        ],
        vec![],
        json!([
            {"subject": "tool_results", "path": [4, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [5, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 1, "position"],
             "equals": [30.0, -55.0, 0.0]}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The wolf's Bite spends its action, so a Disengage after it is refused. Its stat block grants
/// Hide as a Bonus Action, so its turn stays open and that is still offered.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_monster_that_has_attacked_cannot_disengage() {
    let mut sly = wolf();
    sly["arguments"]["bonus_actions"] = json!(["hide"]);
    let result = prepared_wolf_turn(
        "monster-attacked-disengage",
        sly,
        5.0,
        vec![
            wolf_bites(json!({})),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
            wolf_takes("take_disengage_action", json!({})),
            offered(ends_the_turn(), &["spend_srd_bonus_action", "end_combat_turn"], &[]),
        ],
        vec![
            json!({"sides": 20, "value": 15}),
            json!({"sides": 20, "value": 14}),
            json!({"sides": 6, "value": 5}),
        ],
        json!([
            {"subject": "tool_results", "path": [5, "result", "status"], "equals": "action_committed"},
            refused(6, "No Action left"),
            committed(7)
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Whose turn it is decides who may Dash: the wolf can't Dash on the companion bard's turn, and
/// the bard can't Dash on the wolf's. Each refusal names `actor`.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn only_the_creature_whose_turn_it_is_can_dash() {
    let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
    let refused = |index: usize| {
        json!([
            {"subject": "tool_results", "path": [index, "result", "reason"],
             "equals": "Only the active combatant can Dash. Check input 'actor'."},
            {"subject": "tool_results", "path": [index, "result", "validation", "field_paths"],
             "equals": ["actor"]}
        ])
    };
    let on_the_bards_turn = play(json!({
        "id": "monster-dash-wrong-turn", "description": "The GM has the wolf Dash on the bard's turn.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
        "steps": [{"kind": "gm_turn", "message": "The wolf bolts.", "replies": [
            wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
            wolf_takes("dash_combat_action", json!({})),
            ends_the_fight(),
            {"kind": "narration", "text": "The wolf waits its turn."}
        ], "expect": refused(2)}]
    }));
    assert!(passed(&on_the_bards_turn), "{}", serde_json::to_string_pretty(&on_the_bards_turn).unwrap());
    let on_the_wolfs_turn = prepared_wolf_turn(
        "character-dash-wrong-turn",
        wolf(),
        30.0,
        vec![tool("dash_combat_action", json!({"actor": "neri"})), ends_the_turn()],
        vec![],
        refused(4),
    );
    assert!(passed(&on_the_wolfs_turn), "{}", serde_json::to_string_pretty(&on_the_wolfs_turn).unwrap());
}

/// A creature the campaign holds no state for is refused naming `actor`.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_unknown_actor_is_refused_naming_its_field() {
    let result = prepared_wolf_turn(
        "monster-dash-unknown",
        wolf(),
        30.0,
        vec![tool("dash_combat_action", json!({"actor": "wolf-9"})), ends_the_turn()],
        vec![],
        json!([
            {"subject": "tool_results", "path": [4, "result", "reason"],
             "equals": "This campaign has no saved game statistics for 'wolf-9'. This action only works on creatures and objects in the campaign's game state. Choose one that is listed there, add the missing one first if a tool for that is offered, or narrate the outcome without this action. Check input 'actor'."},
            {"subject": "tool_results", "path": [4, "result", "validation", "field_paths"], "equals": ["actor"]}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The wolf Hides with its recorded Stealth +4 (its Dexterity alone gives +2): 11 + 4 meets
/// DC 15, and the check total is kept for a later Search.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_monster_hides_with_its_recorded_stealth() {
    let mut stealthy = wolf();
    stealthy["arguments"]["skill_checks"] =
        json!([{"skill": "perception", "modifier": 5}, {"skill": "stealth", "modifier": 4}]);
    let result = prepared_wolf_turn(
        "monster-hides",
        stealthy,
        30.0,
        vec![
            wolf_takes(
                "hide_srd_action",
                json!({"heavily_obscured": true, "cover": "none", "outside_enemy_line_of_sight": true,
                   "enemy_within_5_feet": false, "circumstantial_modifier": 0,
                   "advantage": false, "disadvantage": false}),
            ),
            ends_the_turn(),
        ],
        vec![json!({"sides": 20, "value": 11})],
        json!([
            {"subject": "tool_results", "path": [4, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [ENTITIES, "wolf-1", "hidden_check_total"], "equals": 15}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A wolf whose stat block grants Disengage as a Bonus Action (as Nimble Escape does) spends its
/// Bonus Action on Disengage, still Bites with its action, then moves away from the bard with no
/// Opportunity Attack.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_bonus_action_disengage_leaves_the_action_for_an_attack() {
    let mut nimble = wolf();
    nimble["arguments"]["bonus_actions"] = json!(["disengage", "hide"]);
    let result = prepared_wolf_turn(
        "monster-bonus-disengage",
        nimble,
        5.0,
        vec![
            hostile("neri", "wolf-1"),
            wolf_takes("spend_srd_bonus_action", json!({"bonus_action": "disengage"})),
            wolf_bites(json!({})),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
            wolf_moves_to(30.0),
            ends_the_turn(),
        ],
        vec![
            json!({"sides": 20, "value": 15}),
            json!({"sides": 20, "value": 14}),
            json!({"sides": 6, "value": 5}),
        ],
        json!([
            {"subject": "tool_results", "path": [5, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [7, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [8, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [ENTITIES, "neri", "hp"], "equals": 2},
            {"subject": "state", "path": [ENTITIES, "neri", "reaction_available"], "equals": true},
            {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 1, "position"],
             "equals": [30.0, 0.0, 0.0]}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A wolf whose Bonus Actions include Hide spends its Bonus Action on Hide: the same Stealth check
/// as the Hide action. Its action is still its own; a second Bonus Action is refused.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_bonus_action_hide_keeps_the_action() {
    let mut nimble = wolf();
    nimble["arguments"]["bonus_actions"] = json!(["disengage", "hide"]);
    nimble["arguments"]["skill_checks"] =
        json!([{"skill": "perception", "modifier": 5}, {"skill": "stealth", "modifier": 4}]);
    let result = prepared_wolf_turn(
        "monster-bonus-hide",
        nimble,
        30.0,
        vec![
            wolf_takes(
                "spend_srd_bonus_action",
                json!({"bonus_action": "hide", "heavily_obscured": true, "cover": "none",
                       "outside_enemy_line_of_sight": true, "enemy_within_5_feet": false}),
            ),
            wolf_takes("spend_srd_bonus_action", json!({"bonus_action": "disengage"})),
            offered(ends_the_turn(), &["take_dodge_action", "dash_combat_action"], &[]),
        ],
        vec![json!({"sides": 20, "value": 11})],
        json!([
            {"subject": "tool_results", "path": [4, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [ENTITIES, "wolf-1", "hidden_check_total"], "equals": 15},
            refused(5, "No Bonus Action left"),
            committed(6)
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

fn bard_moves_to(x: f64) -> J {
    tool("move_srd_scene_creature", json!({"actor_state": "neri", "destination": [x, 0, 0]}))
}

/// The companion bard's Dissonant Whispers kills the wolf 10 ft away (12 Psychic damage against
/// its 11 Hit Points); then she makes `moves` and the fight ends.
fn bard_moves_after_the_wolf_dies(id: &str, moves: Vec<J>, expect: J) -> JsonMap {
    let mut after = moves;
    after.push(ends_the_fight());
    whispers_fight(id, wolf(), 10.0, failed_save([4, 4, 4]), after, expect)
}

/// A dead creature takes up no space: the bard's move can end in the dead wolf's square.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_move_can_end_in_a_dead_creatures_space() {
    let result = bard_moves_after_the_wolf_dies(
        "move-ends-on-the-dead",
        vec![bard_moves_to(10.0)],
        json!([
            {"subject": "state", "path": [ENTITIES, "wolf-1", "is_alive"], "equals": false},
            {"subject": "tool_results", "path": [4, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 0, "position"],
             "equals": [10.0, 0.0, 0.0]}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A dead creature is no Difficult Terrain: the bard's 20 ft move through the dead wolf's square
/// costs 20 ft, so a further 10 ft still fits her 30 ft Speed.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_move_passes_a_dead_creatures_space_at_normal_cost() {
    let result = bard_moves_after_the_wolf_dies(
        "move-passes-the-dead",
        vec![bard_moves_to(20.0), bard_moves_to(30.0)],
        json!([
            {"subject": "tool_results", "path": [4, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [5, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 0, "position"],
             "equals": [30.0, 0.0, 0.0]}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A dying character at 0 Hit Points still takes up its space: the bard's move can't end in it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_move_cannot_end_in_a_dying_characters_space() {
    let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
    let (cleric, mut cleric_state) = rift_member(2, "oren", None);
    cleric_state["hp"] = json!(0);
    cleric_state["conditions"] = json!(["unconscious", "prone"]);
    cleric_state["death_failures"] = json!(1);
    let result = play(json!({
        "id": "move-ends-on-the-dying", "description": "The bard tries to stand in the dying cleric's space.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "oren": cleric_state}}],
        "participants": [bard, cleric],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
        "steps": [{"kind": "gm_turn", "message": "I step over to Oren.", "replies": [
            wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("oren", [10.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [50.0, 0.0, 0.0], "beast")])]})),
            bard_moves_to(10.0),
            ends_the_fight(),
            {"kind": "narration", "text": "Neri kneels beside Oren."}
        ], "expect": [
            {"subject": "tool_results", "path": [2, "result", "reason"],
             "equals": "A willing move cannot end in another creature's occupied space. Check input 'destination'."},
            {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 0, "position"],
             "equals": [0.0, 0.0, 0.0]}
        ]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A living enemy still blocks: the wolf saves against the whispers and the bard's move can't end
/// in its square.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_living_enemy_still_blocks_a_move() {
    let result = whispers_fight(
        "move-ends-on-the-living",
        wolf(),
        10.0,
        vec![
            json!({"sides": 20, "value": 20}),
            json!({"sides": 6, "value": 1}),
            json!({"sides": 6, "value": 1}),
            json!({"sides": 6, "value": 1}),
        ],
        vec![bard_moves_to(10.0), ends_the_fight()],
        json!([
            {"subject": "state", "path": [ENTITIES, "wolf-1", "is_alive"], "equals": true},
            {"subject": "tool_results", "path": [4, "result", "reason"],
             "equals": "A willing move cannot end in another creature's occupied space. Check input 'destination'."}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The words a stopped response showed beside its committed call (`docs/design/gm-response-beats.md`
/// section 7), and the label of the control that tells the next response about them.
const ROAD: &str = "You leave the village behind; you are on the road to the city.";
const UNSETTLED: &str = "SYLVIA_GM_UNSETTLED_BEATS";

/// A GM turn shows [`ROAD`] in a `narrate` call beside the wolf it prepares, then stops before
/// its Campaign File disposition: the model service fails (`stopped` null), or the player presses
/// Stop Session. Then `after`.
fn shown_then_stopped(id: &str, stopped: Option<bool>, after: Vec<J>) -> J {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let beat = in_narrate(wolf(), ROAD);
    let mut first = json!({"kind": "gm_turn", "message": "We set out for the city.", "replies": [beat],
        "expect": [{"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
                   {"subject": "receipt", "path": ["retry_offered"], "equals": stopped.is_none()}]});
    match stopped {
        Some(_) => first["stopped"] = json!(true),
        None => {
            first["replies"].as_array_mut().unwrap().push(json!({"kind": "fail"}));
            first["fails"] = json!(true);
        }
    }
    let mut steps = vec![first];
    steps.extend(after);
    json!({
        "id": id, "description": "A response shows a beat and stops before its disposition.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [],
        "steps": steps
    })
}

/// A narration-only reply whose request must carry the unsettled [`ROAD`] (`unsettled`), or must
/// not carry the control any more once a disposition recorded it.
fn narrates(text: &str, unsettled: bool) -> J {
    // The request history is append-only, so a notice an earlier response was given stays in it:
    // only what follows the player's latest message is this response's own.
    let expect = if unsettled {
        json!({"new_contains": [UNSETTLED], "contains": [ROAD]})
    } else {
        json!({"new_omits": [UNSETTLED], "contains": [ROAD]})
    };
    json!({"kind": "narration", "text": text, "expect_request": expect})
}

/// The player's next turn after the beat is recorded: the beat stays in the story, and no
/// response is told about it as unsettled again.
fn the_beat_stays_recorded() -> J {
    json!({"kind": "gm_turn", "message": "We walk on.", "expect": [],
           "replies": [narrates("The road climbs toward the city gates.", false)]})
}

/// A Retry of the failed response is told the beat it showed, and its disposition records it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn unsettled_beats_are_recorded_by_retry() {
    let result = play(shown_then_stopped(
        "unsettled-retry",
        None,
        vec![
            json!({"kind": "gm_turn", "retry": true,
                   "replies": [narrates("The road runs on toward the city.", true)],
                   "expect": [{"subject": "receipt", "path": ["retried"], "equals": true}]}),
            the_beat_stays_recorded(),
        ],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The player discards the failed response and sends their message ("Discard and send"), which
/// redirects the interrupted turn and keeps what it saved: that response is told the beat, and its
/// disposition records it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn unsettled_beats_are_recorded_by_a_redirect_after_stop() {
    let result = play(shown_then_stopped(
        "unsettled-redirect",
        None,
        vec![
            json!({"kind": "gm_turn", "message": "We keep going.", "redirect": true, "discard": true, "expect": [],
                   "replies": [narrates("The road bends past a mill.", true)]}),
            the_beat_stays_recorded(),
        ],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Stop Session ends the turn after the beat; after Resume, the player's next message is told the
/// beat, and its disposition records it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn unsettled_beats_are_recorded_by_the_next_message_after_leaving_the_turn() {
    let result = play(shown_then_stopped(
        "unsettled-next-message",
        Some(true),
        vec![
            json!({"kind": "resume", "expect": [
                {"subject": "receipt", "path": ["retry_offered"], "equals": false}]}),
            json!({"kind": "gm_turn", "message": "We keep going.", "expect": [],
                   "replies": [narrates("The road bends past a mill.", true)]}),
            the_beat_stays_recorded(),
        ],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The beat said the party is on the road; the player writes as if they never left. The GM is
/// given both, with the beat as established fact newer than Campaign State to resolve the message
/// from, and the beat stays in the story. What the model then writes is the model's: a scripted
/// reply can only show what it was given.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn next_message_contradicting_an_unsettled_beat_keeps_the_beat_and_resolves_from_it() {
    let staying = "I stay in the village.";
    let mut reply = narrates("Turning back, you see the village roofs far behind you on the road.", true);
    reply["expect_request"]["contains"].as_array_mut().unwrap().push(json!(staying));
    let result = play(shown_then_stopped(
        "unsettled-contradicted",
        Some(true),
        vec![
            json!({"kind": "resume", "expect": [
                {"subject": "receipt", "path": ["retry_offered"], "equals": false}]}),
            json!({"kind": "gm_turn", "message": staying, "expect": [], "replies": [reply]}),
            the_beat_stays_recorded(),
        ],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// `reply` with the words the model writes beside its call.
fn with_words(mut reply: J, words: &str) -> J {
    reply["text"] = json!(words);
    reply
}

/// `reply`, checked against what the player's story shows when the model is asked for it: words
/// as they read, each result card as `card: <tool>`.
fn when_shown(mut reply: J, shown: J) -> J {
    reply["expect_request"] = json!({"shown": shown});
    reply
}

/// What the GM is told after a batch whose words beside the calls were not shown.
const NOT_SHOWN: &str = "was not shown to the player: it is your own note";

/// `reply`, whose request must carry `words` (Sylvia's copy keeps what the GM wrote beside its
/// calls) and tell the GM they were not shown.
fn told_not_shown(mut reply: J, words: &str) -> J {
    reply["expect_request"]["contains"] = json!([words, NOT_SHOWN]);
    reply
}

/// Words beside calls that are all carried out are the GM's own notes, even in-world ones: the
/// result is shown without them, the GM keeps them and is told they were not shown, and the close
/// is shown (`docs/design/gm-response-beats.md`, rule 3). In-world words with calls go in
/// `narrate` ([`speech_in_a_beat_is_shown_with_its_call`]).
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn words_beside_carried_out_calls_are_never_shown() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let words = "A wolf pads out of the trees.";
    let close = "It watches you, ears flat.";
    let result = play(json!({
        "id": "beats-words-unshown", "description": "Words beside a carried-out call are not shown.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [],
        "steps": [
            {"kind": "gm_turn", "message": "I look around.", "expect": [], "replies": [
                when_shown(with_words(wolf(), words), json!([])),
                told_not_shown(
                    when_shown(json!({"kind": "narration", "text": close}),
                               json!(["card: prepare_srd_creature"])),
                    words)]},
            {"kind": "gm_turn", "message": "I wait.", "expect": [], "replies": [
                when_shown(json!({"kind": "narration", "text": "The wolf does not move."}),
                           json!(["card: prepare_srd_creature", close]))]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Words beside the Campaign File call are not the response: the disposition settles
/// without one, Sylvia asks for the response, and only that is shown.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn words_beside_the_campaign_file_call_are_never_the_response() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let words = "Nothing durable changed; saving the disposition.";
    let close = "The trees are quiet.";
    let disposition = tool(
        "update_campaign_file",
        json!({"state_change": "unchanged",
               "state_change_summary": "The scenario adds no durable narrative facts."}),
    );
    let result = play(json!({
        "id": "beats-words-disposition", "description": "Words beside the Campaign File call are not shown.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [],
        "steps": [
            {"kind": "gm_turn", "message": "I look around.", "expect": [], "replies": [
                with_words(disposition, words),
                {"kind": "narration", "text": close}]},
            {"kind": "gm_turn", "message": "I wait.", "expect": [], "replies": [
                when_shown(json!({"kind": "narration", "text": "Nothing stirs."}), json!([close]))]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// What the Ruleset writes for the player when the GM prepares a creature, in the copy of SRD Lite
/// [`srd_lite_with_lines`] makes, and the guidance it writes for the GM beside it.
const CHOSEN_LINE: &str = "The Wolf lifts its head and scents the air.";
const GM_GUIDANCE: &str = "For the GM only: the Wolf has not eaten in days.";

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_tree(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// SRD Lite as it ships, copied into `folder`, whose `prepare_srd_creature` first writes a line for
/// the player (a `narrate` directive of style `player_facing`) and a line of guidance for the GM
/// (style `system`, as the shipped fight start writes). Its package record names the changed
/// runtime's size and hash, and the record's content root again.
fn srd_lite_with_lines(folder: &Path) -> BundledSources {
    srd_lite_with_runtime(folder, |yaml| {
        let tool = yaml.find("\n  prepare_srd_creature:\n").expect("the shipped tool");
        let effects = "\n    effects:\n";
        let at = tool + yaml[tool..].find(effects).expect("its effects") + effects.len();
        let lines = "    - narrate:\n        text: 'The {name} lifts its head and scents the air.'\n        \
                     style: player_facing\n    - narrate:\n        text: 'For the GM only: the {name} has not \
                     eaten in days.'\n        style: system\n";
        format!("{}{lines}{}", &yaml[..at], &yaml[at..])
    })
}

/// SRD Lite as it ships, copied into `folder`, whose rules `edit` changes. The package record takes the file's
/// new size and hash.
fn srd_lite_with_runtime(folder: &Path, edit: impl FnOnce(&str) -> String) -> BundledSources {
    use sha2::{Digest, Sha256};
    let root = folder.join("srd-lite");
    copy_tree(&repository().join("rulesets").join("srd-lite"), &root);
    let runtime = root.join("runtime").join("ruleset.yaml");
    let yaml = edit(&String::from_utf8(std::fs::read(&runtime).unwrap()).unwrap().replace("\r\n", "\n"));
    std::fs::write(&runtime, &yaml).unwrap();
    let record_path = root.join("package-record.json");
    let mut record: J = serde_json::from_slice(&std::fs::read(&record_path).unwrap()).unwrap();
    let file = record["files"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|file| file["path"] == "runtime/ruleset.yaml")
        .expect("the runtime's entry");
    file["bytes"] = json!(yaml.len());
    file["sha256"] = json!(format!("{:x}", Sha256::digest(yaml.as_bytes())));
    let claim = sylvia_domain::package_library::content_root_for_record(record.as_object().unwrap());
    record["content_sha256"] = json!(claim);
    std::fs::write(&record_path, serde_json::to_vec_pretty(&record).unwrap()).unwrap();
    BundledSources { srd_root: root, ..BundledSources::from_repository_root(&repository()) }
}

/// The story goes on in `character`'s campaign on SRD Lite as `edit` breaks it. Then the saved campaign is
/// opened, and the story's cards are read twice and given with the private records kept.
fn cards_on_broken_rules(id: &str, character: (J, J), edit: fn(&str) -> String) -> Option<(J, Vec<J>)> {
    use sylvia_app::authority::advancement::level_up_offers;
    use sylvia_store::{AuthorityStore, StoreHandle};
    let (participant, state) = character;
    let who = participant["id"].as_str().unwrap().to_owned();
    let mut read = None;
    let result = play_package(
        json!({
            "id": id, "description": "A card on rules with a mistake in them.", "covers": [],
            "initial_state": [{"key": "entities", "value": {who: state}},
                              {"key": "state", "value": rift_041_state()}],
            "participants": [participant], "rolls": [], "steps": [step("We walk on.", vec![wolf()], json!([committed(0)]))]
        }),
        |folder| srd_lite_with_runtime(folder, edit),
        |directory| {
            let database = directory.join("campaign.sqlite3");
            let (store, _thread) =
                StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None))
                    .unwrap();
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let cards = || runtime.block_on(level_up_offers(&store, "scenario-campaign")).unwrap();
            let (first, second) = (cards(), cards());
            assert_eq!(first, second);
            read = Some((json!(first), store.narration().mechanics_diagnostics()));
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    read
}

/// A pick on the card that a mistake in the rules wouldn't save is refused when the player presses: their
/// character stays as it was, the card still asks, and the pick can be made once the rules are mended.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_pick_on_the_card_that_would_not_be_saved_is_refused() {
    let (fighter, state) = starter_with("fighter", "bram", |data, _| {
        data.remove("weapon_masteries");
    });
    let picks = json!({"class_options": {"weapon_mastery": ["longsword"]}});
    let result = play_package(
        json!({
            "id": "missing-picks-not-saved", "description": "A pick the rules wouldn't save.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"bram": state}},
                              {"key": "state", "value": rift_041_state()}],
            "participants": [fighter], "rolls": [],
            "steps": [{"kind": "player_action", "source": {"kind": "level_up"}, "refused": true,
                       "selection": {"character": "bram", "picks": picks, "between_levels": true}, "expect": [
                {"subject": "receipt", "path": ["refused"],
                 "equals": "These rules have a mistake, so this can't be chosen now."},
                {"subject": "level_up_offers", "path": [0, "stage"], "equals": "between_levels"}
            ]}]
        }),
        |folder| {
            srd_lite_with_runtime(folder, |yaml| {
                let from = "field: weapon_masteries\n          value: _open_masteries";
                assert_eq!(yaml.matches(from).count(), 1);
                yaml.replace(from, "field: weapon_masteries\n          value: []")
            })
        },
        |directory| {
            assert_eq!(saved_sheet(directory, "bram").get("weapon_masteries"), None);
        },
    );
    let Some(steps) = result.get("steps") else { return }; // Played in another shard.
    assert_eq!(steps[0]["status"], "passed", "{}", serde_json::to_string_pretty(&result).unwrap());
    // The mistake is the only thing the scenario reports, by the pick's name.
    let faults = result["failures"].as_array().unwrap();
    assert_eq!(faults.len(), 1, "{faults:?}");
    assert_eq!(faults[0]["value"], "picks.class_options.weapon_mastery");
}

/// The card for choices outside a level says the same of itself, and names its own action.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_card_of_missing_picks_closed_by_a_broken_rule_names_the_rule_privately() {
    let fighter = starter_with("fighter", "bram", |data, _| {
        data.remove("weapon_masteries");
    });
    let read = cards_on_broken_rules("missing-picks-broken-rule", fighter, |yaml| {
        let from = "from: item.options\n        label: option.name\n        needs: if(option.need == null or option.need_held";
        assert_eq!(yaml.matches(from).count(), 1);
        yaml.replace(from, &from.replace("item.options", "definitions.no_such_table['options']"))
    });
    let Some((cards, records)) = read else { return }; // Played in another shard.
    assert_eq!(cards[0]["stage"], "between_levels", "{cards}");
    assert_eq!(cards[0]["reason"], "These rules have a mistake, so this can't be chosen now.");
    let [record] = records.as_slice() else { panic!("one record: {records:?}") };
    assert_eq!(
        (&record["tool_name"], &record["choice"]),
        (&json!("record_srd_class_options"), &json!("class_options.weapon_mastery"))
    );
}

/// A level's card that a mistake in the rules closes tells the player so in plain words. The owner's private
/// records name the rule that failed, once, so that a problem report can say it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_level_card_closed_by_a_broken_rule_names_the_rule_privately() {
    let (fighter, mut state) = starter("fighter", "bram");
    state["advancement_target"] = json!(2);
    let read = cards_on_broken_rules("level-card-broken-rule", (fighter, state), |yaml| {
        let from = "from: definitions.srd_advancement_hit_point_methods";
        assert_eq!(yaml.matches(from).count(), 1);
        yaml.replace(from, "from: definitions.no_such_table['hit_points']")
    });
    let Some((cards, records)) = read else { return }; // Played in another shard.
    let card = &cards[0];
    assert_eq!((&card["ready"], &card["findings"]), (&json!(false), &J::Null), "{card}");
    assert_eq!(card["reason"], "These rules have a mistake, so this level can't be taken.");
    assert!(!card.to_string().contains("no_such_table"), "{card}");
    let [record] = records.as_slice() else { panic!("one record: {records:?}") };
    assert_eq!(record["kind"], "level_card_rule_failed");
    assert_eq!(record["tool_name"], "level_up_character");
    let rule = record["rule"].as_str().unwrap();
    assert!(rule.contains("character_building.advancement") && rule.contains("options.from"), "{rule}");
    assert_eq!(record["choice"], "hit_points");
}

/// `prepare_srd_creature`'s line for the player, chosen by the Ruleset, is shown with its result
/// card, as a paragraph after the GM's narrated words; the GM is told it was shown, and still gets
/// the guidance written for it, which the player never sees.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_line_the_ruleset_chose_is_shown_with_its_result() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let words = "Something moves at the edge of the trees.";
    let close = "It watches you, ears flat.";
    let beat = format!("{words}\n\n{CHOSEN_LINE}");
    let mut closing =
        when_shown(json!({"kind": "narration", "text": close}), json!([beat, "card: prepare_srd_creature"]));
    closing["expect_request"]["contains"] = json!(["shown_to_player", GM_GUIDANCE]);
    let scenario = json!({
        "id": "outcome-line-shown", "description": "A line the Ruleset chose is shown with its result.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [],
        "steps": [
            {"kind": "gm_turn", "message": "I look around.", "expect": [
                {"subject": "tool_results", "path": [0, "result", "shown_to_player"], "equals": [CHOSEN_LINE]}],
             "replies": [when_shown(in_narrate(wolf(), words), json!([])), closing]},
            {"kind": "gm_turn", "message": "I wait.", "expect": [], "replies": [
                when_shown(json!({"kind": "narration", "text": "The wolf does not move."}),
                           json!([beat, "card: prepare_srd_creature", close]))]}
        ]
    });
    let result = play_package(scenario, srd_lite_with_lines, passes_startup_check);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The Ruleset's line describes what its call did, so it is shown with the call's result even when
/// the GM's own words beside the call were refused and held back.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_line_the_ruleset_chose_is_shown_beside_refused_words() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut unknown = hunter_speaks();
    unknown[1]["speaker_id"] = json!("hunter-nobody-recorded");
    unknown[1].as_object_mut().unwrap().remove("speaker_name");
    let close = "The wolf sits at the hunter's heel.";
    let scenario = json!({
        "id": "outcome-line-refused-words", "description": "A chosen line is shown beside refused words.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [],
        "steps": [
            {"kind": "gm_turn", "message": "I look around.", "expect": [
                {"subject": "tool_results", "path": [0, "result", "shown_to_player"], "equals": [CHOSEN_LINE]},
                {"subject": "tool_results", "path": [1, "result", "code"], "equals": "narrate_speaker_unknown"}],
             "replies": [
                narrated(wolf(), unknown),
                when_shown(tool("narrate", json!({"blocks": hunter_speaks()})),
                           json!([CHOSEN_LINE, "card: prepare_srd_creature"])),
                when_shown(json!({"kind": "narration", "text": close}),
                           json!([CHOSEN_LINE, "card: prepare_srd_creature", HUNTER_SHOWN]))]}
        ]
    });
    let result = play_package(scenario, srd_lite_with_lines, passes_startup_check);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Ruleset that writes no line for the player changes nothing: SRD Lite as it ships shows the
/// narrated words and the call's result card only, the GM's result says nothing was shown for it,
/// and the guidance the fight's start writes for the GM reaches the GM and is never shown.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_ruleset_without_lines_for_the_player_shows_as_before() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let words = "Something moves at the edge of the trees.";
    let start = tool(
        "start_combat_encounter_entities",
        json!({
        "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
        "second_surprised": false, "tie_winner": "first",
        "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                     body("wolf-1", [5.0, 0.0, 0.0], "beast")])]}),
    );
    let mut after_start = when_shown(
        tool("take_dodge_action", json!({"actor": "neri", "actor_state": "neri"})),
        json!([
            words,
            "card: prepare_srd_creature",
            "card: start_combat_encounter_entities",
            "card: begin_combat_turn"
        ]),
    );
    after_start["expect_request"]["contains"] = json!(["When you next emit player-facing prose"]);
    after_start["expect_request"]["omits"] = json!(["shown_to_player"]);
    let scenario = json!({
        "id": "outcome-line-none", "description": "A Ruleset without lines for the player shows as before.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
        "steps": [
            {"kind": "gm_turn", "message": "I keep my guard up against the wolf.", "stopped": true, "expect": [],
             "replies": [
                when_shown(in_narrate(wolf(), words), json!([])),
                when_shown(start, json!([words, "card: prepare_srd_creature"])),
                after_start]}
        ]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Words beside a refused call are never shown, then or later; the close is.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn words_beside_a_refused_call_are_never_shown() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let refused =
        with_words(tool("prepare_srd_creature", json!({"creature_id": "wolf-1"})), "A wolf lunges!");
    let close = "The trees are quiet.";
    let result = play(json!({
        "id": "beats-refused-hidden", "description": "Words beside a refused call are not shown.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [],
        "steps": [
            {"kind": "gm_turn", "message": "I look around.", "expect": [], "replies": [
                refused,
                when_shown(json!({"kind": "narration", "text": close}), json!([]))]},
            {"kind": "gm_turn", "message": "I wait.", "expect": [], "replies": [
                when_shown(json!({"kind": "narration", "text": "Nothing stirs."}), json!([close]))]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// What the engine carries out is shown as it is carried out, words or not: preparing the wolf,
/// then the fight's start (its map with it) and the bard's turn beginning, then her Dodge, each
/// before the GM's next request, though the GM wrote no lead-in. Her turn ends and the wolf's
/// begins; the wolf's Bite, written without words, is shown before the fight ends and before the
/// close's words. `pending_words`, when given, are written beside completing the wolf's attack.
fn fight_beats(id: &str, pending_words: Option<&str>) -> JsonMap {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let start = tool(
        "start_combat_encounter_entities",
        json!({
        "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
        "second_surprised": false, "tie_winner": "first",
        "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                     body("wolf-1", [5.0, 0.0, 0.0], "beast")])]}),
    );
    let close = "The wolf breaks off and slinks away.";
    let mut complete = tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"}));
    if let Some(words) = pending_words {
        complete = with_words(complete, words);
    }
    let mut shown = Vec::new();
    let mut then = |cards: &[&str]| {
        shown.extend(cards.iter().map(|tool| json!(format!("card: {tool}"))));
        J::Array(shown.clone())
    };
    let mut replies = vec![
        when_shown(wolf(), then(&[])),
        when_shown(start, then(&["prepare_srd_creature"])),
        when_shown(
            tool("take_dodge_action", json!({"actor": "neri", "actor_state": "neri"})),
            then(&["start_combat_encounter_entities", "begin_combat_turn"]),
        ),
        when_shown(tool("end_combat_turn", json!({})), then(&["take_dodge_action"])),
        when_shown(
            wolf_bites(json!({})),
            then(&["end_combat_turn", "advance_combat_encounter_turn", "begin_combat_turn"]),
        ),
        when_shown(complete, then(&["begin_srd_creature_attack"])),
    ];
    let mut ends = when_shown(ends_the_fight(), then(&["complete_srd_pending_action"]));
    if let Some(words) = pending_words {
        ends = told_not_shown(ends, words);
    }
    replies.extend([ends, json!({"kind": "narration", "text": close})]);
    let mut steps = vec![json!({
        "kind": "gm_turn", "message": "I keep my guard up against the wolf.", "expect": [],
        "replies": replies})];
    if pending_words.is_some() {
        // The close is shown after the results, and the words beside the call never are.
        let mut story = then(&["end_combat_encounter"]);
        story.as_array_mut().unwrap().push(json!(close));
        steps.push(json!({"kind": "gm_turn", "message": "I lower my staff.", "expect": [], "replies": [
            when_shown(json!({"kind": "narration", "text": "The clearing is still."}), story)]}));
    }
    play(json!({
        "id": id, "description": "A fight is shown as it is carried out, without lead-in words.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5},
                  {"sides": 20, "value": 1}, {"sides": 20, "value": 1}],
        "steps": steps
    }))
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_fight_and_a_monster_attack_are_shown_without_lead_in_words() {
    let result = fight_beats("beats-fight", None);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bookkeeping as a live model wrote it: the GM writes its own bookkeeping beside completing the wolf's missed
/// attack. The miss is shown as its result card, the words never are, then or after the close,
/// and the GM keeps them and is told they were not shown.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn bookkeeping_words_beside_completing_a_pending_action_are_never_shown() {
    let result = fight_beats("beats-pending-bookkeeping", Some("Miss, pending action open. Complete it."));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Where the bard ends a move she started at `destination`, read from the saved scene.
fn bard_position(directory: &Path) -> [f64; 3] {
    passes_startup_check(directory);
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let state: String = connection
        .query_row("SELECT value_json FROM campaign_state WHERE state_key = 'state'", [], |row| row.get(0))
        .unwrap();
    let state: J = serde_json::from_str(&state).unwrap();
    let bodies = state["spatial_scene"]["entities"].as_array().unwrap();
    let bard = bodies.iter().find(|body| body["id"] == "neri").unwrap();
    [0, 1, 2].map(|i| bard["position"][i].as_f64().unwrap())
}

/// The bard steps diagonally out of the wolf's reach; the wolf's Opportunity Attack misses, and
/// she stops where she left its reach. The move is cut at the reach query's own exit point, so
/// she stands on the boundary (5 ft between the two 0.8 ft boxes) to within a trillionth of a
/// foot. Start + move × the 12-decimal exit fraction could miss it by over ten times that.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_opportunity_move_stops_on_the_reach_boundary() {
    let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
    let destination = [-7.0, -27.5, 0.0];
    let mut stop = None;
    let result = play_then(
        json!({
            "id": "opportunity-cut-point",
            "description": "The companion bard steps away from a wolf, which takes its Opportunity Attack.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
            "participants": [bard],
            "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 1}],
            "steps": [{"kind": "gm_turn", "message": "I step back from the wolf.", "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
                hostile("wolf-1", "neri"),
                tool("move_srd_scene_creature", json!({"actor_state": "neri", "destination": destination})),
                tool("prepare_srd_coordinate_opportunity", json!({
                    "reactor_state": "wolf-1", "actor_can_see_target": true, "target_can_see_actor": true,
                    "take_reaction": true, "attack_ability": "strength", "attack_modifier": 4,
                    "damage_dice_count": 2, "damage_die_size": "4", "damage_modifier": 2,
                    "damage_type": "piercing"})),
                tool("resolve_opportunity_attack", json!({
                    "target_is_charmer": false, "fear_source_in_sight": false, "advantage": false,
                    "disadvantage": false})),
                tool("complete_srd_coordinate_movement", json!({"continue_movement": false})),
                ends_the_fight(),
                {"kind": "narration", "text": "The wolf snaps at empty air."}
            ], "expect": [
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "state", "path": [ENTITIES, "wolf-1", "last_reaction"], "equals": "opportunity_attack"},
                {"subject": "state", "path": [LASTING, "pending_srd_movement"], "equals": null}
            ]}]
        }),
        |directory| stop = Some(bard_position(directory)),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    let Some([x, y, z]) = stop else { return };
    // The gap between the two boxes (half-extents 0.4 each) is the wolf's 5 ft reach.
    let gap = (((x - 5.0).abs() - 0.8).max(0.0)).hypot((y.abs() - 0.8).max(0.0));
    assert!((gap - 5.0).abs() <= 1e-12, "the bard stopped {gap} ft from the wolf, at {x}, {y}, {z}");
    // On the move's own line, short of its end.
    assert!((x * destination[1] - y * destination[0]).abs() <= 1e-9 && z == 0.0 && x > destination[0]);
}

/// A wall across the yard, `height` feet tall, that stands on the ground from `at` to 1 ft east of it.
fn wall_on_the_ground(at: f64, height: f64) -> J {
    yard_wall("wall", [at, -20.0, 0.0], [at + 1.0, 20.0, height])
}

/// Neri casts Misty Step at a spot 25 ft east. A wall as tall as she is stands on the ground
/// between: she can't see the spot, stays, and keeps the slot. She sees over a low wall, and goes there.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn misty_step_stops_at_a_wall_that_stands_on_the_ground() {
    let there = json!([25.0, 0.0, 0.0]);
    let neri_is_at = |at: &J| json!({"subject": "state", "path": [LASTING, "spatial_scene", "entities", 0, "position"], "equals": at});
    let slots = |left: i64| json!({"subject": "state", "path": [ENTITIES, "neri", "resources", "spell_slot_2"], "equals": left});
    for (height, sees) in [(6.0, false), (20.0, false), (3.0, true)] {
        let id = format!("misty-step-wall-{height}");
        let result = NeriCast::new("misty_step", "", "spell_slot_2", json!({}))
            .wolf_at(-10.0)
            .wall(wall_on_the_ground(12.0, height))
            .stage(|scene| {
                scene["zones"] = json!([{"id": "daylight", "map_id": "field",
                        "shape": {"kind": "box", "min": [-60, -60, 0], "max": [60, 60, 20]},
                        "metadata": {"active": true, "plane": "material", "lighting": "bright"}}]);
            })
            .play_steps(
                &id,
                vec![step(
                    "I step to the far side.",
                    vec![
                        tool(
                            "begin_srd_spell_action",
                            json!({"spell": "misty_step", "caster": "neri", "caster_state": "neri",
                                "slot_resource": "spell_slot_2", "verbal_component_available": true,
                                "somatic_component_available": true, "material_component_available": true,
                                "travel_destination": there}),
                        ),
                        tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
                    ],
                    if sees {
                        json!([committed(1), neri_is_at(&there), slots(1)])
                    } else {
                        json!([
                            refused(0, "Misty Step needs a destination you can actually see."),
                            neri_is_at(&json!([0.0, 0.0, 0.0])),
                            slots(2)
                        ])
                    },
                )],
            );
        assert!(passed(&result), "{id}: {}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// The bard walks away from a wolf 5 ft east of her. Behind a wall on the ground, 10 ft tall,
/// the wolf doesn't see her go, and she arrives. Over a low fence it takes its Opportunity Attack, and
/// so it does when the bard is taller than the wall.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_wall_that_stands_on_the_ground_stops_an_opportunity_attack() {
    for (height, bard_height, reacts) in [(10.0, 6, false), (3.0, 6, true), (10.0, 12, true)] {
        let id = format!("opportunity-wall-{height}-{bard_height}");
        let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
        let mut bodies =
            vec![body("neri", [0.0, 0.0, 0.0], "humanoid"), body("wolf-1", [5.0, 0.0, 0.0], "beast")];
        bodies[0]["height"] = json!(bard_height);
        let mut scene = field(bodies);
        scene["geometry"] = json!([wall_on_the_ground(2.0, height)]);
        let mut replies = vec![
            wolf(),
            tool(
                "start_combat_encounter_entities",
                json!({"first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                           "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene]}),
            ),
            hostile("wolf-1", "neri"),
            tool("move_srd_scene_creature", json!({"actor_state": "neri", "destination": [-20.0, 0.0, 0.0]})),
        ];
        let mut expect = vec![committed(3)];
        if reacts {
            replies.extend([
                tool(
                    "prepare_srd_coordinate_opportunity",
                    json!({"reactor_state": "wolf-1", "actor_can_see_target": true,
                               "target_can_see_actor": true, "take_reaction": true,
                               "attack_ability": "strength", "attack_modifier": 4, "damage_dice_count": 2,
                               "damage_die_size": "4", "damage_modifier": 2, "damage_type": "piercing"}),
                ),
                tool(
                    "resolve_opportunity_attack",
                    json!({"target_is_charmer": false, "fear_source_in_sight": false,
                               "advantage": false, "disadvantage": false}),
                ),
                tool("complete_srd_coordinate_movement", json!({"continue_movement": true})),
            ]);
            expect.extend([committed(5), holds("wolf-1", "last_reaction", json!("opportunity_attack"))]);
        }
        replies.push(ends_the_fight());
        expect.push(json!({"subject": "state", "path": [LASTING, "pending_srd_movement"], "equals": null}));
        expect
            .push(json!({"subject": "state", "path": [LASTING, "spatial_scene", "entities", 0, "position"],
                               "equals": [-20.0, 0.0, 0.0]}));
        let result = play(json!({
            "id": id, "description": "The bard walks away from a wolf across what stands between.",
            "covers": [], "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
            "participants": [bard], "rolls": rolled(20, if reacts { &[15, 5, 1] } else { &[15, 5] }),
            "steps": [step("I walk away.", replies, J::Array(expect))]
        }));
        assert!(passed(&result), "{id}: {}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// The bard stabs a wolf and walks away. The wolf has a feeling about another wolf and none about the
/// bard, whom it is fighting, so it takes its Opportunity Attack.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_with_a_feeling_about_somebody_else_still_takes_its_opportunity_attack() {
    let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
    let mut other_wolf = wolf().to_string();
    other_wolf = other_wolf.replace("wolf-1", "wolf-2");
    let result = play(json!({
        "id": "opportunity-feeling-about-another",
        "description": "The companion bard stabs a wolf and walks away from it.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 15},
                  {"sides": 4, "value": 1}, {"sides": 20, "value": 1}],
        "steps": [{"kind": "gm_turn", "message": "I stab it and go.", "replies": [
            wolf(),
            serde_json::from_str::<J>(&other_wolf).unwrap(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
            bard_dagger_attack("begin_srd_character_attack", "melee", false),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
            tool("record_srd_creature_relationship",
                 json!({"actor_state": "wolf-1", "toward_state": "wolf-2", "attitude": "friendly"})),
            tool("move_srd_scene_creature", json!({"actor_state": "neri", "destination": [-20.0, 0.0, 0.0]})),
            tool("prepare_srd_coordinate_opportunity", json!({
                "reactor_state": "wolf-1", "actor_can_see_target": true, "target_can_see_actor": true,
                "take_reaction": true, "attack_ability": "strength", "attack_modifier": 4,
                "damage_dice_count": 2, "damage_die_size": "4", "damage_modifier": 2,
                "damage_type": "piercing"})),
            tool("resolve_opportunity_attack", json!({
                "target_is_charmer": false, "fear_source_in_sight": false, "advantage": false,
                "disadvantage": false})),
            tool("complete_srd_coordinate_movement", json!({"continue_movement": false})),
            ends_the_fight(),
            {"kind": "narration", "text": "The wolf snaps at her heels."}
        ], "expect": [
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            {"subject": "state", "path": [ENTITIES, "wolf-1", "last_reaction"], "equals": "opportunity_attack"},
            {"subject": "state", "path": [LASTING, "pending_srd_movement"], "equals": null}
        ]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

const COMBAT: &str = "sylvia.srd-lite.bg3.combat";

/// The wolf closes 15 ft on the Dodging bard, Bites (and misses), then circles to her other side,
/// staying within her reach. With movement left its turn stays open after the Bite, so it can still
/// move; the GM ends it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_monster_moves_attacks_and_moves_again() {
    let result = wolf_turn(
        "monster-moves-attacks-moves",
        20.0,
        vec![
            wolf_moves_to(5.0),
            wolf_bites(json!({})),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
            offered(
                tool(
                    "move_srd_scene_creature",
                    json!({"actor_state": "wolf-1", "destination": [0.0, 5.0, 0.0]}),
                ),
                &["move_srd_scene_creature", "end_combat_turn"],
                &[],
            ),
            offered(ends_the_turn(), &["end_combat_turn"], &[]),
        ],
        vec![json!({"sides": 20, "value": 1}), json!({"sides": 20, "value": 1})],
        json!([
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            {"subject": "tool_results", "path": [7, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 1, "position"],
             "equals": [0.0, 5.0, 0.0]},
            {"subject": "state", "path": [COMBAT, "active_actor"], "equals": "neri"}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The wolf uses all 40 ft of its Speed to reach the bard, then Bites (and misses). With its
/// action, attacks and movement spent and nothing else open, its turn ends by itself and the
/// bard's begins.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_monster_that_has_spent_all_its_movement_ends_its_turn_after_attacking() {
    let result = wolf_turn(
        "monster-spent-turn-ends",
        45.0,
        vec![
            wolf_moves_to(5.0),
            wolf_bites(json!({})),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
        ],
        vec![json!({"sides": 20, "value": 1}), json!({"sides": 20, "value": 1})],
        json!([
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 1, "position"],
             "equals": [5.0, 0.0, 0.0]},
            {"subject": "state", "path": [COMBAT, "active_actor"], "equals": "neri"}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// `reply` with a `narrate` call beside its call, carrying `blocks`.
fn narrated(mut reply: J, blocks: J) -> J {
    reply["narrate"] = blocks;
    reply
}

/// A beat's words as `narrate` blocks: narration, then a hunter the Campaign File has not
/// recorded, who speaks by the name the player knows.
fn hunter_speaks() -> J {
    json!([
        {"kind": "narration", "text": "A hunter steps out of the trees behind the wolf."},
        {"kind": "npc_utterance", "speaker_id": "anonymous", "speaker_name": "The hunter",
         "spoken_words": "Easy. She's mine."}
    ])
}

/// [`hunter_speaks`] as the story reads it: the narration, then the speech box.
const HUNTER_SHOWN: &str =
    "A hunter steps out of the trees behind the wolf.\n\nThe hunter: Easy. She's mine.";

/// Speech in a beat (`narrate`) is shown with the call it describes: its narration and speech box,
/// then the result card. The words written beside the call are not shown: the blocks are the
/// beat's words. The box keeps its label on the next turn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn speech_in_a_beat_is_shown_with_its_call() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let close = "The wolf sits at the hunter's heel.";
    let result = play(json!({
        "id": "beats-speech", "description": "A narrate call is shown with its call, in place of the words beside it.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [],
        "steps": [
            {"kind": "gm_turn", "message": "I look around.", "expect": [
                {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
                {"subject": "tool_results", "path": [1, "result", "status"], "equals": "accepted"}],
             "replies": [
                when_shown(narrated(with_words(wolf(), "Words written beside the call."), hunter_speaks()),
                           json!([])),
                when_shown(json!({"kind": "narration", "text": close}),
                           json!([HUNTER_SHOWN, "card: prepare_srd_creature"]))]},
            {"kind": "gm_turn", "message": "I wait.", "expect": [], "replies": [
                when_shown(json!({"kind": "narration", "text": "The hunter nods to you."}),
                           json!([HUNTER_SHOWN, "card: prepare_srd_creature", close]))]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A batch with a refused call shows none of its `narrate` words; the close is shown.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_refused_batch_shows_none_of_its_speech() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let refused = narrated(tool("prepare_srd_creature", json!({"creature_id": "wolf-1"})), hunter_speaks());
    let close = "The trees are quiet.";
    let result = play(json!({
        "id": "beats-speech-refused", "description": "A refused batch shows none of its narrate words.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [],
        "steps": [
            {"kind": "gm_turn", "message": "I look around.", "expect": [], "replies": [
                refused,
                when_shown(json!({"kind": "narration", "text": close}), json!([]))]},
            {"kind": "gm_turn", "message": "I wait.", "expect": [], "replies": [
                when_shown(json!({"kind": "narration", "text": "Nothing stirs."}), json!([close]))]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A `narrate` call refused for a speaker the campaign does not know, beside a call that was
/// carried out: the call stands and its card is shown, the words are not. The GM's `narrate` on
/// its own then shows them at once.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_refused_speaker_holds_back_only_the_words() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut unknown = hunter_speaks();
    unknown[1]["speaker_id"] = json!("hunter-nobody-recorded");
    unknown[1].as_object_mut().unwrap().remove("speaker_name");
    let close = "The wolf sits at the hunter's heel.";
    let result = play(json!({
        "id": "beats-speech-speaker", "description": "A refused speaker holds back only the words.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [],
        "steps": [
            {"kind": "gm_turn", "message": "I look around.", "expect": [
                {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
                {"subject": "tool_results", "path": [1, "result", "code"], "equals": "narrate_speaker_unknown"},
                {"subject": "tool_results", "path": [2, "result", "status"], "equals": "accepted"}],
             "replies": [
                narrated(wolf(), unknown),
                when_shown(tool("narrate", json!({"blocks": hunter_speaks()})),
                           json!(["card: prepare_srd_creature"])),
                when_shown(json!({"kind": "narration", "text": close}),
                           json!(["card: prepare_srd_creature", HUNTER_SHOWN]))]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The closing scene the GM shows first, on its own, once its decisions are done.
const CLOSING: &str = "The wolf sits at the hunter's heel, and the trees go quiet.";

/// A `narrate` call on its own showing `scene`.
fn closing_scene(scene: &str) -> J {
    tool("narrate", json!({"blocks": [{"kind": "narration", "text": scene}]}))
}

/// The Campaign File disposition after the closing scene: no words of its own.
fn wordless_disposition() -> J {
    tool(
        "update_campaign_file",
        json!({"state_change": "unchanged", "state_change_summary": "The scenario adds no durable narrative facts."}),
    )
}

/// The cards the fight round shows before its close: the wolf, the fight, the bard's turn (her
/// Dodge), then the wolf's (its move), and the bard's next turn beginning.
const FIGHT_CARDS: [&str; 11] = [
    "card: prepare_srd_creature",
    "card: start_combat_encounter_entities",
    "card: begin_combat_turn",
    "card: take_dodge_action",
    "card: end_combat_turn",
    "card: advance_combat_encounter_turn",
    "card: begin_combat_turn",
    "card: move_srd_scene_creature",
    "card: end_combat_turn",
    "card: advance_combat_encounter_turn",
    "card: begin_combat_turn",
];

/// [`FIGHT_CARDS`], then the closing scene.
fn fight_then_closing() -> J {
    fight_then(&[CLOSING])
}

/// [`FIGHT_CARDS`], then `words`.
fn fight_then(words: &[&str]) -> J {
    J::from(FIGHT_CARDS.iter().chain(words).copied().collect::<Vec<_>>())
}

/// [`fight_closed_with`] the scene [`CLOSING`].
fn closing_shown_first(id: &str, after: Vec<J>, expect: J, stopped: bool, steps: Vec<J>) -> J {
    fight_closed_with(CLOSING, id, after, expect, stopped, steps)
}

/// A fight round: the wolf is prepared, the fight starts, the bard dodges (the player's action)
/// and the wolf takes its turn, so the decision is back with the player; the GM shows `scene`
/// on its own, then `after` in the same response. `steps` follow it.
fn fight_closed_with(scene: &str, id: &str, after: Vec<J>, expect: J, stopped: bool, steps: Vec<J>) -> J {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut replies = vec![
        wolf(),
        the_fight_starts(),
        tool("take_dodge_action", json!({"actor": "neri"})),
        tool("end_combat_turn", json!({})),
        wolf_moves_to(30.0),
        tool("end_combat_turn", json!({})),
        when_shown(closing_scene(scene), json!(FIGHT_CARDS)),
    ];
    replies.extend(after);
    let mut first = json!({"kind": "gm_turn", "message": "I dodge and wait for the wolf.", "replies": replies,
                           "expect": expect});
    if stopped {
        first["stopped"] = json!(true);
    }
    let mut all = vec![first];
    all.extend(steps);
    json!({
        "id": id, "description": "The closing scene is shown before the Campaign File disposition.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [json!({"sides": 20, "value": 15}), json!({"sides": 20, "value": 5})],
        "steps": all
    })
}

/// The next turn: the story shows the closing scene once, where it was shown.
fn the_closing_scene_stays() -> J {
    json!({"kind": "gm_turn", "message": "I wait.", "expect": [], "replies": [
        when_shown(json!({"kind": "narration", "text": "The hunter nods to you."}),
                   fight_then_closing())]})
}

/// The closing scene is shown while the GM writes the Campaign File: the player reads it before
/// the disposition is asked for, and the settled disposition ends the turn with no more words.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_closing_scene_is_shown_before_its_disposition() {
    let result = play(closing_shown_first(
        "closing-first",
        vec![when_shown(wordless_disposition(), fight_then_closing())],
        json!([
            {"subject": "tool_results", "path": [6, "result", "status"], "equals": "accepted"},
            {"subject": "tool_results", "path": [7, "result", "status"], "equals": "campaign_file_unchanged"}
        ]),
        false,
        vec![the_closing_scene_stays()],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A disposition that would replace the shown closing scene is refused, nothing is shown in its
/// place, and the turn stays open until the corrected disposition settles.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_disposition_cannot_replace_the_shown_closing_scene() {
    let mut revising = wordless_disposition();
    revising["arguments"]["revised_player_facing_response"] =
        json!([{"kind": "narration", "text": "The wolf bolts into the trees."}]);
    let result = play(closing_shown_first(
        "closing-first-refused",
        vec![
            when_shown(revising, fight_then_closing()),
            when_shown(wordless_disposition(), fight_then_closing()),
        ],
        json!([
            {"subject": "tool_results", "path": [7, "result", "code"], "equals": "campaign_file_scene_already_shown"},
            {"subject": "tool_results", "path": [8, "result", "status"], "equals": "campaign_file_unchanged"}
        ]),
        false,
        vec![the_closing_scene_stays()],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Stop Session while the disposition is written leaves the closing scene in the story; after
/// Resume, the next response is told the scene as unsettled, and its disposition records it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_stop_during_the_disposition_leaves_the_closing_scene() {
    let unsettled = json!({"kind": "narration", "text": "The hunter whistles, and the wolf rises.",
        "expect_request": {"new_contains": [UNSETTLED], "contains": [CLOSING],
                           "shown": fight_then_closing()}});
    let result = play(closing_shown_first(
        "closing-first-stopped",
        Vec::new(),
        json!([{"subject": "receipt", "path": ["retry_offered"], "equals": false}]),
        true,
        vec![
            json!({"kind": "resume", "expect": []}),
            json!({"kind": "gm_turn", "message": "I follow them.", "expect": [], "replies": [unsettled]}),
            json!({"kind": "gm_turn", "message": "I wait.", "expect": [], "replies": [
                json!({"kind": "narration", "text": "The trail runs north.",
                       "expect_request": {"new_omits": [UNSETTLED]}})]}),
        ],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A closing scene that gives away the armor the bard is wearing, which the rules refuse.
const GIVEN: &str = "You shrug off your leathers and throw them over the wolf, and it goes still.";

/// The passage after it: the armor was never off.
const NOT_GIVEN: &str =
    "Or so you meant. The buckle holds, the leathers stay on you, and the wolf only blinks.";

/// The Campaign File update that records [`GIVEN`]: the bard's pack without her leathers.
fn leathers_given() -> J {
    let (_, bard) = rift_member(0, "neri", None);
    let mut kept = bard["inventory"].as_array().unwrap().clone();
    kept.retain(|name| name != "leather");
    tool(
        "update_campaign_file",
        json!({"state_change": "changed", "state_change_summary": "Neri gave her leathers away.",
               "character_updates": [{"participant_id": "neri", "expected_revision": FIGHT_CARDS.len(),
                                      "fields": {"inventory": kept}}]}),
    )
}

/// The disposition that nothing changed, with [`NOT_GIVEN`] as its passage.
fn nothing_given() -> J {
    let mut call = wordless_disposition();
    call["arguments"]["revised_player_facing_response"] = json!([{"kind": "narration", "text": NOT_GIVEN}]);
    call
}

/// The bard still wears and carries her leathers, and her pack is as it was.
fn still_has_her_leathers() -> [J; 3] {
    let (_, bard) = rift_member(0, "neri", None);
    ["inventory", "inventory_quantities", "worn_armor"]
        .map(|field| json!({"subject": "state", "path": [ENTITIES, "neri", field], "equals": bard[field]}))
}

/// The next turn: the story shows the scene, then the passage after it, once each.
fn the_passage_follows_the_scene() -> J {
    json!({"kind": "gm_turn", "message": "I wait.", "expect": still_has_her_leathers(), "replies": [
        when_shown(json!({"kind": "narration", "text": "The hunter nods to you."}),
                   fight_then(&[GIVEN, NOT_GIVEN]))]})
}

/// The player has read a closing scene, and the rules refuse the change it tells. The scene stays
/// as they read it, a passage after it says the change didn't happen, and the turn is saved.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_passage_after_the_shown_scene_says_a_refused_change_did_not_happen() {
    let mut expect = still_has_her_leathers().to_vec();
    expect.extend([
        json!({"subject": "tool_results", "path": [7, "result", "code"], "equals": "ruleset_precondition_failed"}),
        json!({"subject": "tool_results", "path": [8, "result", "status"], "equals": "campaign_file_unchanged"}),
    ]);
    let result = play(fight_closed_with(
        GIVEN,
        "closing-first-refused-by-rules",
        vec![
            when_shown(leathers_given(), fight_then(&[GIVEN])),
            when_shown(nothing_given(), fight_then(&[GIVEN])),
        ],
        J::Array(expect),
        false,
        vec![the_passage_follows_the_scene()],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A passage the GM shows at once with `narrate` after the refusal is enough: "nothing changed"
/// needs no more words, and the player reads the passage once.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_passage_shown_at_once_after_the_refusal_is_not_asked_for_again() {
    let mut expect = still_has_her_leathers().to_vec();
    expect.push(
        json!({"subject": "tool_results", "path": [9, "result", "status"], "equals": "campaign_file_unchanged"}),
    );
    let result = play(fight_closed_with(
        GIVEN,
        "closing-first-refused-then-narrated",
        vec![
            when_shown(leathers_given(), fight_then(&[GIVEN])),
            when_shown(closing_scene(NOT_GIVEN), fight_then(&[GIVEN])),
            when_shown(wordless_disposition(), fight_then(&[GIVEN, NOT_GIVEN])),
        ],
        J::Array(expect),
        false,
        vec![the_passage_follows_the_scene()],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The same when the model service fails after the refusal and the player retries: the turn picked
/// up again is told that they have read the scene, and ends with the passage after it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_retry_after_the_refusal_still_adds_the_passage_to_the_shown_scene() {
    let mut told = when_shown(nothing_given(), fight_then(&[GIVEN]));
    told["expect_request"]["new_contains"] = json!([UNSETTLED]);
    told["expect_request"]["contains"] = json!([GIVEN, "it stays as shown"]);
    let mut expect = still_has_her_leathers().to_vec();
    expect.push(json!({"subject": "receipt", "path": ["retried"], "equals": true}));
    let mut case = fight_closed_with(
        GIVEN,
        "closing-first-refused-then-retried",
        vec![when_shown(leathers_given(), fight_then(&[GIVEN])), json!({"kind": "fail"})],
        json!([
            {"subject": "tool_results", "path": [7, "result", "code"], "equals": "ruleset_precondition_failed"},
            {"subject": "receipt", "path": ["retry_offered"], "equals": true}
        ]),
        false,
        vec![
            json!({"kind": "gm_turn", "retry": true, "replies": [told], "expect": expect}),
            the_passage_follows_the_scene(),
        ],
    );
    case["steps"][0]["fails"] = json!(true);
    let result = play(case);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

// The level-up card: after an earned award, the story offers the player a level-up card
// (`level_up_offers`). She answers it (`level_up_card`) and presses its button, which takes the level
// with the Ruleset's `level_up_character` at once; nothing goes to Sylvia. Choices given in chat, and
// a companion's level, reach the same tool from Sylvia; a level for a character the player plays then
// waits for her on the engine's choice card.

/// Neri's bard spells at level 1 (`bard`) and her Magic Initiate cleric spells.
const NERI_BARD: [&str; 6] =
    ["vicious_mockery", "mage_hand", "cure_wounds", "dissonant_whispers", "sleep", "thunderwave"];
const NERI_CLERIC: [&str; 3] = ["guidance", "light", "healing_word"];

/// The player presses Neri's level-up card with `picks` answered.
fn on_neris_card(picks: J, expect: J) -> J {
    json!({"kind": "player_action", "source": {"kind": "level_up"},
           "selection": {"character": "neri", "picks": picks}, "expect": expect})
}

/// The player opens Neri's level-up card and answers it with `picks`.
fn neris_card(picks: J, expect: J) -> J {
    json!({"kind": "level_up_card", "character": "neri", "picks": picks, "expect": expect})
}

/// The player takes Neri's bard level 2 with one press on her card. Nothing is left for Execute to
/// have answered.
fn neri_takes_bard_2(bard: &[&str]) -> J {
    let mut expect = neri_is_a_level_2_bard(bard);
    expect.as_array_mut().unwrap().push(json!({"subject": "response_action", "path": [], "equals": null}));
    on_neris_card(neri_bard_2_picks(bard), expect)
}

/// The player's choices for Neri's next level, as Sylvia passes them on.
fn neri_levels(picks: J) -> J {
    tool("level_up_character", json!({"character": "neri", "character_state": "neri", "picks": picks}))
}

/// Neri's choices for bard level 2, after which she knows the bard spells `bard`: Expertise, the
/// spell that is new, the one replaced where `bard` has another in its place, fixed Hit Points.
fn neri_bard_2_picks(bard: &[&str]) -> J {
    let changed: Vec<usize> =
        (0..NERI_BARD.len()).filter(|index| !bard.contains(&NERI_BARD[*index])).collect();
    let replaced: Vec<String> = changed.iter().map(|index| format!("bard_{}", NERI_BARD[*index])).collect();
    let learned: Vec<&&str> = bard.iter().filter(|spell| !NERI_BARD.contains(spell)).collect();
    let mut picks = json!({
        "class": "bard", "hit_points": "fixed",
        "choice": {"expertise": ["performance", "persuasion"]},
        "spell_learning": {"bard_spells": learned}
    });
    if !replaced.is_empty() {
        picks["spell_replacement"] = json!({"bard_spell": replaced});
    }
    picks
}

/// Sylvia proposes Neri's bard level 2 with [`neri_bard_2_picks`].
fn neri_bard_2(bard: &[&str]) -> J {
    neri_levels(neri_bard_2_picks(bard))
}

/// Neri's bard level 2 on 0.4.2's rules, whose tool takes the finished build: Expertise and Jack of
/// All Trades, her bard spells `bard`, a third level 1 slot, fixed Hit Points.
fn neri_bard_2_by_042(bard: &[&str]) -> J {
    let prepared: Vec<&str> = bard.iter().chain(NERI_CLERIC.iter()).copied().collect();
    tool(
        "level_up_srd_character",
        json!({
            "character": "neri", "character_state": "neri", "class_id": "bard", "hp_method": "fixed",
            "choices_summary": "Bard 2: Expertise in Performance and Persuasion, Jack of All Trades, one more bard spell and a third level 1 slot.",
            "expertise": ["performance", "persuasion"],
            "build": [{
                "abilities": {"strength": 8, "dexterity": 14, "constitution": 13,
                              "intelligence": 11, "wisdom": 12, "charisma": 17},
                "skill_proficiencies": ["insight", "religion", "persuasion", "deception", "performance",
                                        "perception", "acrobatics", "investigation", "stealth"],
                "tool_proficiencies": ["calligraphers_supplies", "musical_instrument_lute",
                                       "musical_instrument_flute", "musical_instrument_drum"],
                "weapon_proficiencies": ["simple_weapons"],
                "weapon_masteries": [],
                "saving_throw_proficiencies": ["dexterity", "charisma"],
                "armor_class": 13, "speed": 30, "feature_hp_gain": 0,
                "mechanical_sources": "SRD 5.2.1 Bard class table, level 2.",
                "spellcasting": [{"source": "bard", "ability": "charisma", "spells": bard},
                                 {"source": "magic_initiate_cleric", "ability": "charisma", "spells": NERI_CLERIC}],
                "resources": [{"id": "bardic_inspiration", "maximum": 3, "source": "bard"},
                              {"id": "spell_slot_1", "maximum": 3, "source": "bard"}],
                "prepared_spells": prepared,
                "features": [{"id": "expertise", "source": "bard", "choice": "performance, persuasion"},
                             {"id": "jack_of_all_trades", "source": "bard", "choice": "none"}]
            }]
        }),
    )
}

/// The Road Refuge milestone award, which earns Neri level 2.
fn neri_earns_level_2() -> J {
    tool(
        "award_srd_advancement",
        json!({"character": "neri", "character_state": "neri", "award_id": "ra-01-road-refuge", "xp": 0,
               "evidence": "Neri and her companions drove off the wolves and reached the Road Refuge."}),
    )
}

/// The Road Refuge milestone award: Neri has earned level 2, and the story offers her a level-up
/// card open on her own class, with fixed Hit Points and what is still to choose.
fn the_road_refuge_award() -> J {
    let card = |path: J, equals: J| {
        let mut full = vec![json!(0)];
        full.extend(path.as_array().unwrap().iter().cloned());
        json!({"subject": "level_up_offers", "path": full, "equals": equals})
    };
    let class =
        |index: usize, key: &str, equals: J| card(json!(["choices", 0, "options", index, key]), equals);
    let mut expect = vec![
        json!({"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"}),
        json!({"subject": "state", "path": [ENTITIES, "neri", "advancement_target"], "equals": 2}),
        card(json!(["character"]), json!("neri")),
        card(json!(["name"]), json!("Neri Vale")),
        card(json!(["level"]), json!(1)),
        card(json!(["next_level"]), json!(2)),
        card(json!(["open"]), json!(true)),
        card(json!(["awarded_by"]), json!(["award_srd_advancement", "award_srd_party_advancement"])),
        card(json!(["choices", 0, "id"]), json!("class")),
        card(json!(["choices", 0, "default"]), json!("bard")),
        class(1, "label", json!("Bard 2")),
        class(1, "detail", json!("Expertise · Jack of All Trades")),
        class(1, "aside", json!("d8")),
        class(9, "label", json!("Sorcerer 1")),
        class(9, "detail", json!("Multiclass")),
        card(json!(["choices", 1, "id"]), json!("hit_points")),
        card(json!(["choices", 1, "options", 0, "detail"]), json!("5 + Con 1")),
        card(json!(["choices", 1, "options", 0, "aside"]), json!("+6")),
        card(json!(["choices", 1, "options", 1, "aside"]), json!("1d8 + 1")),
        card(json!(["picks"]), json!({"class": "bard", "hit_points": "fixed"})),
        card(json!(["missing"]), json!(["choice.expertise", "spell_learning.bard_spells"])),
        card(json!(["ready"]), json!(false)),
    ];
    // The multiclass gate: her Charisma 17 and Dexterity 14 open Fighter, Rogue, Sorcerer and
    // Warlock; the rest name the score they need.
    for (index, id, reason) in [
        (0, "barbarian", "Needs Strength 13."),
        (2, "cleric", "Needs Wisdom 13."),
        (3, "druid", "Needs Wisdom 13."),
        (5, "monk", "Needs Dexterity 13 and Wisdom 13."),
        (6, "paladin", "Needs Strength 13 and Charisma 13."),
        (7, "ranger", "Needs Dexterity 13 and Wisdom 13."),
        (11, "wizard", "Needs Intelligence 13."),
    ] {
        expect.push(class(index, "id", json!(id)));
        expect.push(class(index, "available", json!(false)));
        expect.push(class(index, "reason", json!(reason)));
    }
    for (index, id) in [(1, "bard"), (4, "fighter"), (8, "rogue"), (9, "sorcerer"), (10, "warlock")] {
        expect.push(class(index, "id", json!(id)));
        expect.push(class(index, "available", json!(true)));
    }
    json!({"kind": "gm_turn", "message": "We reach the Road Refuge and bar the door.", "replies": [
        neri_earns_level_2(),
        {"kind": "narration", "text": "The refuge's lamps burn low, and Neri's songs settle deeper."}
    ], "expect": expect})
}

/// The same award for an elf whose sheet has no lineage: the card asks for it too.
fn the_road_refuge_award_of_an_elf_without_a_lineage() -> J {
    let mut award = the_road_refuge_award();
    let missing = award["expect"].as_array_mut().unwrap().iter_mut();
    let missing = missing.into_iter().find(|expected| expected["path"] == json!([0, "missing"])).unwrap();
    missing["equals"].as_array_mut().unwrap().push(json!("lineage"));
    award
}

/// Sylvia proposes Neri's bard level 2: the engine asks the player to confirm, and the turn waits
/// for the answer.
fn the_level_is_proposed(step: J) -> J {
    let mut step = step;
    step["expect"] = json!([
        {"subject": "receipt", "path": ["choice", "choice_id"], "equals": "srd-level-up"},
        {"subject": "state", "path": [ENTITIES, "neri", "max_hp"], "equals": 9}
    ]);
    step
}

/// The player confirms on the engine's choice card what Sylvia proposed.
fn the_level_applies(spells: &[&str]) -> J {
    json!({"kind": "resolve_choice", "option": "apply", "expect": neri_is_a_level_2_bard(spells)})
}

/// Neri is a level 2 bard with 15 HP and three level 1 slots, and the story offers no level-up card.
fn neri_is_a_level_2_bard(spells: &[&str]) -> J {
    let prepared: Vec<&str> = spells.iter().chain(NERI_CLERIC.iter()).copied().collect();
    json!([
        {"subject": "receipt", "path": ["status"], "equals": "committed"},
        {"subject": "state", "path": [ENTITIES, "neri", "max_hp"], "equals": 15},
        {"subject": "state", "path": [ENTITIES, "neri", "hp"], "equals": 15},
        {"subject": "state", "path": [ENTITIES, "neri", "resource_maxima", "spell_slot_1"], "equals": 3},
        {"subject": "state", "path": [ENTITIES, "neri", "prepared_spells"], "equals": prepared},
        {"subject": "state", "path": [ENTITIES, "neri", "expertise_skills"], "equals": ["performance", "persuasion"]},
        {"subject": "level_up_offers", "path": [], "equals": []}
    ])
}

/// The player keeps the current level on the engine's card: nothing about Neri changes and the story
/// still offers the level.
fn the_level_is_declined() -> J {
    json!({"kind": "resolve_choice", "option": "cancel", "expect": [
        {"subject": "receipt", "path": ["status"], "equals": "committed"},
        {"subject": "state", "path": [ENTITIES, "neri", "max_hp"], "equals": 9},
        {"subject": "level_up_offers", "path": [0, "next_level"], "equals": 2}
    ]})
}

/// A Rift Awakening campaign shaped like a 0.4.1 save (its milestone advancement), Neri played by
/// the player, with `steps` after her Road Refuge award.
fn levelling(id: &str, description: &str, steps: Vec<J>) -> J {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut all = vec![the_road_refuge_award()];
    all.extend(steps);
    json!({
        "id": id, "description": description, "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}},
                          {"key": "state", "value": rift_041_state()}],
        "participants": [bard],
        "rolls": [],
        "steps": all
    })
}

/// The Game Master's level-up call with the word only the rules may give: that the player has
/// already agreed.
fn answered_for_the_player(mut call: J) -> J {
    call["arguments"]["confirmed_by_rules"] = json!(true);
    call
}

/// The Game Master can't answer the level-up question for the player. The call that claims to is
/// refused with nothing changed, and the plain call asks.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_game_master_cannot_answer_the_level_up_question() {
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let mut asks = the_level_is_proposed(json!({"kind": "gm_turn", "message": "Bard again, please.",
        "replies": [answered_for_the_player(neri_bard_2(&bard)), neri_bard_2(&bard)]}));
    asks["expect"].as_array_mut().unwrap().push(
        json!({"subject": "tool_results", "path": [0, "result", "code"], "equals": "mechanics_validation_failed"}),
    );
    let result = play(levelling(
        "level-up-answered-by-the-gm",
        "The Game Master claims the player has agreed to a level.",
        vec![asks, the_level_applies(&bard)],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The cached Story card is a copy, and must disappear when this campaign leaves active play.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_level_up_card_tracks_the_current_campaign() {
    use sylvia_app::authority::{advancement, campaign_reads::CampaignReads, lifecycle};
    use sylvia_store::{AuthorityStore, StoreHandle};

    let result = play_then(
        levelling("level-up-display", "The Story card follows the active campaign.", vec![]),
        |directory| {
            passes_startup_check(directory);
            let database = directory.join("campaign.sqlite3");
            let (store, _thread) =
                StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None))
                    .unwrap();
            let reads = CampaignReads::new(store.clone());
            let id = "scenario-campaign";
            tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
                let earned = advancement::level_up_offers(&store, id).await.unwrap();
                assert_eq!(earned[0]["next_level"], 2);
                let mut shown = reads.level_up_offers(id).await.unwrap();
                assert_eq!(shown, earned);
                shown[0].clear();
                assert_eq!(reads.level_up_offers(id).await.unwrap(), earned);
                let revision = reads.campaign_head(id).await.unwrap().state.revision;
                let session = Some("scenario-session");
                lifecycle::archive_campaign(&store, "archive", id, revision, session).await.unwrap();
                assert!(reads.level_up_offers(id).await.unwrap().is_empty());
                let archived = reads.campaign_head(id).await.unwrap().state.revision;
                lifecycle::restore_archived_campaign(&store, "restore", id, archived, session).await.unwrap();
                let restored = reads.level_up_offers(id).await.unwrap();
                assert_eq!(restored, advancement::level_up_offers(&store, id).await.unwrap());
                assert_eq!(restored[0]["next_level"], 2);
                assert_ne!(restored[0]["campaign_revision"], earned[0]["campaign_revision"]);
            });
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The card for a character of two classes who earns bard level 10 lists what the rules let her learn:
/// Magical Secrets opens the other classes' lists, and a spell her Wizard's spellbook holds is still
/// one her bard levels can learn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_level_up_card_lists_every_spell_the_level_can_bring() {
    use sylvia_app::authority::advancement;
    use sylvia_store::{AuthorityStore, StoreHandle};

    let (mut bard, mut state) =
        high_level_bard("burning_hands", ("wizard", 1, "intelligence"), "spell_slot_2");
    bard["data"]["classes"][0]["level"] = json!(9);
    bard["data"]["level"] = json!(10);
    bard["data"]["wizard_spellbook"] = json!(["burning_hands", "longstrider"]);
    state["advancement_target"] = json!(11);
    let result = play_then(
        json!({
            "id": "level-up-card-spells", "description": "The card lists every spell the level can bring.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": state}},
                              {"key": "state", "value": rift_041_state()}],
            "participants": [bard], "rolls": [],
            "steps": [step("I rest my hand on the strings.", vec![], json!([]))]
        }),
        |directory| {
            let database = directory.join("campaign.sqlite3");
            let (store, _thread) =
                StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None))
                    .unwrap();
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            let card = runtime
                .block_on(advancement::character_offer(
                    &store,
                    "scenario-campaign",
                    "neri",
                    sylvia_app::character_building::Stage::Advancement,
                    json!({"class": "bard"}),
                ))
                .unwrap();
            let choices = card["choices"].as_array().unwrap();
            let spells = choices.iter().find(|choice| choice["row"] == "bard_spells").unwrap();
            let listed = |spell: &&str| {
                spells["options"].as_array().unwrap().iter().any(|option| option["id"] == **spell)
            };
            let missing: Vec<&str> =
                ["fireball", "longstrider"].into_iter().filter(|spell| !listed(spell)).collect();
            assert!(missing.is_empty(), "the card leaves out {missing:?}");
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The OOC text of the scenario's last player message, as the session saved it.
fn last_player_ooc(directory: &Path) -> String {
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let mut messages = connection
        .prepare("SELECT content_json FROM agent_session_messages ORDER BY session_id, sequence")
        .unwrap();
    let mut last = String::new();
    for content in messages.query_map([], |row| row.get::<_, String>(0)).unwrap() {
        let content: J = serde_json::from_str(&content.unwrap()).unwrap();
        if let Some(text) = content["ooc_text"].as_str() {
            last = text.to_owned();
        }
    }
    last
}

/// `step`, whose confirmation must say `prompt` to the player.
fn offered_as(mut step: J, prompt: &str) -> J {
    step["expect"]
        .as_array_mut()
        .unwrap()
        .push(json!({"subject": "receipt", "path": ["choice", "prompt"], "equals": prompt}));
    step
}

/// The character sheet the campaign saved for `who`.
fn saved_sheet(directory: &Path, who: &str) -> J {
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let sheet: String = connection
        .query_row("SELECT data_json FROM participants WHERE participant_id = ?1", [who], |row| row.get(0))
        .unwrap();
    serde_json::from_str(&sheet).unwrap()
}

/// `who`'s saved state.
fn saved_state(directory: &Path, who: &str) -> J {
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let entities: String = connection
        .query_row("SELECT value_json FROM campaign_state WHERE state_key = 'entities'", [], |row| row.get(0))
        .unwrap();
    serde_json::from_str::<J>(&entities).unwrap()[who].clone()
}

/// The result cards the story saved, in order.
fn story_cards(directory: &Path) -> Vec<J> {
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let mut messages = connection
        .prepare(
            "SELECT content_json FROM agent_session_messages WHERE kind = 'canonical_reference' \
             ORDER BY session_id, sequence",
        )
        .unwrap();
    let mut cards = Vec::new();
    for content in messages.query_map([], |row| row.get::<_, String>(0)).unwrap() {
        let content: J = serde_json::from_str(&content.unwrap()).unwrap();
        if let Some(card) = content.pointer("/safe_payload/result/result_card") {
            cards.push(card.clone());
        }
    }
    cards
}

/// A campaign on the rules at `start` takes each of the updates `sources` gives, and then Neri earns level
/// 2. The player keeps her current level the first time Sylvia proposes it and confirms it the
/// second. Her saved sheet has the level and still matches the sheet schema the campaign's current
/// rules declare.
fn a_level_after_updates(
    id: &str,
    start: &Path,
    updates: usize,
    sources: impl FnOnce(&Path) -> Vec<BundledSources>,
) {
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let proposed = the_level_is_proposed(json!({"kind": "gm_turn",
        "message": "(OOC: Bard again: Expertise in Performance and Persuasion, and I'll learn Bane.)",
        "replies": [neri_bard_2(&bard)]}));
    let mut scenario = levelling(
        id,
        "A character gains a level after the campaign's rules were updated.",
        vec![proposed.clone(), the_level_is_declined(), proposed, the_level_applies(&bard)],
    );
    let update = [
        json!({"kind": "rules_update", "expect": [
            {"subject": "receipt", "path": ["preview", "conflicts"], "equals": []},
            {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"}]}),
        json!({"kind": "resume", "expect": []}),
    ];
    let steps = scenario["steps"].as_array_mut().unwrap();
    steps.splice(0..0, std::iter::repeat_n(update, updates).flatten());
    let archive =
        || BundledPackages::new(BundledSources::from_repository_root(start)).bundled_srd_archive().unwrap();
    let result = play_through_updates(archive, scenario, sources, |directory| {
        passes_startup_check(directory);
        let sheet = saved_sheet(directory, "neri");
        assert_eq!(sheet["level"], 2);
        let record = read_json("rulesets/srd-lite/package-record.json");
        let schema = record["participant_artifacts"][0]["schema"].as_object().unwrap();
        sylvia_domain::schema_admission::validate_json_value(&sheet, schema, "Neri after her level")
            .expect("the sheet matches the current rules");
    });
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The shipped update adds a saved character field, and a character can still gain a level.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_041_character_gains_a_level_after_the_rules_update() {
    a_level_after_updates(
        "level-up-after-update",
        &repository().join("tests/fixtures/shipped-0.4.1"),
        1,
        |_| vec![BundledSources::from_repository_root(&repository())],
    );
}

/// Two updates in a row each add a saved character field, and a character can still gain a level.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_041_character_gains_a_level_after_two_rules_updates() {
    a_level_after_updates(
        "level-up-after-two-updates",
        &repository().join("tests/fixtures/shipped-0.4.1"),
        2,
        |folder| {
            vec![
                BundledSources::from_repository_root(&repository()),
                srd_lite_with_character_field(folder, "favourite_colour", json!({"type": "string"})),
            ]
        },
    );
}

/// After a rules update that adds a saved character field, a cleric who finishes a Long Rest can still
/// change her prepared spells, which her saved sheet lists.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_041_cleric_changes_her_prepared_spells_after_the_rules_update() {
    let (cleric, state) = starter("cleric", "maren");
    let swapped = |spells: &J| -> Vec<J> {
        let swap = |spell: &J| if spell == "bless" { json!("shield_of_faith") } else { spell.clone() };
        spells.as_array().unwrap().iter().map(swap).collect()
    };
    let chosen = swapped(&cleric["data"]["spellcasting_grants"][0]["spells"]);
    let prepared = swapped(&state["prepared_spells"]);
    assert_ne!(json!(prepared), state["prepared_spells"]);
    let mut resting = rest("maren", "long");
    resting.push(tool(
        "prepare_srd_spells",
        json!({"caster": "maren", "caster_state": "maren", "source": "cleric", "spells": chosen}),
    ));
    resting.push(json!({"kind": "narration", "text": "Maren rises before dawn and prays."}));
    let result = play_from_041(json!({
        "id": "prepare-after-update",
        "description": "A 0.4.1 cleric changes her prepared spells after the rules update.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"maren": state}},
                          {"key": "state", "value": rift_041_state()}],
        "participants": [cleric], "rolls": [],
        "steps": [
            {"kind": "rules_update", "expect": [
                {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"}]},
            {"kind": "resume", "expect": []},
            {"kind": "gm_turn", "message": "I sleep the night through, then pray for Shield of Faith instead of Bless.",
             "replies": resting, "expect": [
                committed(3),
                {"subject": "state", "path": [ENTITIES, "maren", "prepared_spells"], "equals": prepared}]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// An update that only names the kind describing the character's entity in full, adding no field,
/// and a character can still gain a level.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_character_gains_a_level_after_an_update_that_names_their_entity_kind() {
    a_level_after_updates("level-up-after-kind-named", &repository(), 1, |folder| {
        vec![srd_lite_with_character(folder, |declaration| {
            declaration["entity_kind"] = json!("adventurer");
        })]
    });
}

/// Neri is a saved human, and an update's rules for making a character refuse humans. The preview has no
/// conflict and says what changes, Neri is kept as she was, and on the new rules she casts a spell and
/// gains a level.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_saved_character_the_new_creation_rules_refuse_plays_on_after_the_update() {
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let mut scenario = levelling(
        "changed-character-creation",
        "A saved character the new creation rules refuse plays on.",
        vec![neri_takes_bard_2(&bard)],
    );
    scenario["rolls"] = json!([{"sides": 8, "value": 4}, {"sides": 8, "value": 3}]);
    let sheet = scenario["participants"][0]["data"].clone();
    let saved = scenario["initial_state"][0]["value"]["neri"].clone();
    let slots = saved["resources"]["spell_slot_1"].as_i64().unwrap();
    let making = "The rules for making a character change. Characters already in this campaign stay as they are. \
                  Treat this update as one-way. Previous versions stay retained, but a return to one needs its \
                  own compatibility preview, and that preview is usually blocked. Export the campaign first if you \
                  may want the earlier rules back.";
    let before_the_level = [
        json!({"kind": "rules_update", "expect": [
            {"subject": "receipt", "path": ["preview", "conflicts"], "equals": []},
            {"subject": "receipt", "path": ["preview", "tool_changes", 0, "changed_character_creation"], "equals": 1},
            {"subject": "receipt", "path": ["preview", "recovery"], "equals": making},
            {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
            {"subject": "receipt", "path": ["state_kept"], "equals": true}]}),
        json!({"kind": "resume", "expect": []}),
        json!({"kind": "gm_turn", "message": "I cast Cure Wounds on myself.", "replies": [
            tool("cast_spell_outside_combat", json!({
                "spell": "cure_wounds", "caster": "neri", "caster_state": "neri", "target": "neri",
                "slot_resource": "spell_slot_1", "verbal_component_available": true,
                "somatic_component_available": true, "caster_can_touch_target": true,
                "target_distance": 0})),
            {"kind": "narration", "text": "Warmth flows through Neri."}
        ], "expect": [
            {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [ENTITIES, "neri", "resources", "spell_slot_1"], "equals": slots - 1}]}),
    ];
    scenario["steps"].as_array_mut().unwrap().splice(0..0, before_the_level);
    let result = play_updating_archive(
        || {
            let sources = BundledSources::from_repository_root(&repository());
            BundledPackages::new(sources).bundled_srd_archive().unwrap()
        },
        scenario,
        |folder| {
            let mut declared = J::Null;
            let sources = srd_lite_with_character(folder, |declaration| {
                let checks = declaration["initial_state_validation"]["effects"].as_array_mut().unwrap();
                checks.push(json!({"require": {"condition": "participant.species != 'Human'",
                                               "error": "Humans don't live here."}}));
                declared = declaration.clone();
            });
            let refused = verify_initial_character_state(
                &sheet,
                saved.as_object().unwrap(),
                declared["entity_state_schema"].as_object().unwrap(),
                declared["initial_state_calculations"].as_array().unwrap(),
                declared.get("initial_state_validation"),
                None,
            );
            let refusal = format!("{:?}", refused.expect_err("the new rules refuse to make this Neri"));
            assert!(refusal.contains("Humans don't live here."), "{refusal}");
            sources
        },
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// An update that changes the character sheet's own schema, here with one new optional sheet field,
/// is still stopped before anything changes.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_update_that_changes_the_sheet_schema_is_stopped() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let result = play_from_041_with(
        json!({
            "id": "update-changes-sheet", "description": "An update that changes the character sheet is stopped.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": bard_state}},
                              {"key": "state", "value": rift_041_state()}],
            "participants": [bard], "rolls": [],
            "steps": [{"kind": "rules_update", "expect": [
                {"subject": "receipt", "path": ["preview", "compatible"], "equals": false},
                {"subject": "receipt", "path": ["state_kept"], "equals": true}]}]
        }),
        |folder| {
            srd_lite_with_character(folder, |declaration| {
                declaration["schema"]["properties"]["favourite_colour"] = json!({"type": "string"});
            })
        },
        |_| {},
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The player answers the level-up card and presses it. The card says what the level gives before the
/// press; the press takes the level at once, with its result card in the story and nothing sent to
/// Sylvia. On the next turn she casts from the slot the level gave her.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_level_chosen_on_the_card_applies_with_one_press() {
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let receipt = |path: J, equals: J| json!({"subject": "receipt", "path": path, "equals": equals});
    let still_level_1 = json!({"subject": "state", "path": [ENTITIES, "neri", "max_hp"], "equals": 9});
    let gives = |maximum: J, gained: J| {
        json!([{"label": "Character", "value": "Neri Vale"}, {"label": "Level", "value": 2},
               {"label": "Maximum HP", "value": maximum}, {"label": "Maximum HP gained", "value": gained},
               {"label": "New", "value": "Expertise, Jack of All Trades"},
               {"label": "New spells", "value": "Bane"},
               {"label": "Expertise", "value": "Performance, Persuasion"},
               {"label": "Class", "value": "Bard 2"}, {"label": "Hit Dice", "value": "2 (was 1)"},
               {"label": "Level 1 spell slots", "value": "3 (was 2)"}])
    };
    let mut rolling = neri_bard_2_picks(&bard);
    rolling["hit_points"] = json!("roll");
    let mut other_class = neri_bard_2_picks(&bard);
    other_class["class"] = json!("rogue");
    // Empty when another `SYLVIA_SRD_SCENARIO_SHARD` plays the scenario.
    let mut told = None;
    let mut cards = Vec::new();
    let mut scenario = levelling(
        "level-up-card",
        "The level-up card's choices apply with one press.",
        vec![
            neris_card(
                neri_bard_2_picks(&bard),
                json!([
                    receipt(json!(["ready"]), json!(true)),
                    receipt(json!(["missing"]), json!([])),
                    receipt(json!(["gives"]), gives(json!(15), json!(6))),
                    still_level_1
                ]),
            ),
            // A rolled level shows the range; the die is only rolled by the press.
            neris_card(
                rolling,
                json!([receipt(json!(["gives"]), gives(json!("11 to 18"), json!("2 to 9"))), still_level_1]),
            ),
            // Another class keeps the answers it asks for too, such as Expertise, and drops a bard's spells.
            neris_card(
                other_class,
                json!([
                    receipt(json!(["ready"]), json!(false)),
                    receipt(
                        json!(["picks"]),
                        json!({"class": "rogue", "hit_points": "fixed",
                                                     "choice": {"expertise": ["performance", "persuasion"]}})
                    ),
                    receipt(
                        json!(["missing"]),
                        json!(["choice.languages", "choice.weapon_mastery", "choice.multiclass_skill"])
                    )
                ]),
            ),
            neri_takes_bard_2(&bard),
            step(
                "I cast Cure Wounds on myself.",
                vec![neri_cures("neri", 0)],
                json!([
                    committed(0),
                    {"subject": "state", "path": [ENTITIES, "neri", "resources", "spell_slot_1"], "equals": 2}
                ]),
            ),
        ],
    );
    scenario["rolls"] = json!(rolled(8, &[4, 3]));
    let result = play_then(scenario, |directory| {
        passes_startup_check(directory);
        told = Some(last_player_ooc(directory));
        cards = story_cards(directory);
    });
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    let Some(told) = told else { return };
    assert_eq!(told, "", "the card sends no message");
    let levels: Vec<&J> = cards.iter().filter(|card| card["title"] == "Level 2 reached").collect();
    assert_eq!(levels.len(), 1, "{cards:?}");
    let applied: Vec<J> = ["summary", "details"]
        .iter()
        .flat_map(|part| levels[0][part].as_array().unwrap())
        .map(|row| json!({"label": row["label"], "value": row["value"]}))
        .collect();
    assert_eq!(json!(applied), gives(json!(15), json!(6)), "the press applies what the card listed");
}

/// A level earned in a fight waits for its end: the story's card says why, a press changes nothing
/// and says the same, and once the fight is over the level is there to take.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_level_earned_in_a_fight_waits_for_its_end() {
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let (neri, mut neri_state) = rift_member(0, "neri", None);
    neri_state["advancement_target"] = json!(2);
    let waits = "Finish the fight before levelling up.";
    let offered =
        |key: &str, equals: J| json!({"subject": "level_up_offers", "path": [0, key], "equals": equals});
    let result = play(json!({
        "id": "level-up-in-a-fight", "description": "A level earned in a fight waits for its end.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": neri_state}},
                          {"key": "state", "value": rift_041_state()}],
        "participants": [neri], "rolls": rolled(20, &[15, 5]),
        "steps": [
            step("I square up to the wolf.", vec![
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
            ], json!([committed(1), offered("open", json!(false)), offered("waiting", json!(true)),
                      offered("reason", json!(waits)), offered("next_level", json!(2))])),
            refused_on_neris_card(neri_bard_2_picks(&bard), waits),
            step("It runs.", vec![ends_the_fight()], json!([
                committed(0), offered("open", json!(true)), offered("waiting", json!(false))])),
            neri_takes_bard_2(&bard)
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A press the level refuses with `reason`: nothing changes, and the card is still offered.
fn refused_on_neris_card(picks: J, reason: &str) -> J {
    let mut step = on_neris_card(
        picks,
        json!([
            {"subject": "receipt", "path": ["refused"], "equals": reason},
            {"subject": "state", "path": [ENTITIES, "neri", "max_hp"], "equals": 9},
            {"subject": "level_up_offers", "path": [0, "next_level"], "equals": 2}
        ]),
    );
    step["refused"] = json!(true);
    step
}

/// A player who has their Hit Points rolled learns the number once the level is theirs. Keeping the
/// current level and asking again shows the same question, and the level applies with the one roll.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_declined_level_gives_no_second_hit_point_roll() {
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let mut picks = neri_bard_2_picks(&bard);
    picks["hit_points"] = json!("roll");
    let proposed = offered_as(
        the_level_is_proposed(json!({"kind": "gm_turn",
            "message": "(OOC: Bard again. I'll roll my Hit Points.)", "replies": [neri_levels(picks)]})),
        "Neri Vale reaches level 2 (Bard 2): 1d8 + 1 HP, rolled when you apply it; Jack of All Trades; \
         Expertise: Performance, Persuasion; New Bard spells: Bane.",
    );
    let applies = json!({"kind": "resolve_choice", "option": "apply", "expect": [
        {"subject": "receipt", "path": ["status"], "equals": "committed"},
        {"subject": "receipt", "path": ["result", "result_card", "equation"],
         "equals": {"die_sides": 8, "roll": 3, "modifier": 1, "total": 4}},
        {"subject": "state", "path": [ENTITIES, "neri", "max_hp"], "equals": 13},
        {"subject": "state", "path": [ENTITIES, "neri", "hp"], "equals": 13}]});
    let mut scenario = levelling(
        "level-up-one-roll",
        "Keeping the current level gives no second Hit Point roll.",
        vec![proposed.clone(), the_level_is_declined(), proposed, applies],
    );
    // The dice of the whole scenario: a roll before the answer would leave none for the level.
    scenario["rolls"] = json!([{"sides": 8, "value": 3}]);
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A level raises current Hit Points by the gain, as it does the maximum: Neri, hurt at 4 of 9,
/// is at 10 of 15 after her bard level 2.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_level_raises_current_hit_points_by_the_gain() {
    let mut bard = NERI_BARD.to_vec();
    bard.push("bane");
    let mut scenario = levelling(
        "level-up-hurt",
        "A hurt character's level raises her current Hit Points by the gain.",
        vec![on_neris_card(
            neri_bard_2_picks(&bard),
            json!([
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "state", "path": [ENTITIES, "neri", "max_hp"], "equals": 15},
                {"subject": "state", "path": [ENTITIES, "neri", "hp"], "equals": 10}
            ]),
        )],
    );
    scenario["initial_state"][0]["value"]["neri"]["hp"] = json!(4);
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A level sets each class resource's maximum from the class table, not from the saved state:
/// Neri's save records 4 uses of Bardic Inspiration, with 1 spent; the level sets 3 (her Charisma
/// modifier) and keeps the use she spent.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_level_sets_class_resource_maxima_from_the_class_table() {
    let mut bard = NERI_BARD.to_vec();
    bard.push("bane");
    let mut scenario = levelling(
        "level-up-maxima",
        "A level sets Bardic Inspiration's maximum from Charisma, whatever the save says.",
        vec![on_neris_card(
            neri_bard_2_picks(&bard),
            json!([
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "state", "path": [ENTITIES, "neri", "resource_maxima", "bardic_inspiration"], "equals": 3},
                {"subject": "state", "path": [ENTITIES, "neri", "resources", "bardic_inspiration"], "equals": 2}
            ]),
        )],
    );
    let neri = &mut scenario["initial_state"][0]["value"]["neri"];
    neri["resource_maxima"]["bardic_inspiration"] = json!(4);
    neri["resources"]["bardic_inspiration"] = json!(3);
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Long Rest corrects each class resource's saved maximum to the class table: a level 17 fighter
/// saved with level 1's counters (Second Wind 2, no Action Surge or Indomitable) wakes with Second
/// Wind 4, Action Surge 2 and Indomitable 3, all of them full.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_long_rest_corrects_class_resource_maxima() {
    let (mut fighter, state) = starter("fighter", "bram");
    fighter["data"]["level"] = json!(17);
    fighter["data"]["classes"] = json!([{"id": "fighter", "level": 17}]);
    let counter = |resource: &str, value: i64| {
        json!([
            {"subject": "state", "path": [ENTITIES, "bram", "resource_maxima", resource], "equals": value},
            {"subject": "state", "path": [ENTITIES, "bram", "resources", resource], "equals": value}
        ])
    };
    let mut expect = vec![
        json!({"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"}),
        json!({"subject": "state", "path": [ENTITIES, "bram", "resource_maxima", "second_wind"], "equals": 4}),
    ];
    for (resource, value) in [("second_wind", 4), ("action_surge", 2), ("indomitable", 3)] {
        expect.extend(counter(resource, value).as_array().unwrap().iter().cloned());
    }
    let result = play(json!({
        "id": "rest-corrects-maxima", "description": "A Long Rest corrects a level 17 fighter's class counters.",
        "covers": [], "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [fighter], "rolls": [],
        "steps": [
            {"kind": "gm_turn", "message": "I sleep at the inn.", "replies": [
                tool("begin_srd_rest", json!({"target_state": "bram", "kind": "long", "activity": "sleep"})),
                tool("advance_srd_lasting_time", json!({"elapsed_rounds": 4800})),
                tool("complete_srd_rest", json!({"target_state": "bram", "target_character": "bram"})),
                {"kind": "narration", "text": "Bram wakes at the inn."}
            ], "expect": expect}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The player gives her choices in chat instead. The same tool applies them, with a
/// question to her first, and no card text is written for her.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_level_chosen_in_chat_applies_after_the_players_confirmation() {
    let mut bard = NERI_BARD.to_vec();
    bard.push("bane");
    // Empty when another `SYLVIA_SRD_SCENARIO_SHARD` plays the scenario.
    let mut ooc = None;
    let result = play_then(
        levelling(
            "level-up-chat",
            "Level-up choices given in chat apply the same way.",
            vec![
                offered_as(
                    the_level_is_proposed(json!({"kind": "gm_turn",
                    "message": "(OOC: I'll stay a bard. Expertise in Performance and Persuasion, and I'll learn Bane.)",
                    "replies": [neri_bard_2(&bard)]})),
                    "Neri Vale reaches level 2 (Bard 2): +6 HP (15 total); Jack of All Trades; Expertise: \
                     Performance, Persuasion; New Bard spells: Bane.",
                ),
                the_level_applies(&bard),
            ],
        ),
        |directory| {
            passes_startup_check(directory);
            ooc = Some(last_player_ooc(directory));
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    let Some(ooc) = ooc else { return };
    assert_eq!(ooc, "", "a chat message carries no card text");
}

/// A level that grants Expertise needs its picks: Sylvia's first proposal leaves them out and is
/// refused with how many to give and from which skills; with them, the level applies and records
/// them.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_bard_level_two_needs_its_expertise_picks() {
    let mut bard = NERI_BARD.to_vec();
    bard.push("bane");
    let mut without = neri_bard_2_picks(&bard);
    without.as_object_mut().unwrap().remove("choice");
    let result = play(levelling(
        "level-up-expertise",
        "A bard level 2 without its Expertise picks is refused, then applies with them.",
        vec![
            json!({"kind": "gm_turn", "message": "(OOC: I'll stay a bard and learn Bane.)", "replies": [
                neri_levels(without),
                {"kind": "narration", "text": "(OOC: Which two skills do you want Expertise in?)"}
            ], "expect": [
                {"subject": "tool_results", "path": [0, "result", "reason"], "equals": "Still to choose: Expertise."},
                {"subject": "tool_results", "path": [0, "result", "reasons", 3], "equals":
                 "choice.expertise: a list of 2 of insight, religion, persuasion, deception, performance, \
                  perception, acrobatics, investigation, stealth."},
                {"subject": "state", "path": [ENTITIES, "neri", "max_hp"], "equals": 9}]}),
            the_level_is_proposed(json!({"kind": "gm_turn",
            "message": "(OOC: Performance and Persuasion.)", "replies": [neri_bard_2(&bard)]})),
            the_level_applies(&bard),
        ],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A press the rules refuse changes nothing and says what is wrong, and the card is still offered: a
/// locked class, a spell the level can't bring, picks missing.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_refused_press_on_the_level_up_card_says_why_and_changes_nothing() {
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let mut fireball = neri_bard_2_picks(&bard);
    fireball["spell_learning"] = json!({"bard_spells": ["fireball"]});
    let result = play(levelling(
        "level-up-refused",
        "Refused presses on the level-up card change nothing.",
        vec![
            refused_on_neris_card(json!({"class": "wizard"}), "Class: Needs Intelligence 13."),
            refused_on_neris_card(
                fireball,
                "New Bard spells: 'fireball' isn't one of the options for New Bard spells.",
            ),
            refused_on_neris_card(
                json!({"class": "bard", "hit_points": "fixed"}),
                "Still to choose: Expertise, New Bard spells.",
            ),
            neri_takes_bard_2(&bard),
        ],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A companion's level waits on a card of its own, marked as a companion's, and the player's one press
/// takes it without the Game Master proposing anything.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_player_takes_a_companions_level_on_its_card() {
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let mut scenario = with_a_companion(
        "level-up-companion-card",
        "The player takes a companion's level on its own card.",
        vec![neri_takes_bard_2(&bard)],
    );
    scenario["steps"][0]["expect"].as_array_mut().unwrap().extend(
        [("character", json!("neri")), ("played", json!(false)), ("open", json!(true))]
            .map(|(key, equals)| json!({"subject": "level_up_offers", "path": [0, key], "equals": equals})),
    );
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Fighter's three companions are four levels behind. Each one's card lists every pick for levels 2
/// to 5, and taking them gives exactly what it listed. The Barbarian's weapon mastery at level 4 is the
/// player's own pick, made on the same card.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_party_levels_on_the_recommended_choices() {
    use sylvia_app::authority::advancement;
    use sylvia_store::{AuthorityStore, StoreHandle};

    // Each companion's class and id. An input whose text is an entity's id is read as that entity.
    const COMPANIONS: [(&str, &str); 3] = [("cleric", "ada"), ("barbarian", "wren"), ("wizard", "odo")];
    let party = |id: &str, steps: Vec<J>| {
        let (hero, hero_state) = starter("fighter", "hero");
        let (mut participants, mut entities) = (vec![hero], json!({"hero": hero_state}));
        for (class, id) in COMPANIONS {
            let (mut participant, mut state) = starter(class, id);
            participant["data"]["party_role"] = json!("companion");
            state["advancement_target"] = json!(5);
            participants.push(participant);
            entities[id] = state;
        }
        let mut campaign = rift_041_state();
        campaign["advancement"]["maximum_level"] = json!(20);
        json!({
            "id": id, "description": "Three companions take their levels on the recommended choices.", "covers": [],
            "initial_state": [{"key": "entities", "value": entities}, {"key": "state", "value": campaign}],
            "participants": participants, "rolls": [], "steps": steps
        })
    };
    let mut listed = Vec::new();
    let waiting = play_then(party("recommended-levels", vec![]), |directory| {
        let database = directory.join("campaign.sqlite3");
        let (store, _thread) =
            StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        for (class, companion) in COMPANIONS {
            let read = |given: J| {
                let read = advancement::recommended_levels(&store, "scenario-campaign", companion, given);
                runtime.block_on(read).unwrap()
            };
            let mut plan = read(json!({}));
            if class == "barbarian" {
                let left = &plan["left"];
                assert_eq!((&left["next_level"], &left["refused"]), (&json!(4), &J::Null), "{left}");
                assert_eq!(plan["levels"].as_array().unwrap().len(), 2);
                let yours = left["yours"].as_array().unwrap();
                assert_eq!(yours.len(), 1, "{yours:?}");
                let (choice, row) = (yours[0]["id"].as_str().unwrap(), yours[0]["row"].as_str().unwrap());
                let first = &yours[0]["options"][0]["id"];
                let answer = if yours[0]["pick"] == "many" { json!([first]) } else { first.clone() };
                plan = read(json!({"4": {choice: {row: answer}}}));
                let own = plan["levels"][2]["choices"].as_array().unwrap().iter();
                assert_eq!(own.filter(|choice| choice["from"] == "player").count(), 1);
            }
            let kept = store.narration().mechanics_diagnostics();
            assert_eq!(plan["left"], J::Null, "{companion}: {:?}\n{kept:?}", plan["left"]);
            let levels = plan["levels"].as_array().unwrap();
            let reached: Vec<_> = levels.iter().map(|level| level["next_level"].clone()).collect();
            assert_eq!(reached, [2, 3, 4, 5], "{companion}");
            // Every pick is shown by its name: the player never reads an id.
            let names = levels.iter().flat_map(|level| level["choices"].as_array().unwrap());
            for name in names.flat_map(|choice| choice["options"].as_array().unwrap()) {
                assert!(!name.as_str().unwrap().contains('_'), "{companion}: {name}");
            }
            listed.extend(levels.iter().map(|level| (companion, level.clone())));
        }
    });
    assert!(passed(&waiting), "{}", serde_json::to_string_pretty(&waiting).unwrap());
    if listed.is_empty() {
        return; // Played in another shard.
    }
    let presses = listed.iter().map(|(companion, level)| {
        json!({"kind": "player_action", "source": {"kind": "level_up"},
               "selection": {"character": companion, "picks": level["picks"]},
               "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}]})
    });
    let taken = play_then(party("recommended-levels", presses.collect()), |directory| {
        let rows = |card: &J| {
            let part = |part: &str| card[part].as_array().cloned().unwrap_or_default();
            let rows = [part("summary"), part("details")].concat();
            rows.iter().map(|row| json!({"label": row["label"], "value": row["value"]})).collect::<Vec<_>>()
        };
        let cards = story_cards(directory);
        assert_eq!(cards.len(), listed.len());
        for ((companion, level), card) in listed.iter().zip(&cards) {
            assert_eq!(json!(rows(card)), level["gives"], "{companion} {}", level["next_level"]);
        }
        for (class, companion) in COMPANIONS {
            assert_eq!(saved_sheet(directory, companion)["level"], 5, "{companion}");
            // The levels add to what the companion had: no spell is given up for a recommended one.
            let had = starter(class, companion).1["prepared_spells"].as_array().cloned();
            let has = saved_state(directory, companion)["prepared_spells"].clone();
            let lost: Vec<_> =
                had.iter().flatten().filter(|spell| !has.as_array().unwrap().contains(spell)).collect();
            assert!(lost.is_empty(), "{companion} gave up {lost:?}");
        }
        let cleric = saved_state(directory, "ada")["prepared_spells"].clone();
        for spell in ["bless", "cure_wounds", "healing_word"] {
            assert!(cleric.as_array().unwrap().contains(&json!(spell)), "{spell}: {cleric}");
        }
        passes_startup_check(directory);
    });
    assert!(passed(&taken), "{}", serde_json::to_string_pretty(&taken).unwrap());
}

/// The starter Fighter with `style`, holding `main_hand` and `off_hand` in the weapon set `active`.
fn styled_fighter(style: &str, active: &str, main_hand: &str, off_hand: &str) -> (J, J) {
    starter_with("fighter", "bram", |data, state| {
        data["fighting_styles"] = json!([{"source": "fighter", "style": style}]);
        for weapon in [main_hand, off_hand] {
            let carried = state["inventory"].as_array_mut().unwrap();
            if !carried.contains(&json!(weapon)) {
                carried.push(json!(weapon));
                state["inventory_quantities"][weapon] = json!(1);
            }
        }
        state["weapon_sets"]["active_set"] = json!(active);
        state["weapon_sets"][active] = json!({"main_hand": main_hand, "off_hand": off_hand});
    })
}

/// That Fighter wins Initiative beside the sturdy wolf, then come `turns` and `rolls`.
fn a_style_is_used(style: &str, fighter: (J, J), turns: Vec<J>, rolls: Vec<J>, expect: J) {
    let (character, state) = fighter;
    let rolls = [rolled(20, &[15, 5]), rolls].concat();
    let result = play(json!({
        "id": format!("recommended-style-{style}"), "description": "A recommended Fighting Style, used.",
        "covers": [], "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [character], "rolls": rolls,
        "steps": [step("I face the wolf.", [bram_meets_the_wolf(), turns].concat(), expect)]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// `extra` adds to Bram's plain swing or replaces its inputs.
fn bram_attacks(extra: J) -> J {
    let mut attack = bram_swings_at_wolf();
    for (key, value) in extra.as_object().unwrap() {
        attack["arguments"][key] = value.clone();
    }
    attack
}

/// Archery: a 6 and the bow's +4 reach the wolf's Armor Class of 12 with the style's +2. Beside the wolf a
/// shot has Disadvantage, so the 6 counts.
fn archery_is_used() {
    let shot = json!({"weapon": "shortbow", "attack_mode": "ranged", "attack_ability": "dexterity",
                      "disadvantage": true, "wielding_two_handed": true});
    a_style_is_used(
        "archery",
        styled_fighter("archery", "ranged", "shortbow", "shortbow"),
        vec![bram_attacks(shot)],
        [rolled(20, &[19, 6]), rolled(6, &[4])].concat(),
        json!([committed(2), wolf_hp(34)]),
    );
}

/// Great Weapon Fighting: a greatsword's 1 and 2 each count as 3, and Strength adds 3.
fn great_weapon_fighting_is_used() {
    a_style_is_used(
        "great_weapon_fighting",
        styled_fighter("great_weapon_fighting", "melee", "greatsword", "greatsword"),
        vec![bram_attacks(json!({"weapon": "greatsword", "wielding_two_handed": true}))],
        [rolled(20, &[15]), rolled(6, &[1, 2])].concat(),
        json!([committed(2), wolf_hp(31)]),
    );
}

/// Two-Weapon Fighting: the Light weapon's Bonus Action attack adds Strength too, so both hits deal 4 + 3.
fn two_weapon_fighting_is_used() {
    let one_handed = |weapon: &str, hand: &str, sequence: &str| {
        bram_attacks(json!({"weapon": weapon, "weapon_hand": hand, "attack_sequence": sequence,
                            "wielding_two_handed": false}))
    };
    let mut second = one_handed("scimitar", "off", "light_bonus");
    second["tool"] = json!("resolve_combat_attack_followup");
    a_style_is_used(
        "two_weapon_fighting",
        styled_fighter("two_weapon_fighting", "melee", "shortsword", "scimitar"),
        vec![one_handed("shortsword", "main", "primary"), second],
        [rolled(20, &[15]), rolled(6, &[4]), rolled(20, &[15]), rolled(6, &[4])].concat(),
        json!([committed(2), committed(3), wolf_hp(26)]),
    );
}

/// Defense: the wolf's 12 + 4 hits chain mail's 16 and misses the 17 the style makes of it.
fn defense_is_used() {
    a_style_is_used(
        "defense",
        styled_fighter("defense", "melee", "greatsword", "greatsword"),
        vec![
            ends_the_turn(),
            wolf_bites(json!({"target": "bram"})),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
            ends_the_fight(),
        ],
        rolled(20, &[12]),
        json!([committed(3), holds("bram", "hp", json!(12))]),
    );
}

/// An Order's armor training: its `class` casts in `armor`, which stops a spell for the untrained. Healing
/// Word gives back 2 + 2 + 3 Hit Points.
fn an_orders_armor_is_worn(class: &str, armor: &str) {
    let (character, mut state) = starter_with(class, "bram", |_, state| {
        state["inventory"].as_array_mut().unwrap().push(json!(armor));
        state["inventory_quantities"][armor] = json!(1);
        state["worn_armor"] = json!({"armor_type": armor, "inventory_item": armor, "magic_bonus": 0});
    });
    state["hp"] = json!(1);
    let mut opening = bram_meets_the_wolf();
    opening.push(json!({"kind": "narration", "text": "The wolf bares its teeth."}));
    let rolls = [rolled(20, &[15, 5]), rolled(4, &[2, 2])].concat();
    let result = play(json!({
        "id": format!("recommended-order-{class}"), "description": "A recommended Order's armor, worn to cast.",
        "covers": [], "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [character], "rolls": rolls,
        "steps": [
            {"kind": "gm_turn", "message": "I face the wolf.", "replies": opening, "expect": [committed(1)]},
            {"kind": "player_action", "confirm": true,
             "source": {"kind": "panel", "surface_id": "srd-coordinate-map", "action_id": "cast-spell"},
             "selection": {"map_revision": 1, "actor": "bram", "spell": "healing_word", "slot": "spell_slot_1",
                           "target": "bram"},
             "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"},
                        holds("bram", "hp", json!(8))]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The ready-made Warlock's level 2 on the recommended choices is Lessons of the First Ones twice, and both
/// feats work. Skilled's three skills are on the sheet and one adds its bonus to a check. Magic Initiate's two
/// cantrips hit on a 7 with Charisma's +5 (Intelligence would miss), and its spell is cast once for nothing,
/// then with a slot.
fn both_lessons_are_used() {
    let rules = character_rules();
    let member = veya_with_eldritch_mind();
    let mut waiting =
        Character { data: member.0["data"].clone(), state: member.1.clone(), ..rules.blank_character() };
    waiting.state["advancement_target"] = json!(2);
    let level = rules.recommend(Stage::Advancement, &waiting, &json!({}), &levels_to_20()).card;
    assert!(level.missing.is_empty(), "{:?}", level.missing);
    assert_eq!(
        level.picks["option_learning"]["eldritch_invocations"],
        json!(["lessons_of_the_first_ones_skilled", "lessons_of_the_first_ones_magic_initiate"])
    );
    let (warlock, state) = levelled_by(&rules, member, &[level.picks]);
    let skills = warlock["data"]["skill_proficiencies"].as_array().unwrap();
    for skill in ["athletics", "survival", "intimidation"] {
        assert!(skills.contains(&json!(skill)), "{skill}: {skills:?}");
    }
    let initiate = json!({"source": "magic_initiate_wizard", "ability": "charisma",
                          "spells": ["ray_of_frost", "shocking_grasp", "magic_missile"]});
    let grants = warlock["data"]["spellcasting_grants"].as_array().unwrap();
    assert!(grants.contains(&initiate), "{grants:?}");

    let casts = |spell: &str, slot: &str, distance: i64| {
        tool(
            "cast_spell_outside_combat",
            json!({"spell": spell, "caster": "veya", "caster_state": "veya", "target": "wolf-1",
                   "spell_grant": "magic_initiate_wizard", "slot_resource": slot, "target_distance": distance,
                   "caster_can_see_target": true, "target_can_see_caster": true,
                   "caster_can_touch_target": distance == 5, "enemy_within_5_feet": false,
                   "verbal_component_available": true, "somatic_component_available": true}),
        )
    };
    let slots = |left: i64| slot_is("veya", "resources", "spell_slot_1", left);
    let bonus = json!({"label": "Proficiency modifier", "value": 2, "emphasis": false});
    let rolls =
        [rolled(20, &[10, 7]), rolled(8, &[5]), rolled(20, &[7]), rolled(8, &[5]), rolled(4, &[2; 6])]
            .concat();
    let result = play(json!({
        "id": "recommended-warlock-lessons", "description": "A Warlock uses two feats the First Ones taught.",
        "covers": [], "initial_state": [{"key": "entities", "value": {"veya": state}}],
        "participants": [warlock],
        "rolls": rolls,
        "steps": [
            step("I stare the wolf down.", vec![
                sturdy_wolf(),
                tool("d20_test", json!({"actor": "veya", "actor_state": "veya", "ability": "charisma",
                                        "kind": "ability_check", "skill": "intimidation", "target_number": 10,
                                        "circumstantial_modifier": 0, "advantage": false, "disadvantage": false})),
            ], json!([committed(1), {"subject": "tool_results", "path": [1, "result", "result", "result_card",
                                                                       "details", 2], "equals": bonus}])),
            step("Frost, then a shock.", vec![
                casts("ray_of_frost", "cantrip", 30), casts("shocking_grasp", "cantrip", 5),
            ], json!([committed(0), committed(1), wolf_hp(30)])),
            step("Three darts, and three more.", vec![
                casts("magic_missile", "feature", 30),
                casts("magic_missile", "feature", 30),
                casts("magic_missile", "spell_slot_1", 30),
            ], json!([committed(0), refused(1, "No feature use remains until a Long Rest."), committed(2), wolf_hp(12), slots(1)]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Each option the rules recommend that changes what a character can do does it in play. The app's
/// `every_recommended_spell_can_be_cast` casts the spells, and holds `played` to the lists.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn every_recommended_option_is_used() {
    const USED: [(&str, fn()); 9] = [
        ("defense", defense_is_used),
        ("archery", archery_is_used),
        ("great_weapon_fighting", great_weapon_fighting_is_used),
        ("two_weapon_fighting", two_weapon_fighting_is_used),
        ("protector", || an_orders_armor_is_worn("cleric", "chain_mail")),
        ("warden", || an_orders_armor_is_worn("druid", "chain_shirt")),
        ("eldritch_mind", a_warlock_with_eldritch_mind_keeps_hex),
        ("lessons_of_the_first_ones_skilled", both_lessons_are_used),
        ("lessons_of_the_first_ones_alert", a_warlock_companion_learns_two_lessons_with_a_level),
    ];
    let vectors = read_json("crates/sylvia-app/tests/vectors/recommended_spells.json");
    let used: Vec<&str> = USED.iter().map(|(option, _)| *option).collect();
    assert_eq!(vectors["played"], json!(used));
    for (_, option) in USED {
        option();
    }
}

/// The multiclass gate in chat: if Sylvia proposes a class Neri can't take, the engine
/// refuses it (Intelligence 11 can't open Wizard), and nothing waits for the player.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_multiclass_gate_refuses_a_class_the_character_cant_take() {
    let wizard = neri_levels(json!({"class": "wizard"}));
    let result = play(levelling(
        "level-up-gate",
        "The multiclass gate refuses Wizard.",
        vec![json!({"kind": "gm_turn", "message": "(OOC: Can Neri take a level of wizard?)", "replies": [
            wizard,
            {"kind": "narration", "text": "(OOC: Neri needs Intelligence 13 to take Wizard; her 11 isn't enough.)"}
        ], "expect": [
            {"subject": "tool_results", "path": [0, "result", "reason"],
             "equals": "Class: Needs Intelligence 13."},
            {"subject": "state", "path": [ENTITIES, "neri", "max_hp"], "equals": 9},
            {"subject": "level_up_offers", "path": [0, "choices", 0, "options", 11, "reason"], "equals": "Needs Intelligence 13."}]})],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Spells: the card replaces a known bard spell (Sleep for Command) and learns Bane, and the level
/// prepares exactly the new list.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_level_up_card_replaces_a_spell_and_learns_one() {
    let bard = [
        "vicious_mockery",
        "mage_hand",
        "cure_wounds",
        "dissonant_whispers",
        "thunderwave",
        "command",
        "bane",
    ];
    let result = play_then(
        levelling(
            "level-up-spells",
            "A level-up card's spell replacement applies.",
            vec![neri_takes_bard_2(&bard)],
        ),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A campaign on rules without a level due to show (SRD Lite 0.3.29 as 0.4.1 shipped it: no
/// `advancement` in its decision boundary) offers no card after an earned award, and nothing errors;
/// levelling stays with chat. Once it takes the bundled rules update, the card appears.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn older_rules_offer_no_level_up_card_until_the_update() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut award = the_road_refuge_award();
    award["expect"] = json!([
        {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
        {"subject": "level_up_offers", "path": [], "equals": []}]);
    let result = play_from_041(json!({
        "id": "level-up-older-rules", "description": "Older rules offer no level-up card.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}},
                          {"key": "state", "value": rift_041_state()}],
        "participants": [bard],
        "rolls": [],
        "steps": [
            award,
            {"kind": "rules_update", "expect": [
                {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
                {"subject": "receipt", "path": ["state_kept"], "equals": true},
                {"subject": "level_up_offers", "path": [0, "next_level"], "equals": 2}]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The `summary` rows of the card the `index`th tool result shows (the scenario's `tool_results`).
fn card_summary(index: usize, rows: J) -> J {
    json!({"subject": "tool_results", "path": [index, "result", "result", "result_card", "summary"], "equals": rows})
}

/// A weapon attack's card names the target's Armor Class beside its roll: the wolf's AC 12.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_weapon_attack_card_shows_the_target_ac() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let result = play(json!({
        "id": "target-ac-weapon", "description": "The bard stabs the wolf; the card shows its AC.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 15},
                  {"sides": 4, "value": 3}],
        "steps": [{"kind": "gm_turn", "message": "I go for the wolf with my dagger.", "replies": [
            wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
            tool("resolve_combat_attack", json!({
                "actor": "neri", "target": "wolf-1", "attack_sequence": "primary", "use_graze_on_miss": false,
                "attack_mode": "melee", "attack_ability": "dexterity", "mounted": false,
                "circumstantial_modifier": 0, "advantage": false, "disadvantage": false,
                "target_is_charmer": false, "fear_source_in_sight": false})),
            ends_the_fight(),
            {"kind": "narration", "text": "The dagger flashes."}
        ], "expect": [card_summary(2, json!([
            {"label": "Outcome", "value": "Hit", "emphasis": true},
            {"label": "Actor", "value": "Neri Vale", "emphasis": false},
            {"label": "Target", "value": "Wolf", "emphasis": false},
            {"label": "Target AC", "value": 12, "emphasis": false},
            {"label": "Weapon", "value": "Dagger", "emphasis": false},
            {"label": "Attack", "value": "Melee", "emphasis": false},
            {"label": "Damage", "value": 5, "emphasis": true}]))]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A monster's attack card names its target's Armor Class and what the hit does: the wolf's Bite against
/// the bard.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_monster_attack_card_shows_the_target_ac() {
    let result = wolf_turn(
        "target-ac-bite",
        5.0,
        vec![
            wolf_bites(json!({})),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
            ends_the_fight(),
        ],
        vec![
            json!({"sides": 20, "value": 15}),
            json!({"sides": 20, "value": 14}),
            json!({"sides": 6, "value": 5}),
        ],
        json!([card_summary(
            5,
            json!([
            {"label": "Outcome", "value": "Hit", "emphasis": false},
            {"label": "Damage", "value": "Damage 7.", "emphasis": false},
            {"label": "Attack roll", "value": "hit", "emphasis": false,
             "equation": {"die_sides": 20, "roll": 14, "modifier": 4, "total": 18}},
            {"label": "Target AC", "value": 13, "emphasis": false},
            {"label": "What the hit does", "value": ["Prone"], "emphasis": false}])
        )]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// An Opportunity Attack's card names its target's Armor Class, on a miss too.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_opportunity_attack_card_shows_the_target_ac() {
    let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
    let result = play(json!({
        "id": "target-ac-opportunity",
        "description": "The companion bard steps away from a wolf, which takes its Opportunity Attack.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 1}],
        "steps": [{"kind": "gm_turn", "message": "I step back from the wolf.", "replies": [
            wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
            hostile("wolf-1", "neri"),
            tool("move_srd_scene_creature", json!({"actor_state": "neri", "destination": [-7.0, -27.5, 0.0]})),
            tool("prepare_srd_coordinate_opportunity", json!({
                "reactor_state": "wolf-1", "actor_can_see_target": true, "target_can_see_actor": true,
                "take_reaction": true, "attack_ability": "strength", "attack_modifier": 4,
                "damage_dice_count": 2, "damage_die_size": "4", "damage_modifier": 2,
                "damage_type": "piercing"})),
            tool("resolve_opportunity_attack", json!({
                "target_is_charmer": false, "fear_source_in_sight": false, "advantage": false,
                "disadvantage": false})),
            tool("complete_srd_coordinate_movement", json!({"continue_movement": false})),
            ends_the_fight(),
            {"kind": "narration", "text": "The wolf snaps at empty air."}
        ], "expect": [card_summary(5, json!([
            {"label": "Outcome", "value": "Miss", "emphasis": true},
            {"label": "Actor", "value": "Wolf", "emphasis": false},
            {"label": "Target", "value": "Neri Vale", "emphasis": false},
            {"label": "Target AC", "value": 13, "emphasis": false},
            {"label": "Damage", "value": 0, "emphasis": true}]))]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A spell attack's card names its target's Armor Class: the cleric's Guiding Bolt at the wolf.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_spell_attack_card_shows_the_target_ac() {
    let (oren, oren_state) = ready_member("last-cart-through", 1, "oren", Some("player_character"));
    let result = play(json!({
        "id": "target-ac-spell", "description": "The cleric casts Guiding Bolt at the wolf.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"oren": oren_state}}],
        "participants": [oren],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 15},
                  {"sides": 6, "value": 3}, {"sides": 6, "value": 3}, {"sides": 6, "value": 3},
                  {"sides": 6, "value": 3}],
        "steps": [{"kind": "gm_turn", "message": "I call down a bolt of light on the wolf.", "replies": [
            wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "oren", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("oren", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [25.0, 0.0, 0.0], "beast")])]})),
            tool("cast_spell", json!({
                "spell": "guiding_bolt", "caster": "oren", "caster_state": "oren", "target": "wolf-1",
                "slot_resource": "spell_slot_1", "verbal_component_available": true,
                "somatic_component_available": true})),
            ends_the_fight(),
            {"kind": "narration", "text": "Light strikes the wolf."}
        ], "expect": [
            {"subject": "tool_results", "path": [2, "result", "result", "result_card", "summary", 6],
             "equals": {"label": "Wolf", "value": "Hit; damage 11", "emphasis": false}},
            {"subject": "tool_results", "path": [2, "result", "result", "result_card", "summary", 7],
             "equals": {"label": "Target AC", "value": 12, "emphasis": false}}]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The continuation record's line when the player has seen results in a fight with no words since
/// the GM's last words.
const UNWORDED: &str = "The player has been shown results since your last words without any words from you";
/// Its line when a GM-controlled actor acts in a fight.
const GM_ACTOR: &str = "A GM-controlled actor acts now";

/// `reply`, whose request must carry `carries` and must not carry `omits`. The request history
/// is append-only, so a line an earlier round was sent stays in it: a line is checked absent only
/// up to the round it may first appear in.
fn asked(mut reply: J, carries: &[&str], omits: &[&str]) -> J {
    reply["expect_request"] = json!({"contains": carries, "omits": omits});
    reply
}

/// `reply` with `words` shown beside its call, as one narration block in a `narrate` call: words
/// beside calls outside `narrate` are never shown.
fn in_narrate(reply: J, words: &str) -> J {
    narrated(reply, json!([{"kind": "narration", "text": words}]))
}

/// The bard and the wolf, 45 ft apart, in a fight the GM's `replies` play out in one response.
fn fight_with(id: &str, replies: Vec<J>) -> JsonMap {
    let (bard, bard_state) = rift_member(0, "neri", None);
    play(json!({
        "id": id, "description": "A fight's results, shown with or without the GM's words.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [json!({"sides": 20, "value": 15}), json!({"sides": 20, "value": 5})],
        "steps": [{"kind": "gm_turn", "message": "I wait for the wolf.", "replies": replies, "expect": []}]
    }))
}

/// The fight starts: the bard acts first.
fn the_fight_starts() -> J {
    tool(
        "start_combat_encounter_entities",
        json!({
        "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
        "second_surprised": false, "tie_winner": "first",
        "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                     body("wolf-1", [45.0, 0.0, 0.0], "beast")])]}),
    )
}

/// In a fight, results the player has seen with no words since the GM's last words get a line in
/// the next continuation record asking for a narrate call beside the next calls; a GM-controlled
/// actor's turn gets one asking it to describe what the actor does. Before the fight, wordless
/// results get neither: the line is only sent when it is true.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_fight_shown_without_words_asks_for_them() {
    let result = fight_with(
        "words-fight-unworded",
        vec![
            wolf(),
            // The wolf's card was shown without words, but no fight is under way.
            asked(the_fight_starts(), &[], &[UNWORDED, GM_ACTOR]),
            // The fight started without words; the bard is the player's, so no actor line.
            asked(tool("take_dodge_action", json!({"actor": "neri"})), &[UNWORDED], &[GM_ACTOR]),
            tool("end_combat_turn", json!({})),
            // The wolf's turn: the GM plays it.
            asked(wolf_moves_to(30.0), &[UNWORDED, GM_ACTOR], &[]),
            tool("end_combat_turn", json!({})),
            json!({"kind": "narration", "text": "The wolf circles closer."}),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Words shown with each result (in a narrate call beside the calls) leave the line out; the
/// GM-controlled actor's line is still sent on the wolf's turn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn words_shown_with_a_fights_results_leave_the_line_out() {
    let result = fight_with(
        "words-fight-worded",
        vec![
            in_narrate(wolf(), "A grey wolf slinks out of the brush."),
            in_narrate(the_fight_starts(), "It bares its teeth; Neri is quicker."),
            asked(
                narrated(
                    tool("take_dodge_action", json!({"actor": "neri"})),
                    json!([
                    {"kind": "narration", "text": "Neri drops low, ready to twist away."}]),
                ),
                &[],
                &[UNWORDED, GM_ACTOR],
            ),
            asked(in_narrate(tool("end_combat_turn", json!({})), "She waits."), &[], &[UNWORDED, GM_ACTOR]),
            asked(in_narrate(wolf_moves_to(30.0), "The wolf pads closer."), &[GM_ACTOR], &[UNWORDED]),
            asked(
                in_narrate(tool("end_combat_turn", json!({})), "It stops, watching."),
                &[GM_ACTOR],
                &[UNWORDED],
            ),
            json!({"kind": "narration", "text": "The wolf circles closer."}),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A refused batch that commits nothing shows the player nothing new, so after words it sends no
/// line.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_refused_batch_after_words_sends_no_line() {
    let result = fight_with(
        "words-fight-refused",
        vec![
            in_narrate(wolf(), "A grey wolf slinks out of the brush."),
            in_narrate(the_fight_starts(), "It bares its teeth; Neri is quicker."),
            // Refused: the actor is not in the fight.
            tool("take_dodge_action", json!({"actor": "nobody"})),
            asked(
                in_narrate(tool("take_dodge_action", json!({"actor": "neri"})), "Neri drops low."),
                &[],
                &[UNWORDED, GM_ACTOR],
            ),
            asked(in_narrate(tool("end_combat_turn", json!({})), "She waits."), &[], &[UNWORDED, GM_ACTOR]),
            asked(in_narrate(wolf_moves_to(30.0), "The wolf pads closer."), &[GM_ACTOR], &[UNWORDED]),
            in_narrate(tool("end_combat_turn", json!({})), "It stops, watching."),
            json!({"kind": "narration", "text": "The wolf circles closer."}),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The player bard declares an attack on a wolf 35 ft away, beyond her dagger's reach; `state`
/// is her saved state. The GM's `replies` follow the fight's start, all on that one player
/// message, so the turn moves on without the player saying it again.
fn bard_attacks_out_of_reach(id: &str, state: J, replies: Vec<J>, rolls: Vec<J>, expect: J) -> JsonMap {
    let (bard, _) = rift_member(0, "neri", None);
    let mut all_rolls = vec![json!({"sides": 20, "value": 15}), json!({"sides": 20, "value": 5})];
    all_rolls.extend(rolls);
    let mut all_replies = vec![
        wolf(),
        tool(
            "start_combat_encounter_entities",
            json!({
            "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [35.0, 0.0, 0.0], "beast")])]}),
        ),
    ];
    all_replies.extend(replies);
    all_replies.push(ends_the_fight());
    all_replies.push(json!({"kind": "narration", "text": "Neri closes on the wolf."}));
    play(json!({
        "id": id, "description": "The bard attacks a wolf out of her reach.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": state}}],
        "participants": [bard], "rolls": all_rolls,
        "steps": [{"kind": "gm_turn", "message": "I attack the nearest enemy.", "replies": all_replies,
                   "expect": expect}]
    }))
}

/// The bard's attack on the wolf with `tool`: her dagger in `mode`.
fn bard_dagger_attack(tool_name: &str, mode: &str, disadvantage: bool) -> J {
    tool(
        tool_name,
        json!({
        "actor": "neri", "target": "wolf-1", "attack_sequence": "primary", "use_graze_on_miss": false,
        "attack_mode": mode, "attack_ability": "dexterity", "mounted": false,
        "circumstantial_modifier": 0, "advantage": false, "disadvantage": disadvantage,
        "target_is_charmer": false, "fear_source_in_sight": false}),
    )
}

/// The bard's damaging Unarmed Strike on the wolf.
fn bard_strikes_unarmed() -> J {
    tool(
        "resolve_unarmed_strike",
        json!({
        "actor": "neri", "actor_state": "neri", "target_state": "wolf-1", "effect": "damage",
        "actor_can_see_target": true, "target_can_see_actor": true, "target_is_charmer": false,
        "fear_source_in_sight": false}),
    )
}

const OUT_OF_REACH_ROUTES: &str = "Target 35 ft away; melee reach 5 ft; 30 ft of movement left. In hand: \
     dagger (melee or thrown 20/60 ft). Unarmed Strike: melee reach. Move within reach first if the movement \
     covers it, then attack; otherwise use a mode that reaches from here.";

const MEASURED_REFUSAL: &str = "derived_facts are values Sylvia measured, not arguments to correct. If the \
     declared action can still be carried out, do it now by the route the refusal names, using the currently \
     exposed operations; ask the player only if the routes differ in a way they would care about. Do not repeat \
     an identical rejected call.";

const MEASURED_BOUND: &str = "derived_facts are values Sylvia measured, not arguments to correct; \
     validation.issues name the bounds they fall outside, so this operation cannot act from here. If the \
     declared action can still be carried out, do it now another way the currently exposed operations allow, \
     such as moving first; ask the player only if the routes differ in a way they would care about. Do not \
     repeat an identical rejected call.";

/// A melee attack on a target out of reach is refused with what would reach it: the distance,
/// the movement left and the dagger's modes. Nothing in the refusal is a field to correct, and the
/// GM is told to take the route. Moving within reach, the same attack then resolves on the same
/// player message.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_out_of_reach_attack_names_the_routes_and_moving_in_resolves_it() {
    let (_, state) = rift_member(0, "neri", None);
    let result = bard_attacks_out_of_reach(
        "out-of-reach-moves-in",
        state,
        vec![
            bard_dagger_attack("resolve_combat_attack", "melee", false),
            bard_moves_to(30.0),
            bard_dagger_attack("resolve_combat_attack", "melee", false),
        ],
        vec![json!({"sides": 20, "value": 15}), json!({"sides": 4, "value": 3})],
        json!([
            {"subject": "tool_results", "path": [2, "result", "reason"],
             "equals": format!("The target is beyond this melee weapon's reach. {OUT_OF_REACH_ROUTES}")},
            {"subject": "tool_results", "path": [2, "result", "validation", "field_paths"], "equals": []},
            {"subject": "tool_results", "path": [2, "result", "instruction"], "equals": MEASURED_REFUSAL},
            {"subject": "tool_results", "path": [3, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [4, "result", "status"], "equals": "action_committed"}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The attack that begins a reaction window names the same routes, and the dagger thrown from
/// where she stands (beyond its 20 ft normal range, so at Disadvantage) resolves it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_out_of_reach_attack_resolves_as_a_throw() {
    let (_, state) = rift_member(0, "neri", None);
    let result = bard_attacks_out_of_reach(
        "out-of-reach-throws",
        state,
        vec![
            bard_dagger_attack("begin_srd_character_attack", "melee", false),
            bard_dagger_attack("resolve_combat_attack", "thrown", true),
        ],
        vec![
            json!({"sides": 20, "value": 15}),
            json!({"sides": 20, "value": 12}),
            json!({"sides": 4, "value": 3}),
        ],
        json!([
            {"subject": "tool_results", "path": [2, "result", "reason"],
             "equals": format!("The target is beyond this melee weapon's reach. {OUT_OF_REACH_ROUTES}")},
            {"subject": "tool_results", "path": [2, "result", "validation", "field_paths"], "equals": []},
            {"subject": "tool_results", "path": [3, "result", "status"], "equals": "action_committed"}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// With nothing in hand, the attack's refusal names the Unarmed Strike and the routes. An Unarmed
/// Strike from 35 ft is refused on the measured distance, with the instruction to act another way;
/// moving within reach, it resolves on the same player message.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_empty_handed_attack_becomes_an_unarmed_strike() {
    let (_, mut state) = rift_member(0, "neri", None);
    state["weapon_sets"]["melee"]["main_hand"] = J::Null;
    let result = bard_attacks_out_of_reach(
        "out-of-reach-unarmed",
        state,
        vec![
            bard_dagger_attack("resolve_combat_attack", "melee", false),
            bard_strikes_unarmed(),
            bard_moves_to(30.0),
            bard_strikes_unarmed(),
        ],
        vec![json!({"sides": 20, "value": 15})],
        json!([
            {"subject": "tool_results", "path": [2, "result", "reason"],
             "equals": "Nothing is in hand to attack with. An attack with no weapon is an Unarmed Strike \
                        (resolve_unarmed_strike); or switch to a prepared set that holds a weapon \
                        (activate_srd_weapon_set). Target 35 ft away; melee reach 5 ft; 30 ft of movement left. \
                        In hand: nothing. Unarmed Strike: melee reach. Move within reach first if the movement \
                        covers it, then attack; otherwise use a mode that reaches from here."},
            {"subject": "tool_results", "path": [2, "result", "validation", "field_paths"], "equals": []},
            {"subject": "tool_results", "path": [2, "result", "instruction"], "equals": MEASURED_REFUSAL},
            {"subject": "tool_results", "path": [3, "result", "validation", "issues", 0, "path"],
             "equals": "distance"},
            {"subject": "tool_results", "path": [3, "result", "instruction"], "equals": MEASURED_BOUND},
            {"subject": "tool_results", "path": [4, "result", "status"], "equals": "action_committed"},
            {"subject": "tool_results", "path": [5, "result", "status"], "equals": "action_committed"}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// With no fight on, Neri fills her Ranged set, switches to it, takes a staff in both hands and
/// empties that set again. Each card names the set she changed and what it holds now.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_card_names_the_weapon_set_that_changed() {
    let (neri, mut state) = rift_member(0, "neri", None);
    for item in ["dart", "quarterstaff"] {
        state["inventory"].as_array_mut().unwrap().push(json!(item));
        state["inventory_quantities"][item] = json!(1);
    }
    state["weapon_sets"]["ranged"] = json!({"main_hand": null, "off_hand": null});
    let name = state["name"].clone();
    let prepares = |set: &str, main: &str, off: &str| {
        tool(
            "prepare_srd_weapon_set",
            json!({"actor_state": "neri",
                   "loadout": [{"set_name": set, "main_hand": main, "off_hand": off}]}),
        )
    };
    let shows = |index: usize, label: &str, holds: &str, active: &str| {
        json!({"subject": "tool_results", "path": [index, "result", "result", "result_card", "summary"],
               "equals": [{"label": "Creature", "value": name, "emphasis": false},
                          {"label": label, "value": holds, "emphasis": false},
                          {"label": "Active set", "value": active, "emphasis": false}]})
    };
    let result = play(json!({
        "id": "weapon-set-card", "description": "The cards name the set that changed.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": state}}],
        "participants": [neri], "rolls": [],
        "steps": [{"kind": "gm_turn", "message": "I sort out my weapons.", "replies": [
            prepares("ranged", "dart", ""),
            tool("activate_srd_weapon_set", json!({"actor_state": "neri", "set_name": "ranged"})),
            prepares("melee", "quarterstaff", "quarterstaff"),
            prepares("melee", "", ""),
            {"kind": "narration", "text": "Everything is where you want it."}
        ], "expect": [
            shows(0, "Ranged set", "Dart", "Melee"),
            shows(1, "Ranged set", "Dart", "Ranged"),
            shows(2, "Melee set", "Quarterstaff, both hands", "Ranged"),
            shows(3, "Melee set", "Empty", "Ranged")
        ]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Pip Venn, the Cartographer's Wake rogue (level 2), played by the player.
fn pip() -> (J, J) {
    ready_member("the-cartographers-wake", 0, "pip", None)
}

/// A wolf with 40 Hit Points, so a hit's whole damage shows in what it has left.
fn sturdy_wolf() -> J {
    let mut sturdy = wolf();
    sturdy["arguments"]["hit_points"] = json!(40);
    sturdy
}

/// Pip's attack on the wolf with her shortbow; `extra` adds to or replaces its inputs.
fn pip_attacks(extra: J) -> J {
    let mut arguments = json!({
        "actor": "pip", "target": "wolf-1", "weapon": "shortbow", "attack_sequence": "primary",
        "use_graze_on_miss": false, "attack_mode": "ranged", "attack_ability": "dexterity",
        "circumstantial_modifier": 0, "advantage": false, "disadvantage": false,
        "target_is_charmer": false, "fear_source_in_sight": false, "wielding_two_handed": true});
    for (key, value) in extra.as_object().unwrap() {
        arguments[key] = value.clone();
    }
    tool("resolve_combat_attack", arguments)
}

fn d20(value: i64) -> J {
    json!({"sides": 20, "value": value})
}

fn d6(value: i64) -> J {
    json!({"sides": 6, "value": value})
}

/// Pip alone against the sturdy wolf `wolf_x` ft away, on her turn; `replies` follow the start.
/// `pip_state` adjusts her saved state first.
fn rogue_fight(
    id: &str,
    pip_state: impl FnOnce(&mut J),
    wolf_x: f64,
    replies: Vec<J>,
    rolls: Vec<J>,
    expect: J,
) -> JsonMap {
    let (rogue, mut rogue_state) = pip();
    pip_state(&mut rogue_state);
    let mut all = vec![
        sturdy_wolf(),
        tool(
            "start_combat_encounter_entities",
            json!({
            "first_actor": "pip", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("pip", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [wolf_x, 0.0, 0.0], "beast")])]}),
        ),
    ];
    all.extend(replies);
    all.push(json!({"kind": "narration", "text": "Pip strikes from the shadows."}));
    let mut all_rolls = vec![d20(15), d20(5)];
    all_rolls.extend(rolls);
    play(json!({
        "id": id, "description": "The ready rogue fights a wolf.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"pip": rogue_state}}],
        "participants": [rogue], "rolls": all_rolls,
        "steps": [{"kind": "gm_turn", "message": "I go for the wolf.", "replies": all, "expect": expect}]
    }))
}

/// Pip and Bram (the party fighter) with the sturdy wolf, Pip's turn first. With `scenes` (the
/// fight's map) all three fight; without, Pip and the wolf fight on a map of their own and Bram
/// stays off it.
fn rogue_and_fighter_fight(
    id: &str,
    scenes: Option<J>,
    replies: Vec<J>,
    rolls: Vec<J>,
    expect: J,
) -> JsonMap {
    let (rogue, rogue_state) = pip();
    let (fighter, fighter_state) = ready_member("the-cartographers-wake", 1, "bram", None);
    let (start, mut all_rolls) = match scenes {
        Some(scenes) => (
            tool(
                "start_group_combat_encounter",
                json!({"combatants": ["pip", "bram", "wolf-1"], "combat_scenes": scenes}),
            ),
            vec![d20(18), d20(10), d20(2)],
        ),
        None => (
            tool(
                "start_combat_encounter_entities",
                json!({
                "first_actor": "pip", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("pip", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [30.0, 0.0, 0.0], "beast")])]}),
            ),
            vec![d20(15), d20(5)],
        ),
    };
    let mut all = vec![sturdy_wolf(), start];
    all.extend(replies);
    all.push(json!({"kind": "narration", "text": "Pip looses an arrow while Bram presses the wolf."}));
    all_rolls.extend(rolls);
    play(json!({
        "id": id, "description": "The ready rogue and fighter fight a wolf.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"pip": rogue_state, "bram": fighter_state}}],
        "participants": [rogue, fighter], "rolls": all_rolls,
        "steps": [{"kind": "gm_turn", "message": "I shoot the wolf Bram is fighting.", "replies": all,
                   "expect": expect}]
    }))
}

/// Bram stands beside the wolf, Pip 30 ft away.
fn bram_beside_the_wolf() -> J {
    json!([field(vec![
        body("pip", [0.0, 0.0, 0.0], "humanoid"),
        body("bram", [25.0, 0.0, 0.0], "humanoid"),
        body("wolf-1", [30.0, 0.0, 0.0], "beast")
    ])])
}

fn wolf_hp(hp: i64) -> J {
    json!({"subject": "state", "path": [ENTITIES, "wolf-1", "hp"], "equals": hp})
}

fn committed(index: usize) -> J {
    json!({"subject": "tool_results", "path": [index, "result", "status"], "equals": "action_committed"})
}

/// Sneak Attack with Advantage: Pip's shortbow hit adds 1d6 (level 2). 4 + 3 Dexterity + 4.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn sneak_attack_adds_its_dice_with_advantage() {
    let result = rogue_fight(
        "sneak-attack-advantage",
        |_| {},
        30.0,
        vec![pip_attacks(json!({"advantage": true}))],
        vec![d20(14), d20(3), d6(4), d6(4)],
        json!([committed(2), wolf_hp(29)]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Critical Hit doubles the Sneak Attack dice with the weapon's: 2d6 + 3 + 2d6.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_critical_sneak_attack_doubles_its_dice() {
    let result = rogue_fight(
        "sneak-attack-critical",
        |_| {},
        30.0,
        vec![pip_attacks(json!({"advantage": true}))],
        vec![d20(20), d20(3), d6(4), d6(4), d6(4), d6(4)],
        json!([committed(2), wolf_hp(21)]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Without Advantage, Sneak Attack applies when an ally of Pip's is within 5 ft of the target:
/// the engine finds Bram beside the wolf on the map.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn sneak_attack_counts_an_ally_beside_the_target_on_the_map() {
    let result = rogue_and_fighter_fight(
        "sneak-attack-ally-on-map",
        Some(bram_beside_the_wolf()),
        vec![pip_attacks(json!({}))],
        vec![d20(14), d6(4), d6(4)],
        json!([committed(2), wolf_hp(29)]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bram, Pip's companion, has fought the wolf and had his turn. That says nothing about Pip: when she
/// walks away from him her move isn't stopped, and he is offered no Opportunity Attack on her.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn walking_away_from_an_ally_draws_no_attack() {
    let (rogue, rogue_state) = pip();
    let (fighter, fighter_state) = ready_member("the-cartographers-wake", 1, "bram", Some("companion"));
    let result = play(json!({
        "id": "walk-away-from-ally", "description": "Pip walks away from Bram, her companion.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"pip": rogue_state, "bram": fighter_state}}],
        "participants": [rogue, fighter],
        "rolls": [d20(10), d20(18), d20(2)],
        "steps": [step("I step back from Bram for a clear shot.", vec![
            sturdy_wolf(),
            hostile("bram", "wolf-1"),
            tool("start_group_combat_encounter", json!({
                "combatants": ["pip", "bram", "wolf-1"],
                "combat_scenes": [field(vec![body("pip", [0.0, 0.0, 0.0], "humanoid"),
                                             body("bram", [5.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
            tool("end_combat_turn", json!({})),
            tool("move_srd_scene_creature", json!({"actor_state": "pip", "destination": [-10, 0, 0]})),
            ends_the_fight(),
        ], json!([
            committed(1), committed(2), committed(3), committed(4), committed(5),
            {"subject": "state", "path": [LASTING, "pending_srd_movement"], "equals": null},
            {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 1, "position"],
             "equals": [-10.0, 0.0, 0.0]},
            holds("bram", "reaction_available", json!(true))
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The wolf Bram has fought still gets its Opportunity Attack when he walks away, though its
/// recorded attitude names only Pip.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_enemy_with_no_attitude_toward_you_still_strikes_as_you_leave() {
    let (rogue, rogue_state) = pip();
    let (fighter, fighter_state) = ready_member("the-cartographers-wake", 1, "bram", None);
    let mut replies = bram_meets_the_wolf();
    replies.extend([
        hostile("wolf-1", "pip"),
        bram_swings_at_wolf(),
        tool("move_srd_scene_creature", json!({"actor_state": "bram", "destination": [-10, 0, 0]})),
        tool(
            "prepare_srd_coordinate_opportunity",
            json!({
            "reactor_state": "wolf-1", "actor_can_see_target": true, "target_can_see_actor": true,
            "take_reaction": true, "attack_ability": "strength", "attack_modifier": 4,
            "damage_dice_count": 2, "damage_die_size": "4", "damage_modifier": 2,
            "damage_type": "piercing"}),
        ),
        tool(
            "resolve_opportunity_attack",
            json!({
            "target_is_charmer": false, "fear_source_in_sight": false, "advantage": false,
            "disadvantage": false}),
        ),
        tool("complete_srd_coordinate_movement", json!({"continue_movement": true})),
        ends_the_fight(),
    ]);
    let result = play(json!({
        "id": "leave-an-enemy", "description": "Bram walks away from a wolf he has fought.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"pip": rogue_state, "bram": fighter_state}}],
        "participants": [rogue, fighter],
        "rolls": [d20(15), d20(5), d20(2), d20(1)],
        "steps": [step("I swing and fall back.", replies, json!([
            committed(3), committed(4), committed(5), committed(6), committed(7),
            holds("wolf-1", "last_reaction", json!("opportunity_attack"))
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Help is no spell, so the effect it leaves on the wolf names nobody as the caster of one.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn help_leaves_an_effect_with_no_spell_caster() {
    let mut replies = bram_meets_the_wolf();
    replies.push(tool(
        "help_srd_attack_action",
        json!({"actor": "bram", "actor_state": "bram", "target_state": "wolf-1", "target_distance": 5}),
    ));
    let (fighter, state) = fighter_of_level(1);
    let effect = |field: &str, equals: J| json!({"subject": "state", "path": [LASTING, "turn_effects", 0, field], "equals": equals});
    let result = play(json!({
        "id": "help-no-spell-caster", "description": "Bram helps whoever strikes the wolf next.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [fighter], "rolls": [d20(15), d20(5)],
        "steps": [step("I open its guard for the others.", replies, json!([
            committed(2), effect("spell", json!("help")), effect("caster", json!("bram")),
            effect("source_caster_id", J::Null)
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bram isn't on the fight's map: the GM names him as the ally beside the wolf.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn sneak_attack_takes_a_named_ally_off_the_map() {
    let result = rogue_and_fighter_fight(
        "sneak-attack-named-ally",
        None,
        vec![pip_attacks(json!({"sneak_attack_ally": "bram"}))],
        vec![d20(14), d6(4), d6(4)],
        json!([committed(2), wolf_hp(29)]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// No Sneak Attack with Disadvantage, even with Bram beside the wolf; none without Advantage or
/// an ally either. Each hit deals the shortbow's 4 + 3 only.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn no_sneak_attack_with_disadvantage_or_without_an_ally() {
    let with_disadvantage = rogue_and_fighter_fight(
        "sneak-attack-disadvantage",
        Some(bram_beside_the_wolf()),
        vec![pip_attacks(json!({"disadvantage": true}))],
        vec![d20(14), d20(13), d6(4)],
        json!([committed(2), wolf_hp(33)]),
    );
    assert!(passed(&with_disadvantage), "{}", serde_json::to_string_pretty(&with_disadvantage).unwrap());
    let alone = rogue_fight(
        "sneak-attack-alone",
        |_| {},
        30.0,
        vec![pip_attacks(json!({}))],
        vec![d20(14), d6(4)],
        json!([committed(2), wolf_hp(33)]),
    );
    assert!(passed(&alone), "{}", serde_json::to_string_pretty(&alone).unwrap());
}

/// Sneak Attack is once per turn: Pip's shortsword hit with Advantage adds it (4 + 3 + 4); her
/// dagger's Light Bonus Action attack the same turn doesn't (3).
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn sneak_attack_is_once_per_turn() {
    let melee = |weapon: &str, hand: &str, sequence: &str| {
        json!({"weapon": weapon, "weapon_hand": hand, "attack_sequence": sequence, "attack_mode": "melee",
               "advantage": true, "wielding_two_handed": false})
    };
    let mut light = pip_attacks(melee("dagger", "off", "light_bonus"));
    light["tool"] = json!("resolve_combat_attack_followup");
    let result = rogue_fight(
        "sneak-attack-once-per-turn",
        |state| {
            state["weapon_sets"]["active_set"] = json!("melee");
            state["weapon_sets"]["melee"]["off_hand"] = json!("dagger");
        },
        5.0,
        vec![pip_attacks(melee("shortsword", "main", "primary")), light],
        vec![d20(14), d20(3), d6(4), d6(4), d20(14), d20(3), json!({"sides": 4, "value": 3})],
        json!([committed(2), committed(3), wolf_hp(26)]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

fn pip_bonus(extra: J) -> J {
    let mut arguments = json!({"actor": "pip"});
    for (key, value) in extra.as_object().unwrap() {
        arguments[key] = value.clone();
    }
    tool("spend_srd_bonus_action", arguments)
}

/// Cunning Action: Pip Dashes as a Bonus Action (60 ft of movement) and still has her Action
/// for a shot. The GM is offered her Bonus Action at the start of her turn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn cunning_action_dashes_and_keeps_the_action() {
    let result = rogue_fight(
        "cunning-action-dash",
        |_| {},
        30.0,
        vec![
            offered(pip_bonus(json!({"bonus_action": "dash"})), &["spend_srd_bonus_action"], &[]),
            pip_attacks(json!({})),
        ],
        vec![d20(14), d6(4)],
        json!([
            committed(2),
            {"subject": "state", "path": [ENTITIES, "pip", "movement_remaining"], "equals": 60},
            committed(3),
            wolf_hp(33)
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Cunning Action: Pip Disengages as a Bonus Action beside the wolf. Her Action is still offered;
/// a second Bonus Action is refused.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn cunning_action_disengages_once_per_turn() {
    let result = rogue_fight(
        "cunning-action-disengage",
        |_| {},
        5.0,
        vec![
            pip_bonus(json!({"bonus_action": "disengage"})),
            pip_bonus(json!({"bonus_action": "dash"})),
            offered(ends_the_turn(), &["take_dodge_action"], &[]),
            ends_the_turn(),
        ],
        vec![],
        json!([committed(2), refused(3, "No Bonus Action left"), committed(4), committed(5)]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Cunning Action: Pip Hides as a Bonus Action, with the GM's ruling on cover and sight.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn cunning_action_hides() {
    let result = rogue_fight(
        "cunning-action-hide",
        |_| {},
        30.0,
        vec![
            pip_bonus(json!({"bonus_action": "hide", "heavily_obscured": true, "cover": "none",
                              "outside_enemy_line_of_sight": true, "enemy_within_5_feet": false})),
            tool("take_dodge_action", json!({"actor": "pip"})),
        ],
        vec![d20(11)],
        json!([committed(2), committed(3)]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Pip hides behind a crate (Stealth 11 + 7 = 18) and ends her turn; then the wolf, 5 ft away,
/// Searches for her with `search_die`. Its proximity alone doesn't refuse the Hide.
fn the_wolf_searches_for_pip(id: &str, search_die: i64, expect: J) -> JsonMap {
    the_wolf_searches_for(id, |_| {}, vec![d20(11), d20(search_die)], expect)
}

/// [`the_wolf_searches_for_pip`] with Pip's saved state changed first, and every die after the first two.
fn the_wolf_searches_for(id: &str, pip_state: fn(&mut J), rolls: Vec<J>, expect: J) -> JsonMap {
    rogue_fight(
        id,
        pip_state,
        5.0,
        vec![
            pip_bonus(json!({"bonus_action": "hide", "heavily_obscured": false, "cover": "total",
                              "outside_enemy_line_of_sight": true, "enemy_within_5_feet": true})),
            ends_the_turn(),
            wolf_takes(
                "search_srd_action",
                json!({"skill": "perception", "target_state": "pip", "target_number": 10,
                       "circumstantial_modifier": 0, "advantage": false, "disadvantage": false}),
            ),
            ends_the_turn(),
        ],
        rolls,
        expect,
    )
}

/// An enemy that finds a Hidden creature ends its hiding, and with it the Invisible condition
/// (SRD 5.2.1, Hide).
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_enemy_that_finds_a_hidden_creature_ends_its_hiding() {
    let result = the_wolf_searches_for_pip(
        "search-finds",
        20,
        json!([
            committed(2),
            committed(4),
            {"subject": "state", "path": [ENTITIES, "pip", "hidden"], "equals": false},
            {"subject": "state", "path": [ENTITIES, "pip", "hidden_check_total"], "equals": null},
            {"subject": "state", "path": [ENTITIES, "pip", "conditions"], "equals": []}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Search that misses the Hide total leaves the creature hidden.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_failed_search_leaves_a_creature_hidden() {
    let result = the_wolf_searches_for_pip(
        "search-misses",
        2,
        json!([
            committed(2),
            committed(4),
            {"subject": "state", "path": [ENTITIES, "pip", "hidden"], "equals": true},
            {"subject": "state", "path": [ENTITIES, "pip", "hidden_check_total"], "equals": 18},
            {"subject": "state", "path": [ENTITIES, "pip", "conditions"], "equals": ["invisible"]}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The hider's own total decides, not the number the GM gives: 13 beats the 10 the wolf was given
/// and not Pip's 18.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_search_must_beat_the_hiders_own_total() {
    let result = the_wolf_searches_for_pip(
        "search-hiders-total",
        12,
        json!([
            committed(4),
            {"subject": "tool_results", "path": [4, "result", "result", "context", "_d20_total"], "equals": 13},
            {"subject": "tool_results", "path": [4, "result", "result", "context", "_d20_outcome"],
             "equals": "failure"},
            {"subject": "state", "path": [ENTITIES, "pip", "hidden"], "equals": true}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The wolf hides from Pip (Stealth 15 + 2 = 17). On her next turn she Searches for it with
/// `search_die`: `card` is what the player reads, and `hidden` whether the wolf still is.
fn pip_searches_for_the_wolf(id: &str, search_die: i64, card: J, hidden: bool) {
    let (rogue, rogue_state) = pip();
    let start = tool(
        "start_combat_encounter_entities",
        json!({"first_actor": "pip", "second_actor": "wolf-1", "first_surprised": false,
               "second_surprised": false, "tie_winner": "first",
               "combat_scenes": [field(vec![body("pip", [0.0, 0.0, 0.0], "humanoid"),
                                            body("wolf-1", [30.0, 0.0, 0.0], "beast")])]}),
    );
    let hides = wolf_takes(
        "hide_srd_action",
        json!({"heavily_obscured": true, "cover": "none", "outside_enemy_line_of_sight": true,
               "enemy_within_5_feet": false, "circumstantial_modifier": 0, "advantage": false,
               "disadvantage": false}),
    );
    let searches = tool(
        "search_srd_action",
        json!({"actor": "pip", "skill": "perception", "target_state": "wolf-1", "target_number": 10,
               "circumstantial_modifier": 0, "advantage": false, "disadvantage": false}),
    );
    let result = play(json!({
        "id": id, "description": "The ready rogue looks for a wolf that hid.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"pip": rogue_state}}],
        "participants": [rogue], "rolls": [d20(15), d20(5), d20(15), d20(search_die)],
        "steps": [
            step("I wait.", vec![sturdy_wolf(), start, ends_the_turn(), hides, ends_the_turn()],
                 json!([committed(3), holds("wolf-1", "hidden_check_total", json!(17))])),
            step("Where did it go?", vec![searches], json!([
                committed(0),
                {"subject": "tool_results", "path": [0, "result", "result", "result_card", "summary"], "equals": card},
                holds("wolf-1", "hidden", json!(hidden))
            ]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A player's character finds the hidden wolf, and the card names it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_player_finds_a_hidden_enemy() {
    let row = |label: &str, value: J| json!({"label": label, "value": value, "emphasis": label == "Outcome"});
    pip_searches_for_the_wolf(
        "search-player-finds",
        20,
        json!([
            row("Outcome", json!("Success")),
            row("DC", json!(17)),
            row("Found", json!("Wolf")),
            row("Actor", json!("Pip Venn")),
            row("Ability", json!("Wisdom"))
        ]),
        false,
    );
}

/// A player's failed Search says nothing of what is there: no creature, and no DC, which would be the
/// hider's own total.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_players_failed_search_gives_nothing_away() {
    let row = |label: &str, value: J| json!({"label": label, "value": value, "emphasis": label == "Outcome"});
    pip_searches_for_the_wolf(
        "search-player-fails",
        2,
        json!([
            row("Outcome", json!("Failure")),
            row("Actor", json!("Pip Venn")),
            row("Ability", json!("Wisdom"))
        ]),
        true,
    );
}

/// Pip is Invisible already when she hides, and the wolf finds her: that ends her hiding and
/// nothing else, so she stays Invisible. She rolls Initiative with Advantage, on two dice.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn being_found_leaves_an_invisible_creature_invisible() {
    let result = the_wolf_searches_for(
        "found-while-invisible",
        |pip| pip["conditions"] = json!(["invisible"]),
        vec![d20(5), d20(11), d20(20)],
        json!([
            committed(2),
            committed(4),
            holds("pip", "hidden", json!(false)),
            holds("pip", "conditions", json!(["invisible"]))
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The call at `index` names a spell SRD Lite doesn't have.
fn no_such_spell(index: usize) -> J {
    json!({"subject": "tool_results", "path": [index, "result", "code"], "equals": "spell_unavailable"})
}

/// One turn for each of `spells`, in which `call` with it is refused, a Contingency holding Invisibility.
/// Then a turn in which the same call with `cast` goes through.
fn only_one_is_cast(spells: &[&str], cast: &str, refusal: J, call: impl Fn(&str) -> J) -> Vec<J> {
    let mut steps: Vec<J> = spells
        .iter()
        .map(|spell| {
            let mut refused = call(spell);
            if *spell == "contingency" && refused["arguments"]["spell"] == "contingency" {
                refused["arguments"]["contingent_spell"] = json!("invisibility");
            }
            step("I try a spell.", vec![refused], json!([refusal]))
        })
        .collect();
    steps.push(step("I try another.", vec![call(cast)], json!([committed(0)])));
    steps
}

/// No character casts any of `spells`, in a fight or out of one, even with them saved as prepared.
/// The same call casts Mage Armor.
fn no_character_casts(id: &str, spells: &[&str]) {
    let (bard, mut bard_state) = mage_armor_bard();
    bard_state["prepared_spells"].as_array_mut().unwrap().extend(spells.iter().map(|spell| json!(spell)));
    let starts = tool(
        "start_combat_encounter_entities",
        json!({"first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
               "second_surprised": false, "tie_winner": "first",
               "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                            body("wolf-1", [30.0, 0.0, 0.0], "beast")])]}),
    );
    let mut steps = only_one_is_cast(spells, "mage_armor", no_such_spell(0), |spell| {
        mage_armor_call("cast_spell_outside_combat", spell)
    });
    steps.push(step("A wolf!", vec![wolf(), starts], json!([committed(1)])));
    steps.extend(only_one_is_cast(spells, "mage_armor", no_such_spell(0), |spell| {
        mage_armor_call("begin_srd_spell_action", spell)
    }));
    let result = play(json!({
        "id": id, "description": "A bard tries spells SRD Lite doesn't have.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": rolled(20, &[15, 5]), "steps": steps
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// No creature brings any of `spells` from its stat block, or casts one in a fight. The same stat block
/// with Fire Bolt is taken, and so is that spell.
fn no_stat_block_brings(id: &str, spells: &[&str]) {
    let mage = |spell: &str| {
        let mut mage = wolf();
        let more = json!({
            "creature_id": "mage-1", "name": "Mage", "source": "SRD 5.2.1 Mage stat block.",
            "creature_type": "humanoid", "spellcasting_ability": "charisma", "spellcasting_modifier": 3,
            "spell_attack_bonus": 5, "spell_save_dc": 13, "cantrip_scaling_level": 1,
            "spells": [{"spell": spell, "uses_per_day": 0}]});
        mage["arguments"].as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        mage
    };
    let casts = |spell: &str| {
        tool(
            "begin_srd_spell_action",
            json!({"spell": spell, "caster_state": "mage-1", "target": "bram",
                   "verbal_component_available": true, "somatic_component_available": true,
                   "material_component_available": true, "caster_can_see_target": true}),
        )
    };
    let (fighter, fighter_state) =
        ready_member("the-cartographers-wake", 1, "bram", Some("player_character"));
    let starts = tool(
        "start_combat_encounter_entities",
        json!({"first_actor": "mage-1", "second_actor": "bram", "first_surprised": false,
               "second_surprised": false, "tie_winner": "first",
               "combat_scenes": [field(vec![body("bram", [0.0, 0.0, 0.0], "humanoid"),
                                            body("mage-1", [30.0, 0.0, 0.0], "humanoid")])]}),
    );
    let mut steps = only_one_is_cast(
        spells,
        "fire_bolt",
        refused(0, "This spell is excluded from the SRD Lite normal-player catalogue."),
        mage,
    );
    let mut begins = starts;
    for spell in spells {
        steps.push(step(
            "I hold my ground.",
            vec![begins, casts(spell), ends_the_turn()],
            json!([no_such_spell(1)]),
        ));
        begins = ends_the_turn();
    }
    let completes = tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"}));
    steps.push(step(
        "I hold my ground.",
        vec![begins, casts("fire_bolt"), completes, ends_the_turn()],
        json!([committed(1), committed(2)]),
    ));
    let result = play(json!({
        "id": id, "description": "A mage's stat block lists spells SRD Lite doesn't have.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": fighter_state}}],
        "participants": [fighter], "rolls": rolled(20, &[15, 5, 2]), "steps": steps
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The spells that would make a creature Invisible, or hold one that does. SRD Lite has none of them.
const INVISIBILITY_SPELLS: [&str; 4] = ["invisibility", "greater_invisibility", "sequester", "contingency"];

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn no_character_casts_an_invisibility_spell() {
    no_character_casts("no-invisibility-character", &INVISIBILITY_SPELLS);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn no_stat_block_brings_an_invisibility_spell() {
    no_stat_block_brings("no-invisibility-stat-block", &INVISIBILITY_SPELLS);
}

/// Hide as a Bonus Action doesn't ask how close the enemies are.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_bonus_action_hide_needs_no_word_on_close_enemies() {
    let result = rogue_fight(
        "hide-closeness-left-out",
        |_| {},
        5.0,
        vec![pip_bonus(json!({"bonus_action": "hide", "heavily_obscured": false, "cover": "total",
                              "outside_enemy_line_of_sight": true}))],
        vec![d20(11)],
        json!([committed(2), holds("pip", "hidden", json!(true))]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// In an enemy's sight Hide is refused for that reason, and the Bonus Action isn't spent.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn hide_in_an_enemys_sight_says_so() {
    let result = rogue_fight(
        "hide-in-sight",
        |_| {},
        30.0,
        vec![
            pip_bonus(json!({"bonus_action": "hide", "heavily_obscured": false, "cover": "three_quarters",
                              "outside_enemy_line_of_sight": false, "enemy_within_5_feet": false})),
            pip_bonus(json!({"bonus_action": "dash"})),
        ],
        vec![],
        json!([
            refused(
                2,
                "An enemy can see this creature here, so it can't Hide. Check input 'outside_enemy_line_of_sight'."
            ),
            committed(3)
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Outside a fight, a carried item the rules know is worn as what it is and nothing else:
/// clothes aren't armor, Leather Armor isn't plate, and each armor still goes off and on. An item
/// the story made up is the armor the GM says it is.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_known_item_is_worn_as_what_it_is() {
    let (rogue, mut rogue_state) = pip();
    let carried = rogue_state["inventory"].as_array_mut().unwrap();
    carried.extend([json!("travelers_clothes"), json!("wardens_old_coat")]);
    let wear = |item: J| tool("change_srd_equipment", json!({"actor": "pip", "slot": "armor", "item": item}));
    let as_armor =
        |item: &str, kind: &str| json!([{"inventory_item": item, "armor_type": kind, "magic_bonus": 0}]);
    let result = play(json!({
        "id": "worn-as-what-it-is", "description": "The ready rogue changes her armor.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"pip": rogue_state}}],
        "participants": [rogue], "rolls": [],
        "steps": [{"kind": "gm_turn", "message": "I change my armor.", "replies": [
            wear(json!([])),
            wear(as_armor("travelers_clothes", "plate_armor")),
            wear(as_armor("leather", "plate_armor")),
            wear(as_armor("leather", "leather_armor")),
            wear(json!([])),
            wear(as_armor("wardens_old_coat", "hide_armor")),
            {"kind": "narration", "text": "Pip settles the coat on her shoulders."}
        ], "expect": [
            committed(0),
            refused(1, "That item isn't armor. Check input 'item'."),
            refused(2, "That item is a different kind of armor. Wear it as what it is. Check input 'item'."),
            committed(3),
            committed(4),
            committed(5),
            {"subject": "state", "path": [ENTITIES, "pip", "worn_armor", "armor_type"], "equals": "hide_armor"}
        ]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Only a Rogue of level 2 or higher Dashes as a Bonus Action: Bram, a fighter, is refused,
/// naming the rule. Pip's sheet entry `cunning_action` isn't an option itself.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn cunning_action_refusals_name_the_rule() {
    let refused = |index: usize, reason: &str| {
        json!([
            {"subject": "tool_results", "path": [index, "result", "reason"], "equals": reason},
            {"subject": "tool_results", "path": [index, "result", "validation", "field_paths"],
             "equals": ["bonus_action"]}
        ])
    };
    let (fighter, fighter_state) =
        ready_member("the-cartographers-wake", 1, "bram", Some("player_character"));
    let fighter = play(json!({
        "id": "cunning-action-fighter", "description": "The ready fighter tries a Bonus Action Dash.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": fighter_state}}],
        "participants": [fighter], "rolls": [d20(15), d20(5)],
        "steps": [{"kind": "gm_turn", "message": "I dash past the wolf.", "replies": [
            sturdy_wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "bram", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("bram", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
            tool("spend_srd_bonus_action", json!({"actor": "bram", "bonus_action": "dash"})),
            {"kind": "narration", "text": "Bram can't dash that fast."}
        ], "expect": refused(
            2,
            "Only a Rogue of level 2 or higher (Cunning Action) can take Dash, Disengage or Hide as a Bonus \
             Action. Check input 'bonus_action'.",
        )}]
    }));
    assert!(passed(&fighter), "{}", serde_json::to_string_pretty(&fighter).unwrap());
    let feature = rogue_fight(
        "cunning-action-feature-name",
        |_| {},
        30.0,
        vec![pip_bonus(json!({"bonus_action": "cunning_action"}))],
        vec![],
        refused(
            2,
            "Cunning Action is taken as dash, disengage or hide; name which one. Check input 'bonus_action'.",
        ),
    );
    assert!(passed(&feature), "{}", serde_json::to_string_pretty(&feature).unwrap());
}

/// Bram, the Last Cart Through fighter played by the player, uses Second Wind on his turn: the GM
/// is offered it, and it restores 1d10 + 2 (his Fighter level).
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_player_fighter_uses_second_wind_on_his_turn() {
    let (fighter, mut fighter_state) = ready_member("last-cart-through", 0, "bram", Some("player_character"));
    fighter_state["hp"] = json!(10);
    let result = play(json!({
        "id": "player-second-wind", "description": "The player fighter catches his breath mid-fight.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": fighter_state}}],
        "participants": [fighter], "rolls": [d20(15), d20(5), {"sides": 10, "value": 6}],
        "steps": [{"kind": "gm_turn", "message": "I use Second Wind.", "replies": [
            sturdy_wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "bram", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("bram", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
            offered(tool("use_srd_second_wind", json!({"actor": "bram"})), &["use_srd_second_wind"], &[]),
            {"kind": "narration", "text": "Bram steadies himself."}
        ], "expect": [
            committed(2),
            {"subject": "state", "path": [ENTITIES, "bram", "hp"], "equals": 18}
        ]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The player says "I dash": on Pip's own turn the GM is offered the Dash action and takes it,
/// spending her Action for 60 ft of movement.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_player_dashes_on_her_turn() {
    let result = rogue_fight(
        "player-dash",
        |_| {},
        30.0,
        vec![offered(tool("dash_combat_action", json!({"actor": "pip"})), &["dash_combat_action"], &[])],
        vec![],
        json!([
            committed(2),
            {"subject": "state", "path": [ENTITIES, "pip", "movement_remaining"], "equals": 60},
            {"subject": "state", "path": [ENTITIES, "pip", "action"], "equals": 0}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bram's greatsword swing at the wolf, measured from the map.
fn bram_swings_at_wolf() -> J {
    tool(
        "resolve_combat_attack",
        json!({
        "actor": "bram", "target": "wolf-1", "attack_sequence": "primary", "use_graze_on_miss": false,
        "attack_mode": "melee", "attack_ability": "strength", "mounted": false,
        "circumstantial_modifier": 0, "advantage": false, "disadvantage": false,
        "target_is_charmer": false, "fear_source_in_sight": false}),
    )
}

/// Help with no ally named (SRD 5.2.1: Advantage on the next attack roll by one of the helper's
/// allies against that enemy, until the start of the helper's next turn). The helper's own
/// Opportunity Attack on the wolf's turn neither gains the Advantage nor spends it; Bram's swing
/// on his turn after it does. The rolls tell: Neri's single d20 of 1 misses, and Bram's 2 then 19
/// hit only because Advantage keeps the higher. The GM plays the wolf and the companion Bram
/// until the turn is back with the player.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn help_without_an_ally_serves_the_next_ally_not_the_helper() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let (fighter, fighter_state) = rift_member(1, "bram", Some("companion"));
    let scenario = json!({
        "id": "help-no-ally",
        "description": "Neri Helps against the wolf; her own Opportunity Attack misses without Advantage; Bram's swing has it.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state}}],
        "participants": [bard, fighter],
        "rolls": [{"sides": 20, "value": 20}, {"sides": 20, "value": 10}, {"sides": 20, "value": 1},
                  {"sides": 20, "value": 1},
                  {"sides": 20, "value": 2}, {"sides": 20, "value": 19}, {"sides": 6, "value": 3},
                  {"sides": 6, "value": 4}],
        "steps": [
            {
                "kind": "gm_turn",
                "message": "I feint at the wolf so Bram can land a blow.",
                "replies": [
                    wolf(),
                    hostile("neri", "wolf-1"),
                    tool("start_group_combat_encounter", json!({
                        "combatants": ["neri", "wolf-1", "bram"],
                        "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                     body("wolf-1", [5.0, 0.0, 0.0], "beast"),
                                                     body("bram", [10.0, 0.0, 0.0], "humanoid")])]})),
                    tool("help_srd_attack_action", json!({
                        "actor": "neri", "actor_state": "neri", "target_state": "wolf-1", "target_distance": 5})),
                    tool("end_combat_turn", json!({})),
                    tool("move_srd_scene_creature", json!({"actor_state": "wolf-1", "destination": [10, 5, 0]})),
                    tool("prepare_srd_coordinate_opportunity", json!({
                        "reactor_state": "neri", "actor_can_see_target": true, "target_can_see_actor": true,
                        "take_reaction": true, "weapon": "dagger"})),
                    tool("resolve_opportunity_attack", json!({
                        "target_is_charmer": false, "fear_source_in_sight": false, "advantage": false,
                        "disadvantage": false})),
                    tool("complete_srd_coordinate_movement", json!({"continue_movement": false})),
                    tool("end_combat_turn", json!({})),
                    bram_swings_at_wolf(),
                    tool("end_combat_turn", json!({})),
                    {"kind": "narration", "text": "Neri's dagger glances off the wolf; Bram's greatsword bites deep."}
                ],
                "expect": [
                    {"subject": "receipt", "path": ["status"], "equals": "committed"},
                    {"subject": "state", "path": [LASTING, "turn_effects"], "equals": []}
                ]
            }
        ]
    });
    let mut wolf_hp = None;
    let result = play_then(scenario, |directory| {
        passes_startup_check(directory);
        let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
        let entities: J = connection
            .query_row("SELECT value_json FROM campaign_state WHERE state_key = 'entities'", [], |row| {
                row.get::<_, String>(0)
            })
            .map_or(J::Null, |text| serde_json::from_str(&text).unwrap());
        wolf_hp = entities["wolf-1"]["hp"].as_i64();
    });
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    if let Some(hp) = wolf_hp {
        assert!(hp < 11, "Bram's swing hit with Advantage: the wolf has {hp} HP");
    }
}

/// Bram stabilizes Neri, dying at 0 Hit Points, with his Healer's Kit: one use spent, Neri
/// stable. A second try is refused because a stable creature is not dying.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_healers_kit_stabilizes_a_dying_ally() {
    let (bard, mut bard_state) = rift_member(0, "neri", None);
    let (fighter, fighter_state) = rift_member(1, "bram", None);
    bard_state["hp"] = json!(0);
    bard_state["conditions"] = json!(["unconscious"]);
    let scenario = json!({
        "id": "healers-kit",
        "description": "Out of a fight, Bram uses his Healer's Kit on Neri at 0 Hit Points.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state}}],
        "participants": [bard, fighter],
        "rolls": [{"sides": 4, "value": 2}],
        "steps": [{
            "kind": "gm_turn",
            "message": "Bram kneels by Neri with his kit.",
            "replies": [
                tool("use_srd_healers_kit", json!({"actor": "bram", "actor_state": "bram", "target_state": "neri"})),
                tool("use_srd_healers_kit", json!({"actor": "bram", "actor_state": "bram", "target_state": "neri"})),
                {"kind": "narration", "text": "Bram binds the wound."}
            ],
            "expect": [
                {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
                {"subject": "tool_results", "path": [1, "result", "reason"],
                 "equals": "Only a dying creature at 0 Hit Points can be stabilized."},
                {"subject": "state", "path": [ENTITIES, "neri", "stable"], "equals": true},
                {"subject": "state", "path": [ENTITIES, "bram", "healers_kit_uses"], "equals": 9}
            ]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Rift members `dying-1` to `dying-<count>`, each at 0 Hit Points and not stable.
fn dying_creatures(count: usize) -> JsonMap {
    (1..=count)
        .map(|n| {
            let id = format!("dying-{n}");
            let (_, mut state) = rift_member(0, &id, None);
            state["hp"] = json!(0);
            state["conditions"] = json!(["unconscious"]);
            (id, state)
        })
        .collect()
}

/// Bram stabilizes `dying-<n>` with his Healer's Kit.
fn kit_on(n: usize) -> J {
    tool(
        "use_srd_healers_kit",
        json!({"actor": "bram", "actor_state": "bram", "target_state": format!("dying-{n}")}),
    )
}

/// Bram's carried items from the Rift, with or without a Healer's Kit.
fn bram_inventory(with_kit: bool) -> J {
    let mut items = vec![
        "chain_mail",
        "greatsword",
        "flail",
        "javelin",
        "dungeoneers_pack",
        "gp",
        "spear",
        "shortbow",
        "arrow",
        "gaming_set_dice",
        "healers_kit",
        "quiver",
        "travelers_clothes",
    ];
    if !with_kit {
        items.retain(|item| *item != "healers_kit");
    }
    json!(items)
}

/// Each Healer's Kit has its own ten uses. With two kits, the first opens at 10 and is used up on the
/// tenth patient; it leaves the pack and the second opens at 10 for the eleventh. Later, with that
/// kit at its last use and a third kit bought, the last use empties the second kit and the bought
/// kit opens at 10 for the next patient.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn each_healers_kit_has_its_own_ten_uses() {
    // Each stabilized creature rolls 1d4 for the hours until it regains 1 Hit Point.
    let roll = json!({"sides": 4, "value": 2});
    let (fighter, mut fighter_state) = rift_member(1, "bram", None);
    fighter_state["inventory_quantities"]["healers_kit"] = json!(2);
    let mut entities = dying_creatures(11);
    let first_fighter = fighter.clone();
    entities.insert("bram".into(), fighter_state);
    let eleven_rolls = vec![roll.clone(); 11];
    let first_ten: Vec<J> = (1..=10)
        .map(kit_on)
        .chain([json!({"kind": "narration", "text": "Bram works down the line."})])
        .collect();
    let result = play(json!({
        "id": "healers-kit-uses",
        "description": "Bram uses two Healer's Kits on eleven patients.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": entities}],
        "participants": [first_fighter],
        "rolls": eleven_rolls,
        "steps": [
            {
                "kind": "gm_turn",
                "message": "Bram tends the wounded.",
                "replies": first_ten,
                "expect": [
                    {"subject": "tool_results", "path": [9, "result", "status"], "equals": "action_committed"},
                    {"subject": "state", "path": [ENTITIES, "dying-10", "stable"], "equals": true},
                    {"subject": "state", "path": [ENTITIES, "bram", "inventory_quantities", "healers_kit"], "equals": 1},
                    {"subject": "state", "path": [ENTITIES, "bram", "healers_kit_uses"], "equals": null}
                ]
            },
            {
                "kind": "gm_turn",
                "message": "Bram opens his second kit for the last of them.",
                "replies": [kit_on(11), {"kind": "narration", "text": "The second kit is open."}],
                "expect": [
                    {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
                    {"subject": "state", "path": [ENTITIES, "bram", "inventory_quantities", "healers_kit"], "equals": 1},
                    {"subject": "state", "path": [ENTITIES, "bram", "healers_kit_uses"], "equals": 9}
                ]
            }
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());

    // A purchase is Campaign File bookkeeping, so the bought kit is already in the pack here.
    let (_, mut bought_state) = rift_member(1, "bram", None);
    bought_state["inventory_quantities"]["healers_kit"] = json!(2);
    bought_state["inventory_quantities"]["gp"] = json!(13);
    bought_state["healers_kit_uses"] = json!(1);
    let mut entities = dying_creatures(2);
    entities.insert("bram".into(), bought_state);
    let result = play(json!({
        "id": "healers-kit-bought",
        "description": "Bram's second kit has one use left and he has bought a third.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": entities}],
        "participants": [fighter],
        "rolls": [roll.clone(), roll],
        "steps": [{
            "kind": "gm_turn",
            "message": "Bram tends two more with the kit he bought for 5 gp.",
            "replies": [kit_on(1), kit_on(2), {"kind": "narration", "text": "Bram opens the new kit."}],
            "expect": [
                {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
                {"subject": "tool_results", "path": [1, "result", "status"], "equals": "action_committed"},
                {"subject": "state", "path": [ENTITIES, "dying-2", "stable"], "equals": true},
                {"subject": "state", "path": [ENTITIES, "bram", "inventory_quantities", "healers_kit"], "equals": 1},
                {"subject": "state", "path": [ENTITIES, "bram", "inventory"], "equals": bram_inventory(true)},
                {"subject": "state", "path": [ENTITIES, "bram", "healers_kit_uses"], "equals": 9}
            ]
        }]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bram's only kit has one use left. Spending it takes the kit out of his pack, and the next try
/// is refused because he carries no Healer's Kit.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_used_up_healers_kit_leaves_the_pack() {
    let (fighter, mut fighter_state) = rift_member(1, "bram", None);
    fighter_state["healers_kit_uses"] = json!(1);
    let mut entities = dying_creatures(2);
    entities.insert("bram".into(), fighter_state);
    let scenario = json!({
        "id": "healers-kit-used-up",
        "description": "Bram spends his kit's last use, then has no kit for the next patient.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": entities}],
        "participants": [fighter],
        "rolls": [{"sides": 4, "value": 2}],
        "steps": [{
            "kind": "gm_turn",
            "message": "Bram tends both of them.",
            "replies": [kit_on(1), kit_on(2), {"kind": "narration", "text": "The kit is empty."}],
            "expect": [
                {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
                {"subject": "tool_results", "path": [1, "result", "reason"], "equals": "No Healer's Kit carried."},
                {"subject": "state", "path": [ENTITIES, "dying-1", "stable"], "equals": true},
                {"subject": "state", "path": [ENTITIES, "dying-2", "stable"], "equals": false},
                {"subject": "state", "path": [ENTITIES, "bram", "inventory_quantities", "healers_kit"], "equals": 0},
                {"subject": "state", "path": [ENTITIES, "bram", "inventory"], "equals": bram_inventory(false)},
                {"subject": "state", "path": [ENTITIES, "bram", "healers_kit_uses"], "equals": null}
            ]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The party's Long Rest in one call: eight hours pass once, Bram's Second Wind and Neri's Hit
/// Points come back, and a member at 0 Hit Points is left out by name. A rest during a fight is
/// refused.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_party_rests_together() {
    let (bard, mut bard_state) = rift_member(0, "neri", None);
    let (fighter, mut fighter_state) = rift_member(1, "bram", None);
    let (cleric, mut cleric_state) = rift_member(2, "ilsa", None);
    bard_state["hp"] = json!(4);
    fighter_state["resources"]["second_wind"] = json!(0);
    cleric_state["hp"] = json!(0);
    cleric_state["conditions"] = json!(["unconscious"]);
    let scenario = json!({
        "id": "party-rest",
        "description": "Neri, Bram and Ilsa (at 0 HP) take a Long Rest together.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state, "ilsa": cleric_state}}],
        "participants": [bard, fighter, cleric],
        "rolls": [],
        "steps": [{
            "kind": "gm_turn",
            "message": "We make camp for the night.",
            "replies": [
                tool("take_srd_party_rest", json!({"kind": "long", "members": ["neri", "bram", "ilsa"]})),
                {"kind": "narration", "text": "The night passes quietly."}
            ],
            "expect": [
                {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
                {"subject": "state", "path": [ENTITIES, "neri", "hp"], "equals": 9},
                {"subject": "state", "path": [ENTITIES, "bram", "resources", "second_wind"], "equals": 2},
                {"subject": "state", "path": [ENTITIES, "ilsa", "hp"], "equals": 0}
            ]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// How SRD Lite says a press on this tool's control runs.
fn declared_control(tool: &str) -> J {
    let text = std::fs::read_to_string(repository().join("rulesets/srd-lite/runtime/ruleset.yaml")).unwrap();
    let runtime = sylvia_base::yaml::safe_load(&text).unwrap().to_json().unwrap();
    runtime["tools"][tool]["metadata"]["player_controls"].clone()
}

/// What the page shows before a rest runs: the `player_controls.preview` card SRD Lite declares for
/// the party's rest, for a press on this `kind`.
fn rest_question(kind: &str) -> JsonMap {
    let card = &declared_control("take_srd_party_rest")["preview"];
    let parameters = JsonMap::from_iter([("kind".to_owned(), json!(kind))]);
    project_result_card(Some(card), &parameters, &JsonMap::new()).expect("the rest declares its card")
}

/// The rules' clock in the saved campaign: two ticks to a round, ten rounds to a minute.
fn hours_on_the_clock(directory: &Path) -> i64 {
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let saved: String = connection
        .query_row("SELECT value_json FROM campaign_state WHERE state_key = 'state'", [], |row| row.get(0))
        .unwrap();
    let state: J = serde_json::from_str(&saved).unwrap();
    let ticks = state["lasting_tick"].as_i64().expect("the rest moved the clock");
    assert_eq!(ticks % (2 * 10 * 60), 0, "a rest takes whole hours");
    ticks / (2 * 10 * 60)
}

/// The question before a rest names the hours that rest really takes: each kind is played from a
/// fresh clock, and the clock is read against the first number of its sentence.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_rest_takes_the_hours_its_question_names() {
    for (kind, title) in [("short", "Short Rest"), ("long", "Long Rest")] {
        let question = rest_question(kind);
        assert_eq!(question["title"], json!(title));
        let sentence = question["subtitle"].as_str().unwrap();
        let named: i64 =
            sentence.split(' ').next().unwrap().parse().expect("the sentence starts with its hours");
        let (bard, bard_state) = rift_member(0, "neri", None);
        let (fighter, fighter_state) = rift_member(1, "bram", None);
        let scenario = json!({
            "id": format!("party-{kind}-rest-hours"),
            "description": format!("Neri and Bram take a {title}."),
            "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state}}],
            "participants": [bard, fighter],
            "rolls": [],
            "steps": [{
                "kind": "gm_turn",
                "message": "We rest here.",
                "replies": [
                    tool("take_srd_party_rest", json!({"kind": kind, "members": ["neri", "bram"]})),
                    {"kind": "narration", "text": "The party rests."}
                ],
                "expect": [
                    {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"}
                ]
            }]
        });
        let result = play_then(scenario, |directory| {
            passes_startup_check(directory);
            assert_eq!(hours_on_the_clock(directory), named, "{sentence}");
        });
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// After a Short Rest, each press on Spend a Hit Die runs by itself, with no question: one die
/// rolled, one die gone, and the healing in place before the player decides on the next.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn each_press_on_spend_a_hit_die_spends_one() {
    let control = declared_control("take_srd_short_rest_hit_die");
    assert_eq!(control, json!({"confirmation": "none", "response": "automatic"}));
    let (fighter, mut state) = ready_member("last-cart-through", 0, "bram", None);
    let dice = state["resources"]["hit_die"].as_i64().unwrap();
    let bonus = state["constitution_modifier"].as_i64().unwrap();
    assert_eq!(dice, 2);
    state["hp"] = json!(1);
    let press = |left: i64, hp: i64| {
        let mut press = sheet_action("spend-hit-die", "bram");
        press["expect"] = json!([
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            {"subject": "state", "path": [ENTITIES, "bram", "resources", "hit_die"], "equals": left},
            {"subject": "state", "path": [ENTITIES, "bram", "hp"], "equals": hp}]);
        press
    };
    // The page asks for this answer by itself, because the control runs on its press.
    let answer = |words: &str, left: i64| {
        json!({"kind": "player_action_response", "automatic": true,
               "replies": [{"kind": "narration", "text": words}],
               "expect": [{"subject": "state", "path": [ENTITIES, "bram", "resources", "hit_die"],
                           "equals": left}]})
    };
    let scenario = json!({
        "id": "hit-dice-one-by-one",
        "description": "Bram takes a Short Rest and spends his Hit Dice one press at a time.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [fighter],
        "rolls": [{"sides": 10, "value": 4}, {"sides": 10, "value": 3}],
        "steps": [{
            "kind": "gm_turn",
            "message": "We take an hour.",
            "replies": [
                tool("take_srd_party_rest", json!({"kind": "short", "members": ["bram"]})),
                {"kind": "narration", "text": "An hour passes."}
            ],
            "expect": [
                {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"}
            ]
        }, press(1, 5 + bonus), answer("The ache eases.", 1),
           press(0, 8 + 2 * bonus), answer("He laces his boots.", 0)]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A whole-party milestone is one call: the two characters still owed it earn their target level,
/// the one who already has it is named on the card and left as he was, and the same award again
/// reaches no one and is refused.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_whole_party_milestone_is_one_call() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let (fighter, mut fighter_state) = rift_member(1, "bram", Some("companion"));
    let (cleric, cleric_state) = rift_member(2, "oren", Some("companion"));
    fighter_state["advancement_awards"] = json!(["ra-01-road-refuge"]);
    fighter_state["advancement_target"] = json!(2);
    let award = || {
        tool(
            "award_srd_party_advancement",
            json!({
            "members": ["neri", "bram", "oren"], "award_id": "ra-01-road-refuge", "xp": 0,
            "evidence": "The party reached Thornwall refuge after the road fight."}),
        )
    };
    let result = play(json!({
        "id": "party-milestone", "description": "The party reaches the refuge and earns its milestone.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state,
                                                        "oren": cleric_state}},
                          {"key": "state", "value": rift_041_state()}],
        "participants": [bard, fighter, cleric], "rolls": [],
        "steps": [
            {"kind": "gm_turn", "message": "We reach the refuge.", "replies": [
                award(), {"kind": "narration", "text": "Thornwall's gate opens."}
            ], "expect": [
                {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
                {"subject": "tool_results", "path": [0, "result", "result", "result_card", "summary"], "equals": [
                    {"label": "Party members", "value": 2, "emphasis": false}]},
                {"subject": "state", "path": [ENTITIES, "neri", "advancement_target"], "equals": 2},
                {"subject": "state", "path": [ENTITIES, "oren", "advancement_awards"],
                 "equals": ["ra-01-road-refuge"]},
                {"subject": "state", "path": [ENTITIES, "bram", "advancement_awards"],
                 "equals": ["ra-01-road-refuge"]}
            ]},
            {"kind": "gm_turn", "message": "Do we level again?", "replies": [
                award(), {"kind": "narration", "text": "Not yet."}
            ], "expect": [
                {"subject": "tool_results", "path": [0, "result", "status"], "equals": "rejected"},
                {"subject": "state", "path": [ENTITIES, "neri", "advancement_awards"],
                 "equals": ["ra-01-road-refuge"]}
            ]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Two wolves of one stat block are one call: each gets its own state, under its own ID and name,
/// from the same statistics.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn two_wolves_of_one_stat_block_are_one_call() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut pack = wolf();
    pack["arguments"]["more_individuals"] = json!([{"creature_id": "wolf-2", "name": "Gray Wolf"}]);
    let result = play(json!({
        "id": "wolf-pack", "description": "The GM prepares two wolves of one stat block at once.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [],
        "steps": [{"kind": "gm_turn", "message": "Two wolves step onto the road.", "replies": [
            pack,
            {"kind": "narration", "text": "Two wolves step out of the trees."}
        ], "expect": [
            {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [ENTITIES, "wolf-1", "name"], "equals": "Wolf"},
            {"subject": "state", "path": [ENTITIES, "wolf-2", "hp"], "equals": 11},
            {"subject": "state", "path": [ENTITIES, "wolf-2", "name"], "equals": "Gray Wolf"},
            {"subject": "state", "path": [ENTITIES, "wolf-2", "armor_class"], "equals": 12},
            {"subject": "state", "path": [ENTITIES, "wolf-2", "saving_throw_modifiers", "dexterity"], "equals": 2}
        ]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A starter character from `app-data/campaign/srd-starters.json` as `id`, played by the player;
/// the Ruleset calculates its derived fields, as the Builder does.
fn starter(kind: &str, id: &str) -> (J, J) {
    starter_with(kind, id, |_, _| {})
}

/// [`starter`], with `edit` changing the character's data and saved state first.
fn starter_with(kind: &str, id: &str, edit: impl FnOnce(&mut JsonMap, &mut JsonMap)) -> (J, J) {
    let starters = read_json("app-data/campaign/srd-starters.json");
    let character = starters.as_array().unwrap().iter().find(|c| c["id"] == kind).unwrap();
    let record = read_json("rulesets/srd-lite/package-record.json");
    let declaration = &record["participant_artifacts"][0];
    let mut data = character["participant"].as_object().unwrap().clone();
    data.insert("party_role".into(), J::from("player_character"));
    let mut entity_state = character["entity_state"].as_object().unwrap().clone();
    edit(&mut data, &mut entity_state);
    let calculations: Vec<J> = declaration["initial_state_calculations"].as_array().unwrap().clone();
    let state = materialize_initial_character_state(
        &J::Object(data.clone()),
        &entity_state,
        declaration["entity_state_schema"].as_object().unwrap(),
        &calculations,
        declaration.get("initial_state_validation"),
        character.get("setting_data"),
    )
    .unwrap();
    let participant =
        json!({"id": id, "kind": declaration["kind"], "schema_id": declaration["schema_id"], "data": data});
    (participant, J::Object(state))
}

/// The Ruleset's check of a new character works every value out for each ready-made character, one
/// of each class, so none of them is refused at a campaign's start.
#[test]
fn every_ready_made_character_passes_the_rules_check() {
    let starters = read_json("app-data/campaign/srd-starters.json");
    let kinds: Vec<&str> = starters.as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(kinds.len(), 12);
    for kind in kinds {
        assert!(starter(kind, kind).1.as_object().is_some_and(|state| !state.is_empty()), "{kind}");
    }
}

/// The same characters with references to their melee weapons only, as the schema allows. The check
/// looks for the ranged ones too, finds none and needs none.
#[test]
fn every_ready_made_character_may_carry_melee_weapons_only() {
    let starters = read_json("app-data/campaign/srd-starters.json");
    for kind in starters.as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()) {
        let (_, state) = starter_with(kind, kind, |_, state| {
            state["weapon_sets"]["active_set"] = J::from("melee");
            state["weapon_sets"]["ranged"] = json!({"main_hand": null, "off_hand": null});
            let held = state["weapon_sets"]["melee"].clone();
            let copy = |hand: &str| match held[hand].as_str() {
                None | Some("shield") => J::Null,
                Some(_) => J::from(1),
            };
            let melee = json!({"main_hand": copy("main_hand"), "off_hand": copy("off_hand")});
            state.insert("weapon_copy_refs".into(), json!({"melee": melee}));
        });
        assert!(state["weapon_copy_refs"]["melee"].is_object(), "{kind}");
    }
}

fn mara(path: &[&str], equals: J) -> J {
    let mut full = vec![json!(ENTITIES), json!("mara")];
    full.extend(path.iter().map(|part| json!(part)));
    json!({"subject": "state", "path": full, "equals": equals})
}

fn tess(path: &[&str], equals: J) -> J {
    let mut full = vec![json!(ENTITIES), json!("tess")];
    full.extend(path.iter().map(|part| json!(part)));
    json!({"subject": "state", "path": full, "equals": equals})
}

fn rage() -> J {
    tool("use_srd_rage", json!({"actor": "mara"}))
}

/// Mara's greataxe swing at the wolf beside her: Strength, two-handed.
fn mara_swings() -> J {
    tool(
        "resolve_combat_attack",
        json!({
        "actor": "mara", "target": "wolf-1", "weapon": "greataxe", "attack_sequence": "primary",
        "use_graze_on_miss": false, "attack_mode": "melee", "attack_ability": "strength",
        "circumstantial_modifier": 0, "advantage": false, "disadvantage": false,
        "target_is_charmer": false, "fear_source_in_sight": false, "wielding_two_handed": true}),
    )
}

/// Mara Flint, the starter Barbarian (level 1, Strength 17), against the sturdy wolf 5 ft away,
/// her turn first. The first step's replies start the fight.
fn barbarian_fight(id: &str, mara_state: impl FnOnce(&mut J), steps: Vec<J>, rolls: Vec<J>) -> JsonMap {
    barbarian_fight_after(id, mara_state, vec![], steps, rolls)
}

/// [`barbarian_fight`], with `before` played once the wolf is there and before the fight starts.
fn barbarian_fight_after(
    id: &str,
    mara_state: impl FnOnce(&mut J),
    before: Vec<J>,
    mut steps: Vec<J>,
    rolls: Vec<J>,
) -> JsonMap {
    let (barbarian, mut state) = starter("barbarian", "mara");
    mara_state(&mut state);
    let start = tool(
        "start_combat_encounter_entities",
        json!({
            "first_actor": "mara", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("mara", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [5.0, 0.0, 0.0], "beast")])]}),
    );
    let start = [vec![sturdy_wolf()], before, vec![start]].concat();
    steps[0]["replies"].as_array_mut().unwrap().splice(0..0, start);
    let mut all_rolls = vec![d20(15), d20(5)];
    all_rolls.extend(rolls);
    play(json!({
        "id": id, "description": "The starter barbarian fights a wolf.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"mara": state}}],
        "participants": [barbarian], "rolls": all_rolls, "steps": steps
    }))
}

fn step(message: &str, mut replies: Vec<J>, expect: J) -> J {
    replies.push(json!({"kind": "narration", "text": "The fight goes on."}));
    json!({"kind": "gm_turn", "message": message, "replies": replies, "expect": expect})
}

/// Rage: Mara spends a Bonus Action and a use, gains Resistance to Bludgeoning, Piercing and
/// Slashing, and her Strength greataxe hit adds +2. 6 + 3 Strength + 2 Rage = 11.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn rage_adds_its_damage_and_resists_physical_damage() {
    let result = barbarian_fight(
        "rage-damage",
        |_| {},
        vec![step(
            "I rage and cleave the wolf.",
            vec![rage(), mara_swings()],
            json!([
                committed(2),
                committed(3),
                wolf_hp(29),
                mara(&["rage_active"], json!(true)),
                mara(&["resources", "rage"], json!(1)),
                mara(&["bonus_action"], json!(0)),
                mara(&["damage_resistances"], json!(["bludgeoning", "piercing", "slashing"]))
            ]),
        )],
        vec![d20(14), json!({"sides": 12, "value": 6})],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The Rage lasts through the turn it starts and a turn with an attack roll, and ends at the end
/// of a turn without one; its resistances go with it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn rage_lasts_while_she_attacks_and_ends_when_she_stops() {
    let result = barbarian_fight(
        "rage-duration",
        |_| {},
        vec![
            step(
                "I rage and swing at the wolf.",
                vec![rage(), mara_swings(), ends_the_turn(), ends_the_turn()],
                json!([mara(&["rage_active"], json!(true))]),
            ),
            step(
                "I swing again.",
                vec![mara_swings(), ends_the_turn(), ends_the_turn()],
                json!([mara(&["rage_active"], json!(true))]),
            ),
            step(
                "I hold back and watch it.",
                vec![ends_the_turn(), ends_the_turn()],
                json!([mara(&["rage_active"], json!(false)), mara(&["damage_resistances"], json!([]))]),
            ),
        ],
        vec![d20(2), d20(3)],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Outside a fight a Rage gives Advantage on a Strength check (both d20s roll, the higher kept; no
/// Bonus Action is spent), and advancing time ends it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn rage_gives_strength_advantage_and_time_ends_it() {
    let (barbarian, state) = starter("barbarian", "mara");
    let result = play(json!({
        "id": "rage-strength", "description": "The starter barbarian rages to force a gate.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"mara": state}}],
        "participants": [barbarian], "rolls": [d20(3), d20(18)],
        "steps": [
            step("I rage and heave the gate open.", vec![
                rage(),
                tool("d20_test", json!({"actor": "mara", "actor_state": "mara", "kind": "ability_check",
                                        "ability": "strength", "skill": "athletics", "target_number": 15,
                                        "circumstantial_modifier": 0, "advantage": false,
                                        "disadvantage": false}))],
                json!([
                    committed(0),
                    committed(1),
                    {"subject": "tool_results", "path": [1, "result", "result", "result_card", "details", 0, "value"],
                     "equals": [18, 3]},
                    mara(&["rage_active"], json!(true)),
                    mara(&["resources", "rage"], json!(1))
                ])),
            step("We rest a minute.", vec![tool("advance_srd_lasting_time", json!({"elapsed_rounds": 10}))],
                 json!([committed(0), mara(&["rage_active"], json!(false)), mara(&["damage_resistances"], json!([]))]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// With no Rage uses left, the GM's call is refused, naming why.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn rage_refuses_without_a_use_left() {
    let result = barbarian_fight(
        "rage-no-uses",
        |state| state["resources"]["rage"] = json!(0),
        vec![step(
            "I rage.",
            vec![rage()],
            json!([{"subject": "tool_results", "path": [2, "result", "reason"],
                    "equals": "The Barbarian has no Rage uses left. One comes back on a Short Rest and all on a Long Rest."},
                   mara(&["resources", "rage"], json!(0))]),
        )],
        vec![],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

fn lay_on_hands(arguments: J) -> J {
    let mut all = json!({"actor": "tess", "target_state": "tess"});
    for (key, value) in arguments.as_object().unwrap() {
        all[key] = value.clone();
    }
    tool("use_srd_lay_on_hands", all)
}

/// Tess Rowan, the starter Paladin (level 1, a pool of 5), outside a fight.
fn paladin_scene(id: &str, tess_state: impl FnOnce(&mut J), steps: Vec<J>, rolls: Vec<J>) -> JsonMap {
    let (paladin, mut state) = starter("paladin", "tess");
    tess_state(&mut state);
    play(json!({
        "id": id, "description": "The starter paladin tends wounds.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"tess": state}}],
        "participants": [paladin], "rolls": rolls, "steps": steps
    }))
}

/// Lay on Hands restores Hit Points from the pool: 4 of 5, leaving 1.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn lay_on_hands_heals_from_the_pool() {
    let result = paladin_scene(
        "lay-on-hands-heal",
        |state| state["hp"] = json!(5),
        vec![step(
            "I lay hands on my own wounds.",
            vec![lay_on_hands(json!({"healing": 4}))],
            json!([committed(0), tess(&["hp"], json!(9)), tess(&["resources", "lay_on_hands"], json!(1))]),
        )],
        vec![],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Curing poison costs 5 from the pool and restores no Hit Points, so its card has no "HP restored"
/// row; an empty pool then refuses.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn lay_on_hands_cures_poison_and_keeps_to_its_pool() {
    let result = paladin_scene(
        "lay-on-hands-poison",
        |state| {
            state["hp"] = json!(5);
            state["conditions"] = json!(["poisoned"]);
        },
        vec![step(
            "I purge the poison.",
            vec![lay_on_hands(json!({"cure_poison": true})), lay_on_hands(json!({"healing": 1}))],
            json!([
                committed(0),
                tess(&["conditions"], json!([])),
                tess(&["hp"], json!(5)),
                tess(&["resources", "lay_on_hands"], json!(0)),
                {"subject": "tool_results", "path": [0, "result", "result", "result_card", "summary"], "equals": [
                    {"label": "Paladin", "value": "Tess Rowan", "emphasis": false},
                    {"label": "Creature", "value": "Tess Rowan", "emphasis": false},
                    {"label": "Condition", "value": "Poisoned removed", "emphasis": false},
                    {"label": "Pool left", "value": 0, "emphasis": false}]},
                {"subject": "tool_results", "path": [1, "result", "reason"], "equals":
                 "The Lay on Hands pool doesn't hold that many Hit Points; its remaining Hit Points are in the \
                  Paladin's resources (lay_on_hands). Check input 'healing'."}
            ]),
        )],
        vec![],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// In a fight on the map Lay on Hands is a touch: the wolf 30 ft away is refused; Tess's own
/// wounds take her Bonus Action.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn lay_on_hands_is_a_touch_in_a_fight() {
    let result = paladin_scene(
        "lay-on-hands-touch",
        |state| state["hp"] = json!(8),
        vec![step(
            "I lay hands on myself.",
            vec![
                sturdy_wolf(),
                tool(
                    "start_combat_encounter_entities",
                    json!({
                "first_actor": "tess", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("tess", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [30.0, 0.0, 0.0], "beast")])]}),
                ),
                lay_on_hands(json!({"target_state": "wolf-1", "healing": 1})),
                lay_on_hands(json!({"healing": 2})),
            ],
            json!([
                {"subject": "tool_results", "path": [2, "result", "reason"],
                 "equals": "Lay on Hands is a touch; the creature must be within 5 feet. Check input 'target_state'."},
                committed(3),
                tess(&["hp"], json!(10)),
                tess(&["resources", "lay_on_hands"], json!(3)),
                tess(&["bonus_action"], json!(0))
            ]),
        )],
        vec![d20(15), d20(5)],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Luma Ash, the starter Sorcerer, with True Strike in place of Light.
fn luma_with_true_strike() -> (J, J) {
    starter_with("sorcerer", "luma", |data, state| {
        // The starter carries two daggers, but prepares a spear and only lists her arcane focus.
        // True Strike requires the equipped weapon itself as its priced material.
        state["weapon_sets"]["melee"]["main_hand"] = json!("dagger");
        state["spell_materials"].as_array_mut().unwrap().push(json!({
            "components": ["true_strike.1"], "id": "dagger", "inventory_item": "dagger",
            "kind": "specific", "quantity": 1, "value_cp": 200}));
        for spells in [&mut data["spellcasting_grants"][0]["spells"], &mut state["prepared_spells"]] {
            for spell in spells.as_array_mut().unwrap() {
                if spell == "light" {
                    *spell = json!("true_strike");
                }
            }
        }
    })
}

/// True Strike in a fight: Luma's dagger reaches the wolf beside her, so the spell begins and
/// its attack lands. The range-and-reach check is one the engine can read.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn true_strike_begins_against_a_creature_in_reach() {
    let (sorcerer, mut state) = luma_with_true_strike();
    // Start with the weapon already held, including the grasp the scene's anatomy check reads.
    state["held_items"] = json!(["dagger"]);
    let mut luma = body("luma", [0.0, 0.0, 0.0], "humanoid");
    luma["metadata"]["srd_hand_occupancy"] = json!({
        "capacity": 2, "holdings": [{"inventory_item": "dagger", "hand_indices": [0]}],
        "footprint": luma["footprint"], "height": luma["height"], "form_source_id": null,
        "held_items": ["dagger"], "worn_shield_inventory_item": null,
    });
    let result = play(json!({
        "id": "true-strike-reach", "description": "The starter sorcerer casts True Strike with her dagger.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"luma": state}}],
        "participants": [sorcerer],
        "rolls": [d20(15), d20(5), d20(14), {"sides": 4, "value": 3}],
        "steps": [step("I guide my dagger into the wolf with True Strike.", vec![
            sturdy_wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "luma", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![luma, body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
            tool("begin_srd_spell_action", json!({
                "spell": "true_strike", "caster": "luma", "caster_state": "luma", "target": "wolf-1",
                "slot_resource": "cantrip",
                "verbal_component_available": true, "somatic_component_available": true,
                "material_component_available": true, "material_item_ids": ["dagger"],
                "true_strike_weapon": "dagger", "true_strike_attack_mode": "melee",
                "true_strike_damage_choice": "weapon", "true_strike_two_handed": false})),
            tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
        ], json!([committed(2), committed(3),
            {"subject": "tool_results", "path": [3, "result", "result", "result_card", "details", 2],
             "equals": {"label": "Target AC", "value": 12, "emphasis": false}}]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A feature tile on the Character panel, for `actor`.
fn sheet_action(action: &str, actor: &str) -> J {
    json!({"kind": "player_action",
           "source": {"kind": "panel", "surface_id": "dnd-character", "action_id": action},
           "selection": {"actor": actor}, "confirm": true})
}

/// The Cartographer's Wake's rogue Pip takes Cunning Action from the Character panel: Dash
/// doubles her movement for the turn and spends her Bonus Action, so the panel then refuses
/// Disengage before it runs.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_players_rogue_takes_cunning_action_from_the_character_panel() {
    let (rogue, rogue_state) = pip();
    let mut dash = sheet_action("cunning-dash", "pip");
    dash["expect"] = json!([
        {"subject": "receipt", "path": ["status"], "equals": "committed"},
        {"subject": "state", "path": [ENTITIES, "pip", "movement_remaining"], "equals": 60},
        {"subject": "state", "path": [ENTITIES, "pip", "bonus_action"], "equals": 0}]);
    let mut disengage = sheet_action("cunning-disengage", "pip");
    disengage["expect"] = json!([]);
    let scenario = json!({
        "id": "sheet-cunning-action",
        "description": "The player's rogue takes Cunning Action from the Character panel.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"pip": rogue_state}}],
        "participants": [rogue],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
        "steps": [{
            "kind": "gm_turn",
            "message": "A wolf charges Pip.",
            "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "pip", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("pip", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
                {"kind": "narration", "text": "The wolf comes on fast."}
            ],
            "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}]
        }, dash, disengage]
    });
    let result = play(scenario);
    if !in_this_shard("sheet-cunning-action") {
        return;
    }
    let steps = result["steps"].as_array().unwrap();
    for step in &steps[..2] {
        assert_eq!(step["status"], "passed", "{}", serde_json::to_string_pretty(&result).unwrap());
    }
    assert_eq!(steps[2]["failures"][0]["message"], "CommandRejected (player_action_unavailable)");
}

/// The player's fighter (Last Cart Through's level-2 Bram) starts Second Wind and Action Surge from
/// the Character panel in a fight:
/// each tile gives the tool both the character and its state. Wholeness of Body reaches its own
/// rule (an Open Hand Monk of level 6), not a refusal for a missing binding. Cunning Dash is a
/// Rogue's, so his is refused before it runs.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_players_fighter_uses_features_from_the_character_panel() {
    let (fighter, mut fighter_state) = ready_member("last-cart-through", 0, "bram", None);
    fighter_state["hp"] = json!(10);
    let wind = fighter_state["resources"]["second_wind"].as_i64().unwrap();
    let surge = fighter_state["resources"]["action_surge"].as_i64().unwrap();
    let mut second_wind = sheet_action("second-wind", "bram");
    second_wind["expect"] = json!([
        {"subject": "receipt", "path": ["status"], "equals": "committed"},
        {"subject": "state", "path": [ENTITIES, "bram", "resources", "second_wind"], "equals": wind - 1},
        {"subject": "state", "path": [ENTITIES, "bram", "hp"], "equals": 16},
        {"subject": "state", "path": [ENTITIES, "bram", "bonus_action"], "equals": 0},
        // Execute has this one answered, as any action from a panel.
        {"subject": "response_action", "path": ["automatic"], "equals": false}]);
    let mut action_surge = sheet_action("action-surge", "bram");
    action_surge["expect"] = json!([
        {"subject": "receipt", "path": ["status"], "equals": "committed"},
        {"subject": "state", "path": [ENTITIES, "bram", "resources", "action_surge"], "equals": surge - 1}]);
    let mut cunning = sheet_action("cunning-dash", "bram");
    cunning["expect"] = json!([]);
    let mut wholeness = sheet_action("wholeness-of-body", "bram");
    wholeness["expect"] = json!([]);
    let scenario = json!({
        "id": "sheet-features",
        "description": "The player's fighter uses Second Wind and Action Surge from the Character panel.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": fighter_state}}],
        "participants": [fighter],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 10, "value": 4}],
        "steps": [{
            "kind": "gm_turn",
            "message": "A wolf charges Bram.",
            "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "bram", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("bram", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
                {"kind": "narration", "text": "The wolf comes on fast."}
            ],
            "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}]
        }, second_wind, action_surge]
    });
    let result = play(scenario.clone());
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    for (id, step, refusal) in [
        ("sheet-wholeness", wholeness, "RulesetPreconditionRejected (ruleset_precondition_failed)"),
        ("sheet-cunning", cunning, "CommandRejected (player_action_unavailable)"),
    ] {
        let mut unearned = scenario.clone();
        unearned["id"] = json!(id);
        let start = unearned["steps"][0].clone();
        unearned["steps"] = json!([start, step]);
        unearned["rolls"].as_array_mut().unwrap().truncate(2);
        let result = play(unearned);
        if in_this_shard(id) {
            assert_eq!(result["steps"][1]["failures"][0]["message"], refusal, "{id}");
        }
    }
}

/// A companion is the GM's to play: the player can't start a companion's features from the
/// Character panel, though the companion (Last Cart Through's level-2 fighter, beside the player's
/// bard) has a use of each. Second Wind is refused by the control check. Action Surge and Wholeness
/// of Body need the creature's own turn in a fight, which the GM holds for a companion, so the
/// availability check refuses them first. Each is a command refusal before any rule runs; the
/// player's own fighter starts the same tiles in `the_players_fighter_uses_features_from_the_character_panel`.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_character_panel_refuses_a_companions_features() {
    let first_failure = |id: &str, action: &str, actor: &str| {
        let (bard, bard_state) = rift_member(0, "neri", None);
        let (fighter, fighter_state) = ready_member("last-cart-through", 0, "bram", Some("companion"));
        let participants = vec![bard, fighter];
        let entities = json!({"neri": bard_state, "bram": fighter_state});
        let mut step = sheet_action(action, actor);
        step["expect"] = json!([]);
        let result = play(json!({
            "id": id,
            "description": "A Character panel feature tile for one party member.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": entities}],
            "participants": participants,
            "rolls": [],
            "steps": [step]
        }));
        let text = serde_json::to_string_pretty(&result).unwrap();
        assert_eq!(result["steps"][0]["status"], "failed", "{text}");
        result["steps"][0]["failures"][0]["message"].as_str().unwrap_or_default().to_owned()
    };
    if in_this_shard("sheet-companion-second-wind") {
        let refused = first_failure("sheet-companion-second-wind", "second-wind", "bram");
        assert_eq!(refused, "CommandRejected (command_rejected)");
    }
    if in_this_shard("sheet-companion-action-surge") {
        let refused = first_failure("sheet-companion-action-surge", "action-surge", "bram");
        assert!(refused.starts_with("CommandRejected ("), "{refused}");
    }
    if in_this_shard("sheet-companion-wholeness") {
        let refused = first_failure("sheet-companion-wholeness", "wholeness-of-body", "bram");
        assert!(refused.starts_with("CommandRejected ("), "{refused}");
    }
}

/// The lines the GM writes for a wolf's attack before its roll.
const ON_HIT: &str = "The wolf's jaws close on Neri's arm.";
const ON_MISS: &str = "The wolf snaps at empty air as Neri twists away.";
const ON_KILL: &str = "The wolf drags Neri down, and she lies still.";

/// The wolf's Bite on the bard, played with `resolve_adjudicated_creature_attack`, with `extra`
/// arguments (its outcome lines).
fn wolf_attacks(extra: J) -> J {
    let mut attack = wolf_bites(extra);
    attack["tool"] = json!("resolve_adjudicated_creature_attack");
    attack
}

/// The wolf, 5 ft from the bard, goes first; the GM's `turn` replies play its turn, then the fight
/// ends. `bard_hp` sets the bard's hit points; `rolls` follow the two Initiative rolls.
fn wolf_goes_first(
    id: &str,
    bard_hp: i64,
    turn: Vec<J>,
    rolls: Vec<J>,
    expect: J,
    saved: impl FnOnce(&Path),
) -> JsonMap {
    let (bard, mut bard_state) = rift_member(0, "neri", None);
    bard_state["hp"] = json!(bard_hp);
    if bard_hp == 0 {
        bard_state["conditions"] = json!(["unconscious", "prone"]);
    }
    let mut replies = vec![
        wolf(),
        tool(
            "start_combat_encounter_entities",
            json!({
            "first_actor": "wolf-1", "second_actor": "neri", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [5.0, 0.0, 0.0], "beast")])]}),
        ),
    ];
    replies.extend(turn);
    replies.push(ends_the_fight());
    replies.push(json!({"kind": "narration", "text": "The wolf slinks back into the trees."}));
    let mut all_rolls = vec![json!({"sides": 20, "value": 15}), json!({"sides": 20, "value": 5})];
    all_rolls.extend(rolls);
    play_then(
        json!({
            "id": id, "description": "The wolf attacks the bard on its own turn.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
            "participants": [bard], "rolls": all_rolls,
            "steps": [{"kind": "gm_turn", "message": "I watch the wolf.", "replies": replies, "expect": expect}]
        }),
        saved,
    )
}

fn outcome_lines() -> J {
    json!({"on_hit": ON_HIT, "on_miss": ON_MISS, "on_kill": ON_KILL})
}

/// The engine's lines for the player in the GM's call at `index`: its `player_facing` directives.
fn player_lines(index: usize, lines: J) -> J {
    json!({"subject": "tool_results", "path": [index, "result", "result", "narrative_directives"],
           "equals": lines.as_array().unwrap().iter().map(|text| json!({
               "priority": "normal", "source": format!("tool:{}",
                   if index == 2 { "resolve_adjudicated_creature_attack" } else { "end_combat_turn" }),
               "style": "player_facing", "text": text})).collect::<Vec<_>>()})
}

/// The wolf's saved attack result holds the `chosen` line and neither of the others, apart from
/// the receipt's `context`, which echoes the GM's own call. The GM's result is a part of it.
fn only_the_chosen_line_is_saved(directory: &Path, chosen: &str) {
    passes_startup_check(directory);
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let mut statement = connection
        .prepare(
            "SELECT result_json FROM actions WHERE status = 'committed' \
             AND tool_name = 'resolve_adjudicated_creature_attack'",
        )
        .unwrap();
    let saved: Vec<String> = statement.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    assert_eq!(saved.len(), 1, "one attack");
    let mut result: J = serde_json::from_str(&saved[0]).unwrap();
    result.as_object_mut().unwrap().remove("context");
    let text = serde_json::to_string(&result).unwrap();
    for line in [ON_HIT, ON_MISS, ON_KILL] {
        assert_eq!(text.contains(line), line == chosen, "{line:?} in the saved attack result: {text}");
    }
}

/// A hit that leaves the bard standing writes only the GM's `on_hit` line for the player.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_hit_writes_only_its_hit_line() {
    let result = wolf_goes_first(
        "outcome-hit",
        9,
        vec![wolf_attacks(outcome_lines())],
        vec![json!({"sides": 20, "value": 15}), json!({"sides": 6, "value": 2})],
        json!([
            {"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"},
            player_lines(2, json!([ON_HIT])),
            {"subject": "state", "path": [ENTITIES, "neri", "hp"], "equals": 5}
        ]),
        |directory| only_the_chosen_line_is_saved(directory, ON_HIT),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A miss writes only the GM's `on_miss` line, and the turn's end writes its `narration`.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_miss_writes_only_its_miss_line() {
    let ends = "The wolf circles, waiting for an opening.";
    let result = wolf_goes_first(
        "outcome-miss",
        9,
        vec![wolf_attacks(outcome_lines()), tool("end_combat_turn", json!({"narration": ends}))],
        vec![json!({"sides": 20, "value": 2})],
        json!([
            {"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"},
            player_lines(2, json!([ON_MISS])),
            {"subject": "tool_results", "path": [3, "result", "status"], "equals": "action_committed"},
            player_lines(3, json!([ends])),
            {"subject": "state", "path": [ENTITIES, "neri", "hp"], "equals": 9}
        ]),
        |directory| only_the_chosen_line_is_saved(directory, ON_MISS),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A hit that takes the bard from above 0 hit points to 0 writes the `on_kill` line, in place
/// of the `on_hit` line.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_hit_that_drops_the_target_writes_its_kill_line() {
    let result = wolf_goes_first(
        "outcome-kill",
        8,
        vec![wolf_attacks(outcome_lines())],
        vec![json!({"sides": 20, "value": 15}), json!({"sides": 6, "value": 6})],
        json!([
            {"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"},
            player_lines(2, json!([ON_KILL])),
            {"subject": "state", "path": [ENTITIES, "neri", "hp"], "equals": 0}
        ]),
        |directory| only_the_chosen_line_is_saved(directory, ON_KILL),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A hit on a bard already at 0 hit points didn't drop her, so it writes `on_hit`, not `on_kill`.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_hit_on_a_target_already_at_0_writes_its_hit_line() {
    let result = wolf_goes_first(
        "outcome-already-down",
        0,
        vec![wolf_attacks(outcome_lines())],
        vec![
            json!({"sides": 20, "value": 15}),
            json!({"sides": 20, "value": 14}),
            json!({"sides": 6, "value": 2}),
            json!({"sides": 6, "value": 2}),
        ],
        json!([
            {"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"},
            player_lines(2, json!([ON_HIT]))
        ]),
        |directory| only_the_chosen_line_is_saved(directory, ON_HIT),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// SRD Lite before the outcome lines: the saved engine results of a wolf's attack and the end of
/// its turn, played without lines (`tests/vectors/outcome-lines-absent.json`).
const ABSENT_VECTOR: &str = "crates/sylvia-owner/tests/vectors/outcome-lines-absent.json";

/// The saved engine results of the calls `tools` names, in order, with the new optional inputs'
/// echo (`null` when not given) left out of their context.
fn saved_results(directory: &Path, tools: &[&str]) -> Vec<J> {
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let mut statement = connection
        .prepare("SELECT tool_name, result_json FROM actions WHERE status = 'committed' ORDER BY resulting_revision")
        .unwrap();
    let rows: Vec<(String, String)> =
        statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(Result::unwrap).collect();
    rows.into_iter()
        .filter(|(tool, _)| tools.contains(&tool.as_str()))
        .map(|(tool, text)| {
            let mut result: J = serde_json::from_str(&text).unwrap();
            if let Some(context) = result.get_mut("context").and_then(J::as_object_mut) {
                for input in ["on_hit", "on_miss", "on_kill", "narration"] {
                    if let Some(echo) = context.remove(input) {
                        assert_eq!(echo, J::Null, "{tool}: {input} was not given");
                    }
                }
            }
            json!({"tool": tool, "result": result})
        })
        .collect()
}

/// Without lines, a wolf's attack and the end of its turn give exactly the engine results SRD
/// Lite gave before the lines existed (apart from the context's echo of the unset inputs, and the
/// Reaction the start of a fight gives), and write nothing for the player.
/// `SYLVIA_WRITE_OUTCOME_VECTOR=1` writes the vector instead, on a checkout of the earlier SRD Lite.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_attack_without_lines_gives_todays_results() {
    let result = wolf_goes_first(
        "outcome-none",
        9,
        vec![wolf_attacks(json!({})), tool("end_combat_turn", json!({}))],
        vec![json!({"sides": 20, "value": 15}), json!({"sides": 6, "value": 5})],
        json!([
            {"subject": "tool_results", "path": [2, "result", "result", "narrative_directives"], "equals": []},
            {"subject": "tool_results", "path": [3, "result", "result", "narrative_directives"], "equals": []}
        ]),
        |directory| {
            passes_startup_check(directory);
            let results = J::Array(saved_results(
                directory,
                &["resolve_adjudicated_creature_attack", "end_combat_turn"],
            ));
            let path = repository().join(ABSENT_VECTOR);
            if std::env::var_os("SYLVIA_WRITE_OUTCOME_VECTOR").is_some() {
                std::fs::write(&path, format!("{}\n", serde_json::to_string_pretty(&results).unwrap()))
                    .unwrap();
                return;
            }
            let saved: J = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert_eq!(
                serde_json::to_string(&results).unwrap(),
                serde_json::to_string(&saved).unwrap(),
                "the results differ from {ABSENT_VECTOR}"
            );
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A kept object a combatant carries goes into the fight's arena with its holder when the GM's
/// first scene leaves it out: the fight starts on the first call, and the object stands where its
/// holder stands, with its saved size and the holder's plane and light.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_fight_starts_with_a_carried_object_its_scene_left_out() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let dagger = tool(
        "record_srd_lite_exploration_object",
        json!({"object_id": "neri-dagger", "fiction": "Neri's dagger, held in hand",
               "extent": [0.25, 0.1, 1.2], "size_rank": 0, "carried_by": "neri", "movement": "passable"}),
    );
    let at = |index: usize, key: &str| json!([LASTING, "spatial_scene", "entities", index, key]);
    let result = play(json!({
        "id": "carried-object-fight", "description": "A carried kept object joins the arena with its holder.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
        "steps": [
            {"kind": "gm_turn", "message": "The wolf comes at me and I draw my dagger.", "stopped": true,
             "replies": [wolf(), dagger, the_fight_starts()],
             "expect": [
                {"subject": "tool_results", "path": [1, "result", "status"], "equals": "action_committed"},
                {"subject": "tool_results", "path": [2, "result", "status"], "equals": "action_committed"},
                {"subject": "state", "path": at(2, "id"), "equals": "neri-dagger"},
                {"subject": "state", "path": at(2, "map_id"), "equals": "field"},
                {"subject": "state", "path": at(2, "position"), "equals": [0.0, 0.0, 0.0]},
                {"subject": "state", "path": at(2, "height"), "equals": 1.2},
                {"subject": "state", "path": at(2, "movement"), "equals": "passable"},
                {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 2, "metadata", "carried_by"],
                 "equals": "neri"},
                {"subject": "state", "path": [LASTING, "spatial_scene", "entities", 2, "metadata", "plane"],
                 "equals": "material"}]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Three prose replies where a GM-controlled creature's turn needs a tool call: the third mistake
/// in a row stops the turn and asks the player whether to keep trying.
fn three_mistakes(who: &str) -> Vec<J> {
    ["watches", "circles", "waits"]
        .iter()
        .map(|verb| json!({"kind": "narration", "text": format!("{who} {verb}.")}))
        .collect()
}

/// The GM's control when the player's message ended a GM-controlled creature's turn.
const LEFT_TURN: &str = "SYLVIA_GM_LEFT_ACTOR_TURN";

/// The bard ends her turn and the GM `before` plays some of the wolf's (`wolf_x` ft away), then
/// can't finish it; the player then sends `then`. The GM's turn ends are counted in the saved
/// campaign, and must be `turn_ends`.
fn stuck_wolf_turn(id: &str, wolf_x: f64, before: Vec<J>, then: J, turn_ends: i64) -> JsonMap {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut replies = vec![
        wolf(),
        tool(
            "start_combat_encounter_entities",
            json!({
            "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [wolf_x, 0.0, 0.0], "beast")])]}),
        ),
        tool("take_dodge_action", json!({"actor": "neri"})),
        tool("end_combat_turn", json!({})),
    ];
    replies.extend(before);
    replies.extend(three_mistakes("The wolf"));
    let scenario = json!({
        "id": id, "description": "The GM can't finish the wolf's turn, and the player stops it there.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
        "steps": [
            {"kind": "gm_turn", "message": "I dodge and wait for the wolf.", "replies": replies, "fails": true,
             "expect": [{"subject": "control", "path": ["actor_id"], "equals": "wolf-1"},
                        {"subject": "control", "path": ["owner"], "equals": "gm"}]},
            then
        ]
    });
    play_then(scenario, |directory| {
        passes_startup_check(directory);
        let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
        let ended: i64 = connection
            .query_row(
                "SELECT count(*) FROM actions WHERE tool_name = 'end_combat_turn' AND status = 'committed'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(ended, turn_ends, "the committed turn ends");
    })
}

/// The model makes three mistakes in a row on the wolf's turn, and the player stops there and
/// sends their next message ("Stop here", or "Discard and send"). Sylvia ends the wolf's turn
/// through SRD Lite's turn end, with no model call: the wolf does nothing more. The player's turn
/// comes back, and the GM answers knowing the wolf's turn ended. Before this, every later GM turn
/// was still asked to play the wolf, so the game could not go on.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_wolf_turn_the_player_stops_ends_when_they_send() {
    let answer = json!({"kind": "narration", "text": "The wolf hangs back. Neri, it's your move.",
                        "expect_request": {"contains": [LEFT_TURN, "Wolf takes no new action"],
                                           "decision_owner": "player"}});
    let result = stuck_wolf_turn(
        "left-wolf-turn",
        30.0,
        vec![],
        json!({"kind": "gm_turn", "message": "I keep my guard up.", "redirect": true, "discard": true,
               "replies": [answer],
               "expect": [{"subject": "control", "path": ["actor_id"], "equals": "neri"},
                          {"subject": "control", "path": ["owner"], "equals": "player"}]}),
        2,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The wolf moved away from the bard, who could make an Opportunity Attack, so its movement is
/// saved until that Reaction is settled, and SRD Lite refuses to end its turn first. When the
/// player stops there, the turn stays as it was: the GM is asked to play the wolf's turn again, as
/// before, and isn't told it ended.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_wolf_turn_the_rules_cannot_end_yet_stays_with_the_gm() {
    let mut again = three_mistakes("The wolf");
    // The turn end is offered, so Sylvia asked for it and SRD Lite refused it.
    again[0]["expect_request"] =
        json!({"omits": [LEFT_TURN], "decision_owner": "gm", "available_tools": ["end_combat_turn"]});
    let result = stuck_wolf_turn(
        "left-wolf-turn-refused",
        5.0,
        vec![hostile("neri", "wolf-1"), wolf_moves_to(40.0)],
        json!({"kind": "gm_turn", "message": "I keep my guard up.", "redirect": true, "discard": true,
               "replies": again, "fails": true,
               "expect": [{"subject": "control", "path": ["actor_id"], "equals": "wolf-1"}]}),
        1,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A GM-controlled companion's turn ends the same way: Bram fights the wolf, the model can't
/// finish his turn, and the player stops there. The wolf's turn follows.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_companion_turn_the_player_stops_ends_when_they_send() {
    let (participants, entities) = bard_and_fighter();
    let mut replies = vec![
        wolf(),
        tool(
            "start_combat_encounter_entities",
            json!({
            "first_actor": "bram", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("bram", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [30.0, 0.0, 0.0], "beast")])]}),
        ),
    ];
    replies.extend(three_mistakes("Bram"));
    let mut fight_ends = ends_the_fight();
    fight_ends["expect_request"] =
        json!({"contains": [LEFT_TURN, "takes no new action"], "decision_owner": "gm"});
    let result = play_then(
        json!({
            "id": "left-companion-turn", "description": "The GM can't finish Bram's turn.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": entities}],
            "participants": participants,
            "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
            "steps": [
                {"kind": "gm_turn", "message": "Bram, hold the line!", "replies": replies, "fails": true,
                 "expect": [{"subject": "control", "path": ["actor_id"], "equals": "bram"},
                            {"subject": "control", "path": ["owner"], "equals": "gm"}]},
                {"kind": "gm_turn", "message": "We let it go.", "redirect": true, "discard": true,
                 "replies": [fight_ends, {"kind": "narration", "text": "The wolf slinks off."}],
                 "expect": [{"subject": "control", "path": [], "equals": null}]}
            ]
        }),
        |directory| {
            passes_startup_check(directory);
            let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
            let ended: Vec<String> = connection
                .prepare("SELECT status FROM actions WHERE tool_name = 'end_combat_turn'")
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            assert_eq!(ended, ["committed"], "Sylvia ended Bram's turn once");
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// On the player's own turn in a fight, leaving a failed response ends nobody's turn: it is still
/// the bard's turn, and the GM isn't told a turn ended.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn leaving_a_failed_response_on_the_players_turn_ends_no_turn() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let replies = vec![
        wolf(),
        tool(
            "start_combat_encounter_entities",
            json!({
            "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [30.0, 0.0, 0.0], "beast")])]}),
        ),
        json!({"kind": "fail"}),
    ];
    let answer = json!({"kind": "narration", "text": "The wolf eyes you from across the clearing.",
                        "expect_request": {"omits": [LEFT_TURN]}});
    let result = play(json!({
        "id": "left-player-turn", "description": "The response fails on the bard's own turn.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}],
        "steps": [
            {"kind": "gm_turn", "message": "A wolf! I get ready.", "replies": replies, "fails": true,
             "expect": [{"subject": "control", "path": ["actor_id"], "equals": "neri"}]},
            {"kind": "gm_turn", "message": "I size it up.", "redirect": true, "discard": true,
             "replies": [answer],
             "expect": [{"subject": "control", "path": ["actor_id"], "equals": "neri"},
                        {"subject": "control", "path": ["owner"], "equals": "player"}]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Outside a fight, leaving a failed response ends no turn, and the GM isn't told one ended.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn leaving_a_failed_response_outside_a_fight_ends_no_turn() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let answer = json!({"kind": "narration", "text": "The road runs on toward the city.",
                        "expect_request": {"omits": [LEFT_TURN]}});
    let result = play_then(
        json!({
            "id": "left-outside-fight", "description": "A response fails outside a fight.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
            "participants": [bard],
            "rolls": [],
            "steps": [
                {"kind": "gm_turn", "message": "We set out.", "replies": [{"kind": "fail"}], "fails": true,
                 "expect": []},
                {"kind": "gm_turn", "message": "We keep going.", "redirect": true, "discard": true,
                 "replies": [answer], "expect": [{"subject": "control", "path": [], "equals": null}]}
            ]
        }),
        |directory| {
            passes_startup_check(directory);
            let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
            let actions: i64 =
                connection.query_row("SELECT count(*) FROM actions", [], |row| row.get(0)).unwrap();
            assert_eq!(actions, 0, "nothing ran");
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Neri keeps Fly up by concentration, and has kept it through the blow, when Iri's Stunning Strike
/// stuns her. The spell ends there and then.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_caster_stunned_by_a_monk_loses_the_spell_at_once() {
    let (mut monk, mut monk_state) = starter("monk", "iri");
    monk["data"]["level"] = json!(5);
    monk["data"]["classes"] = json!([{"id": "monk", "level": 5}]);
    monk_state["resources"]["focus_point"] = json!(5);
    monk_state["resource_maxima"]["focus_point"] = json!(5);
    let (neri, neri_state) =
        NeriCast::new("fly", "cast-group", "spell_slot_3", json!({})).caster(Some("companion"));
    let flies = tool(
        "cast_spell_outside_combat",
        json!({"spell": "fly", "caster": "neri", "caster_state": "neri", "targets": ["neri"],
               "slot_resource": "spell_slot_3", "verbal_component_available": true,
               "somatic_component_available": true, "material_component_available": true,
               "material_item_ids": ["component_pouch"], "all_targets_willing": true,
               "targets_max_distance": 0, "caster_can_touch_all_targets": true, "caster_can_see_all_targets": true,
               "all_targets_have_clear_path": true}),
    );
    let meets = tool(
        "start_combat_encounter_entities",
        json!({
        "first_actor": "iri", "second_actor": "neri", "first_surprised": false,
        "second_surprised": false, "tie_winner": "first",
        "combat_scenes": [field(vec![body("iri", [0.0, 0.0, 0.0], "humanoid"),
                                     body("neri", [5.0, 0.0, 0.0], "humanoid")])]}),
    );
    let strikes = tool(
        "resolve_unarmed_strike",
        json!({"actor": "iri", "target_state": "neri", "effect": "damage", "distance": 5,
               "attack_ability": "dexterity", "use_martial_arts_die": true, "use_stunning_strike": true,
               "actor_can_see_target": true, "target_can_see_actor": true, "target_is_charmer": false,
               "fear_source_in_sight": false}),
    );
    // Fly is cast at a touch, which needs a map to measure on: an earlier bout gives them one.
    // Initiative, twice; the hit and its damage; Neri's concentration holds; her save against the stun fails.
    let rolls = [rolled(20, &[15, 5, 15, 5, 18]), rolled(8, &[1]), rolled(20, &[19, 2])].concat();
    let result = play(json!({
        "id": "stunned-caster", "description": "A monk stuns a caster who is concentrating.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"iri": monk_state, "neri": neri_state}}],
        "participants": [monk, neri], "rolls": rolls,
        "steps": [
            step("Neri lifts off to spar with me.", vec![meets.clone(), ends_the_fight(), flies, meets], json!([
                committed(0), committed(1), committed(2), committed(3), holds("neri", "concentration_spell_id", json!("fly"))])),
            step("I strike to stun her.", vec![strikes], json!([
                committed(0),
                holds("neri", "conditions", json!(["stunned"])),
                holds("neri", "concentration_spell_id", J::Null)]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Whether `actor`'s field holds `equals`.
fn holds(actor: &str, field: &str, equals: J) -> J {
    json!({"subject": "state", "path": [ENTITIES, actor, field], "equals": equals})
}

/// The call at `index` was refused with `reason`.
fn refused(index: usize, reason: &str) -> J {
    json!({"subject": "tool_results", "path": [index, "result", "reason"], "equals": reason})
}

/// The starter Fighter as Bram, at `level`.
fn fighter_of_level(level: i64) -> (J, J) {
    let (mut fighter, state) = starter("fighter", "bram");
    fighter["data"]["level"] = json!(level);
    fighter["data"]["classes"] = json!([{"id": "fighter", "level": level}]);
    (fighter, state)
}

/// Bram, his turn first, 5 ft from the sturdy wolf.
fn bram_meets_the_wolf() -> Vec<J> {
    vec![
        sturdy_wolf(),
        tool(
            "start_combat_encounter_entities",
            json!({
            "first_actor": "bram", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("bram", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [5.0, 0.0, 0.0], "beast")])]}),
        ),
    ]
}

/// The bundled rules update, taken through the owner's preview and adoption.
fn takes_the_update() -> [J; 2] {
    [
        json!({"kind": "rules_update", "expect": [
            {"subject": "receipt", "path": ["preview", "conflicts"], "equals": []},
            {"subject": "receipt", "path": ["preview", "compatible"], "equals": true},
            {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"}]}),
        json!({"kind": "resume", "expect": []}),
    ]
}

/// A fighter saved before the update fights a wolf after it: his Attack action gives the attacks
/// his level has, and once they are gone the next one is refused.
fn a_saved_fighter_attacks(level: i64, attacks: i64) {
    let (fighter, state) = fighter_of_level(level);
    let first = usize::try_from(attacks).unwrap() + 2;
    let mut replies = bram_meets_the_wolf();
    replies.extend((0..=attacks).map(|_| bram_swings_at_wolf()));
    let mut expect: Vec<J> = (2..first).map(committed).collect();
    expect.push(refused(first, "No Attack left"));
    expect.extend([
        holds("bram", "attacks_per_action", json!(attacks)),
        holds("bram", "attack", json!(0)),
        holds("bram", "action", json!(0)),
    ]);
    // Each attack roll misses.
    let mut rolls = vec![d20(15), d20(5)];
    rolls.extend((0..attacks).map(|_| d20(2)));
    let [update, resume] = takes_the_update();
    let result = play_from_041(json!({
        "id": format!("attacks-041-level-{level}"), "description": "A saved fighter attacks after the update.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}},
                          {"key": "state", "value": rift_041_state()}],
        "participants": [fighter], "rolls": rolls,
        "steps": [update, resume, step("I go for the wolf.", replies, J::Array(expect))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The starter fighter as a member of `species`, as their sheet records it.
fn of_species(species: &str) -> (J, J) {
    let (mut character, state) = starter("fighter", "bram");
    character["data"]["species"] = json!(species);
    (character, state)
}

/// `who`'s `ability` save against DC 15, made to avoid `condition`.
fn saves(who: &str, ability: &str, condition: &str) -> J {
    tool(
        "resolve_srd_condition_saving_throw",
        json!({"target": who, "ability": ability, "condition": condition, "source_save_dc": 15}),
    )
}

/// One call by a fighter of `species`, whose d20s show `faces`; `results` are the ones it rolled.
fn species_rolls(species: &str, call: J, faces: &[i64], results: J) {
    let (character, state) = of_species(species);
    let result = play(json!({
        "id": "species-roll", "description": format!("One roll by a member of the species {species:?}."),
        "covers": [], "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [character], "rolls": rolled(20, faces),
        "steps": [step("Bram steadies himself.", vec![call], json!([
            committed(0),
            {"subject": "tool_results", "path": [0, "result", "result", "result_card", "details", 0],
             "equals": {"label": "D20 results", "value": results, "emphasis": false}}
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Fey Ancestry: an elf has Advantage on a save against being charmed.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_elf_has_advantage_against_being_charmed() {
    species_rolls("Elf", saves("bram", "wisdom", "charmed"), &[3, 17], json!([17, 3]));
}

/// Dwarven Resilience: a dwarf has Advantage on a save against being poisoned.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_dwarf_has_advantage_against_being_poisoned() {
    species_rolls("Dwarf", saves("bram", "constitution", "poisoned"), &[3, 17], json!([17, 3]));
}

/// Brave: a halfling has Advantage on a save against being frightened.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_halfling_has_advantage_against_being_frightened() {
    species_rolls("Halfling", saves("bram", "wisdom", "frightened"), &[3, 17], json!([17, 3]));
}

/// Gnomish Cunning: a gnome has Advantage on every Intelligence, Wisdom and Charisma save.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_gnome_has_advantage_on_mental_saves() {
    for ability in ["intelligence", "wisdom", "charisma"] {
        species_rolls("Gnome", saves("bram", ability, "stunned"), &[3, 17], json!([17, 3]));
    }
}

/// Luck: a halfling who rolls a 1 rolls that d20 again and uses the new roll.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_halfling_rolls_a_1_again() {
    species_rolls("Halfling", skill_check("bram", "strength", "athletics"), &[1, 15], json!([15]));
}

/// Resourceful: a human has Heroic Inspiration after a Long Rest.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_human_has_heroic_inspiration_after_a_long_rest() {
    let (character, state) = of_species("Human");
    let result = play(json!({
        "id": "human-resourceful", "description": "A human takes a Long Rest.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [character], "rolls": [],
        "steps": [step("I sleep until morning.", rest("bram", "long"), json!([
            committed(2),
            {"subject": "state", "path": [ENTITIES, "bram", "heroic_inspiration"], "equals": true}
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Trance: an elf finishes a Long Rest in four hours of meditation.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_elf_finishes_a_long_rest_in_four_hours_of_trance() {
    let (character, mut state) = of_species("Elf");
    state["hp"] = json!(1);
    let full = state["max_hp"].clone();
    let result = play(json!({
        "id": "elf-trance", "description": "An elf meditates for four hours.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [character], "rolls": [],
        "steps": [step("I meditate through the night.", vec![
            tool("begin_srd_rest", json!({"target_state": "bram", "kind": "long", "activity": "trance"})),
            tool("advance_srd_lasting_time", json!({"elapsed_rounds": 2400})),
            tool("complete_srd_rest", json!({"target_state": "bram", "target_character": "bram"})),
        ], json!([
            committed(0),
            committed(2),
            {"subject": "state", "path": [ENTITIES, "bram", "hp"], "equals": full}
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Neri casts Thunderwave east at the wolf ten feet away, whose save shows `save`, with `walls` on
/// the map. The wolf ends at `x`, and the card's push row says `push`; without one, its save succeeded.
fn thunderwave_against_the_wolf(id: &str, walls: Vec<J>, save: i64, x: f64, push: Option<&str>) {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut scene =
        field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"), body("wolf-1", [10.0, 0.0, 0.0], "beast")]);
    scene["geometry"] = json!(walls);
    let mut rolls = rolled(20, &[15, 5]);
    rolls.extend(rolled(8, &[1, 2]));
    rolls.extend(rolled(20, &[save]));
    let mut expect = vec![
        json!({"subject": "receipt", "path": ["status"], "equals": "committed"}),
        json!({"subject": "state", "path": [LASTING, "spatial_scene", "entities", 1, "position", 0], "equals": x}),
        json!({"subject": "state", "path": [LASTING, "thunderwave_current_cast", "origin"], "equals": [0.0, 0.0, 0.0]}),
    ];
    expect.push(match push {
        Some(push) => json!({"subject": "receipt", "path": ["result", "context", "_spell_detail_rows", 2],
                             "equals": {"label": "Wolf", "value": push}}),
        None => card_row(6, "Wolf", json!("Save success; damage 1")),
    });
    let result = play(json!({
        "id": id, "description": "A bard's Thunderwave rolls over a wolf.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": rolls,
        "steps": [
            {"kind": "gm_turn", "message": "I face the wolf.", "replies": [
                wolf(),
                tool("start_combat_encounter_entities", json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene]})),
                {"kind": "narration", "text": "The wolf snarls."}
            ], "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}]},
            {"kind": "player_action", "confirm": true,
             "source": {"kind": "panel", "surface_id": "srd-coordinate-map", "action_id": "cast-direction"},
             "selection": {"map_revision": 1, "actor": "neri", "spell": "thunderwave", "slot": "spell_slot_1",
                           "orientation": [1, 0]},
             "expect": expect},
            step("Did the wolf's pack hear that?", vec![
                tool("query_srd_thunderwave_sound", json!({"listener_state": "wolf-1"})),
                ends_the_fight(),
            ], json!([{"subject": "tool_results", "path": [0, "result", "result", "result_card", "summary"],
                       "equals": [{"label": "Audible", "value": true, "emphasis": false},
                                  {"label": "Distance", "value": x, "emphasis": false}]}]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Thunderwave pushes a creature that fails its save ten feet away from the caster.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn thunderwave_pushes_who_fails_the_save() {
    thunderwave_against_the_wolf("thunderwave-push", vec![], 2, 20.0, Some("Pushed 10 feet away"));
}

/// Two creatures between the map's squares both fail the save: each goes ten feet from where it
/// stood, and the card has a row for each.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn thunderwave_pushes_two_creatures_between_the_squares() {
    // The push sorts the map's bodies by name: Bram, Neri, the wolf.
    let stands = |entity: usize, at: [f64; 3]| json!({"subject": "state", "path": [LASTING, "spatial_scene", "entities", entity, "position"], "equals": at});
    NeriCast::new("thunderwave", "cast-direction", "spell_slot_1", json!({"orientation": [1, 0]}))
        .stage(|scene| scene["entities"][1]["position"] = json!([5.5, 1, 0]))
        .with_bram([7.0, -2.0, 0.0])
        .dice([rolled(8, &[1, 2]), rolled(20, &[2, 2])].concat())
        .passes(
            "thunderwave-two-between-squares",
            json!([
                stands(2, [15.5, 1.0, 0.0]),
                stands(0, [17.0, -7.0, 0.0]),
                card_detail(2, json!("Pushed 10 feet away")),
                card_detail(5, json!("Pushed 10 feet away"))
            ]),
        );
}

/// A creature that makes the save stays where it is, and the card says that it made it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn thunderwave_leaves_who_makes_the_save_in_place() {
    thunderwave_against_the_wolf("thunderwave-save", vec![], 19, 10.0, None);
}

/// A wall behind the wolf stops the push short.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn thunderwave_stops_at_a_wall() {
    let wall = yard_wall("east", [18.0, -20.0, 0.0], [19.0, 20.0, 10.0]);
    thunderwave_against_the_wolf("thunderwave-wall", vec![wall], 2, 15.0, Some("Pushed 5 feet away"));
}

/// A sheet may write the species by its id; the traits are the same.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_species_written_as_its_id_has_its_traits() {
    species_rolls("elf", saves("bram", "wisdom", "charmed"), &[3, 17], json!([17, 3]));
}

/// A species the rules have no traits for gives none, and nothing fails.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_species_the_rules_do_not_know_gives_no_traits() {
    species_rolls("Clockwork Heron", saves("bram", "wisdom", "charmed"), &[3], json!([3]));
    species_rolls("Clockwork Heron", skill_check("bram", "strength", "athletics"), &[1], json!([1]));
}

/// A creature with no species gets no trait, and nothing fails.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_without_a_species_has_no_traits() {
    let save = saves("wolf-1", "wisdom", "charmed");
    let (character, state) = starter("fighter", "bram");
    let result = play(json!({
        "id": "no-species", "description": "A wolf saves against being charmed.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [character], "rolls": rolled(20, &[3]),
        "steps": [step("I hum at the wolf.", vec![wolf(), save], json!([
            committed(1),
            {"subject": "tool_results", "path": [1, "result", "result", "result_card", "details", 0],
             "equals": {"label": "D20 results", "value": [3], "emphasis": false}}
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The traits belong to whoever has the species: an elf the GM plays has them too.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_elf_the_gm_plays_has_the_traits() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let (mut fighter, fighter_state) = rift_member(1, "bram", Some("companion"));
    fighter["data"]["species"] = json!("Elf");
    let result = play(json!({
        "id": "gm-elf", "description": "An elf the GM plays saves against being charmed.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state}}],
        "participants": [bard, fighter], "rolls": rolled(20, &[3, 17]),
        "steps": [step("Bram, don't look at the singer!", vec![saves("bram", "wisdom", "charmed")], json!([
            committed(0),
            {"subject": "tool_results", "path": [0, "result", "result", "result_card", "details", 0],
             "equals": {"label": "D20 results", "value": [17, 3], "emphasis": false}}
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Luck on an attack roll: the halfling's 1 is rolled again, and the 15 hits.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_halfling_rolls_an_attacks_1_again() {
    let (mut bard, bard_state) = rift_member(0, "neri", None);
    bard["data"]["species"] = json!("Halfling");
    let mut rolls = rolled(20, &[15, 5, 1, 15]);
    rolls.extend(rolled(4, &[3]));
    let result = play(json!({
        "id": "halfling-attack", "description": "A halfling's attack roll shows a 1.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": rolls,
        "steps": [step("I go for the wolf with my dagger.", vec![
            wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
            tool("resolve_combat_attack", json!({
                "actor": "neri", "target": "wolf-1", "attack_sequence": "primary", "use_graze_on_miss": false,
                "attack_mode": "melee", "attack_ability": "dexterity", "mounted": false,
                "circumstantial_modifier": 0, "advantage": false, "disadvantage": false,
                "target_is_charmer": false, "fear_source_in_sight": false})),
            ends_the_fight(),
        ], json!([{"subject": "tool_results", "path": [2, "result", "result", "result_card", "summary", 0],
                   "equals": {"label": "Outcome", "value": "Hit", "emphasis": true}},
                  {"subject": "tool_results", "path": [2, "result", "result", "result_card", "details", 1],
                   "equals": {"label": "Luck", "value": "A 1, rolled again", "emphasis": false}}]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A halfling's save rolls its 1 again, and the save's card says so.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_halfling_saves_card_shows_luck() {
    let (character, state) = of_species("Halfling");
    let result = play(json!({
        "id": "halfling-save", "description": "A halfling's save shows a 1.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [character], "rolls": rolled(20, &[1, 15]),
        "steps": [step("Bram steadies himself.", vec![saves("bram", "wisdom", "charmed")], json!([
            {"subject": "tool_results", "path": [0, "result", "result", "result_card", "details", 0],
             "equals": {"label": "D20 results", "value": [15], "emphasis": false}},
            {"subject": "tool_results", "path": [0, "result", "result", "result_card", "details", 1],
             "equals": {"label": "Luck", "value": "A 1, rolled again", "emphasis": false}}
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A character holding Heroic Inspiration is asked after a failed roll; `option` is the answer, and
/// `faces` are the d20s rolled. The answered action runs again from its start, so the script holds
/// its first roll twice. The holder still has Heroic Inspiration afterwards when `kept`.
fn heroic_inspiration_answered(option: &str, faces: &[i64], kept: bool) {
    let (character, mut state) = starter("fighter", "bram");
    state["heroic_inspiration"] = json!(true);
    let result = play(json!({
        "id": format!("heroic-inspiration-{option}"), "description": "A failed check with Heroic Inspiration.",
        "covers": [], "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [character], "rolls": rolled(20, &[&faces[..1], faces].concat()),
        "steps": [
            {"kind": "gm_turn", "message": "I force the gate.",
             "replies": [skill_check("bram", "strength", "athletics")],
             "expect": [{"subject": "receipt", "path": ["choice", "choice_id"],
                         "equals": "srd-heroic-inspiration"}]},
            {"kind": "resolve_choice", "option": option, "expect": [
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "receipt", "path": ["result", "result_card", "details", 0],
                 "equals": {"label": "D20 results", "value": [faces[faces.len() - 1]], "emphasis": false}},
                {"subject": "state", "path": [ENTITIES, "bram", "heroic_inspiration"], "equals": kept}
            ]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Heroic Inspiration rolls the d20 again and is spent.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn heroic_inspiration_rolls_a_failed_d20_again() {
    heroic_inspiration_answered("use", &[2, 17], false);
}

/// A character may keep the failed roll, and keeps Heroic Inspiration too.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn heroic_inspiration_can_be_kept() {
    heroic_inspiration_answered("keep", &[2], true);
}

/// The bard asks `listener` to go home with Suggestion, which only works on someone who understands
/// her. Its save, when it makes one, shows a 3; `conditions` are the ones it ends with.
fn suggests_to(id: &str, listener: Option<J>, rolls: &[i64], conditions: J) {
    let (mut bard, mut bard_state) = rift_member(0, "neri", None);
    bard["data"]["level"] = json!(3);
    bard["data"]["classes"][0]["level"] = json!(3);
    for spells in [&mut bard["data"]["spellcasting_grants"][0]["spells"], &mut bard_state["prepared_spells"]]
    {
        spells.as_array_mut().unwrap().push(json!("suggestion"));
    }
    bard_state["resources"]["spell_slot_2"] = json!(2);
    bard_state["resource_maxima"]["spell_slot_2"] = json!(2);
    let (fighter, fighter_state) = rift_member(1, "bram", Some("companion"));
    let target = if listener.is_some() { "guard-1" } else { "bram" };
    let mut replies = Vec::new();
    if let Some(languages) = listener {
        let mut guard = wolf();
        for (field, value) in
            [("creature_id", json!(target)), ("name", json!("Guard")), ("creature_type", json!("humanoid"))]
        {
            guard["arguments"][field] = value;
        }
        if !languages.is_null() {
            guard["arguments"]["languages"] = languages;
        }
        replies.push(guard);
    }
    let cast = replies.len();
    replies.push(tool(
        "cast_spell_outside_combat",
        json!({"spell": "suggestion", "caster": "neri", "caster_state": "neri", "target": target,
               "targets": [target], "slot_resource": "spell_slot_2", "verbal_component_available": true,
               "material_component_available": true, "material_item_ids": ["lute"],
               "targets_max_distance": 10, "caster_can_see_all_targets": true,
               "all_targets_have_clear_path": true, "activity_words": ["go", "home", "and", "rest"],
               "activity_achievable": true, "activity_harmful": false}),
    ));
    let result = play(json!({
        "id": id, "description": "The bard's Suggestion.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state}}],
        "participants": [bard, fighter], "rolls": rolled(20, rolls),
        "steps": [step("\"Go home and rest.\"", replies, json!([
            committed(cast),
            {"subject": "state", "path": [ENTITIES, target, "conditions"], "equals": conditions}
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Humanoid whose languages the GM left out knows Common, so a Suggestion reaches it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_suggestion_reaches_a_humanoid() {
    suggests_to("suggestion-humanoid", Some(J::Null), &[3], json!(["charmed"]));
}

/// Characters know Common too.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_suggestion_reaches_a_character() {
    suggests_to("suggestion-character", None, &[3], json!(["charmed"]));
}

/// A creature that shares no language with the caster doesn't understand her, and isn't affected.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_suggestion_needs_a_shared_language() {
    suggests_to("suggestion-goblin", Some(json!(["goblin"])), &[], json!([]));
}

/// The Rift Awakening bard with enough levels and one 5th- or 7th-level `slot` for `spell`, from
/// `class` (its id, levels and spellcasting ability).
fn high_level_bard(spell: &str, class: (&str, i64, &str), slot: &str) -> (J, J) {
    let (mut bard, mut state) = rift_member(0, "neri", None);
    let (id, levels, ability) = class;
    bard["data"]["classes"].as_array_mut().unwrap().push(json!({"id": id, "level": levels}));
    bard["data"]["level"] = json!(1 + levels);
    bard["data"]["spellcasting_grants"]
        .as_array_mut()
        .unwrap()
        .push(json!({"ability": ability, "source": id, "spells": [spell]}));
    state["prepared_spells"].as_array_mut().unwrap().push(json!(spell));
    state["resources"][slot] = json!(1);
    state["resource_maxima"][slot] = json!(1);
    (bard, state)
}

/// A Humanoid guard with `hp` Hit Points.
fn guard(hp: i64) -> J {
    let mut guard = wolf();
    for (field, value) in [
        ("creature_id", json!("guard-1")),
        ("name", json!("Guard")),
        ("creature_type", json!("humanoid")),
        ("hit_points", json!(hp)),
    ] {
        guard["arguments"][field] = value;
    }
    guard
}

/// Geas takes a minute to cast and charms who fails the save. Acting against its command deals 5d10 Psychic damage, and only
/// once a day.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn geas_charms_and_punishes_once_a_day() {
    let (cleric, cleric_state) = high_level_bard("geas", ("cleric", 9, "wisdom"), "spell_slot_5");
    let breaks = || {
        tool(
            "violate_srd_geas",
            json!({"target_state": "guard-1", "source_id": "tc01",
                   "directly_counter": true, "action_evidence": "The guard opens the gate."}),
        )
    };
    let mut rolls = rolled(20, &[3]);
    rolls.extend(rolled(10, &[5, 5, 5, 5, 5]));
    let result = play(json!({
        "id": "geas", "description": "A guard under a Geas breaks its command twice in a day.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": cleric_state}}],
        "participants": [cleric], "rolls": rolls,
        "steps": [step("\"Keep this gate shut.\"", vec![
            guard(60),
            tool("begin_srd_spell_cast",
                 json!({"spell": "geas", "caster": "neri", "caster_state": "neri", "slot_resource": "spell_slot_5",
                        "verbal_component_available": true})),
            tool("continue_srd_spell_cast",
                 json!({"caster_state": "neri", "elapsed_rounds": 10, "uninterrupted": true,
                        "verbal_component_available": true})),
            tool("cast_spell_outside_combat",
                 json!({"spell": "geas", "caster": "neri", "caster_state": "neri", "target": "guard-1",
                        "targets": ["guard-1"], "slot_resource": "spell_slot_5",
                        "verbal_component_available": true, "targets_max_distance": 10,
                        "caster_can_see_all_targets": true, "all_targets_have_clear_path": true,
                        "geas_command": "Keep this gate shut."})),
            breaks(),
            breaks(),
        ], json!([
            committed(1), committed(2), committed(3), committed(4), committed(5),
            {"subject": "state", "path": [ENTITIES, "guard-1", "conditions"], "equals": ["charmed"]},
            {"subject": "state", "path": [ENTITIES, "guard-1", "hp"], "equals": 35}
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Finger of Death's caster, who fights with it.
fn finger_of_death_caster() -> (J, J) {
    high_level_bard("finger_of_death", ("sorcerer", 13, "charisma"), "spell_slot_7")
}

/// The guard's failed save and the spell's 7d8 + 30, more than enough.
fn a_killing_finger() -> Vec<J> {
    let mut rolls = rolled(20, &[2]);
    rolls.extend(rolled(8, &[4, 4, 4, 4, 4, 4, 4]));
    rolls
}

fn finger_of_death(tool_name: &str, extra: J) -> J {
    let mut arguments = json!({
        "spell": "finger_of_death", "caster": "neri", "caster_state": "neri", "target": "guard-1",
        "slot_resource": "spell_slot_7", "verbal_component_available": true,
        "somatic_component_available": true});
    arguments.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    tool(tool_name, arguments)
}

/// The zombie `finger_zombie_1` is up, and the guard's body is used.
fn the_guard_rose() -> Vec<J> {
    vec![
        json!({"subject": "state", "path": [ENTITIES, "finger_zombie_1", "is_alive"], "equals": true}),
        json!({"subject": "state", "path": [ENTITIES, "guard-1", "body_animated_actor_id"],
               "equals": "finger_zombie_1"}),
    ]
}

/// A Humanoid killed by Finger of Death rises at the start of the caster's next turn, takes the
/// turn after hers, and can attack. Bram stands in its way, so it rises beside him. The wolf dodges,
/// so the attack rolls twice and keeps the lower.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn finger_of_deaths_victim_rises_and_attacks() {
    let (caster, caster_state) = finger_of_death_caster();
    let (fighter, fighter_state) = rift_member(1, "bram", Some("companion"));
    let mut rolls = rolled(20, &[18, 10, 2]);
    rolls.extend(a_killing_finger());
    rolls.extend(rolled(20, &[12, 14]));
    rolls.extend(rolled(8, &[5]));
    let slam = json!({"target": "wolf-1", "attack_name": "Slam", "attack_modifier": 3,
                      "damage_expression": "d8", "damage_modifier": 1, "damage_type": "bludgeoning"});
    let mut risen = vec![committed(2), committed(5)];
    risen.extend(the_guard_rose());
    let result = play(json!({
        "id": "finger-of-death-zombie", "description": "A guard killed by Finger of Death fights on.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": caster_state, "bram": fighter_state}}],
        "participants": [caster, fighter], "rolls": rolls,
        "steps": [
            step("I point at the guard.", vec![
                guard(11), wolf(),
                tool("start_group_combat_encounter", json!({
                    "combatants": ["neri", "guard-1", "wolf-1"],
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("bram", [25.0, 1.0, 0.0], "humanoid"),
                                                 body("guard-1", [25.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
                finger_of_death("cast_spell", json!({})),
                tool("end_combat_turn", json!({})),
                tool("take_dodge_action", json!({"actor": "wolf-1"})),
                tool("end_combat_turn", json!({})),
            ], J::Array(risen)),
            step("\"Get the wolf!\"", vec![
                tool("take_dodge_action", json!({"actor": "neri"})),
                tool("end_combat_turn", json!({})),
                wolf_attacks(slam),
                ends_the_fight(),
            ], json!([committed(2), wolf_hp(5)]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_saved_level_five_fighter_has_two_attacks_after_the_update() {
    a_saved_fighter_attacks(5, 2);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_saved_level_twenty_fighter_has_four_attacks_after_the_update() {
    a_saved_fighter_attacks(20, 4);
}

/// A character entering play at level 5 has two attacks. A creature with no record of its attacks
/// has one: the wolf bites once, and its second bite is refused.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_new_level_five_fighter_has_two_attacks_and_a_wolf_has_one() {
    let (fighter, state) = fighter_of_level(5);
    let mut replies = bram_meets_the_wolf();
    replies.extend([
        bram_swings_at_wolf(),
        bram_swings_at_wolf(),
        ends_the_turn(),
        wolf_attacks(json!({"target": "bram"})),
        wolf_attacks(json!({"target": "bram"})),
        ends_the_turn(),
    ]);
    let result = play(json!({
        "id": "attacks-level-5", "description": "A level 5 fighter and a wolf attack.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [fighter],
        "rolls": [d20(15), d20(5), d20(2), d20(2), d20(2)],
        "steps": [step("I go for the wolf.", replies, json!([
            committed(2), committed(3), committed(4), committed(5), refused(6, "No Action left"), committed(7),
            holds("bram", "attacks_per_action", json!(2))
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A 0.4.1 campaign takes the update with Bram's turn open and his action already spent. What is
/// left of that turn is refused for no cost, and he can still move in it; his next turn starts with
/// everything back and limits him again.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_turn_open_at_the_update_is_free_and_the_next_one_counts() {
    let (fighter, state) = fighter_of_level(5);
    let mut before = bram_meets_the_wolf();
    before.push(tool("take_dodge_action", json!({"actor": "bram"})));
    let mut stopped = step("I raise my guard.", before, json!([committed(2)]));
    stopped["replies"].as_array_mut().unwrap().pop();
    stopped["stopped"] = json!(true);
    let [update, resume] = takes_the_update();
    let result = play_from_041(json!({
        "id": "update-open-turn-041", "description": "The update lands in the middle of a turn.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}},
                          {"key": "state", "value": rift_041_state()}],
        "participants": [fighter],
        "rolls": [d20(15), d20(5), d20(2), d20(2), d20(2), d20(2)],
        "steps": [
            stopped, update, resume,
            step("I swing anyway.", vec![bram_swings_at_wolf(), bram_swings_at_wolf()],
                 json!([committed(0), committed(1)])),
            step("I slip its reach, break into a run and come back.", vec![
                tool("take_disengage_action", json!({"actor": "bram"})),
                tool("dash_combat_action", json!({"actor": "bram"})),
                tool("move_srd_scene_creature", json!({"actor_state": "bram", "destination": [0, 5, 0]})),
                tool("move_srd_scene_creature", json!({"actor_state": "bram", "destination": [0, 0, 0]})),
            ], json!([
                committed(0), committed(1), committed(2), committed(3),
                holds("bram", "movement_spent", json!(10.0)), holds("bram", "movement_remaining", json!(50.0))
            ])),
            step("I hold there.", vec![ends_the_turn(), ends_the_turn()], json!([
                committed(0), committed(1),
                holds("bram", "attacks_per_action", json!(2))
            ])),
            step("Again!", vec![bram_swings_at_wolf(), bram_swings_at_wolf(), bram_swings_at_wolf()], json!([
                committed(0), committed(1), refused(2, "No Attack left"), holds("bram", "action", json!(0))
            ]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A 0.4.1 campaign takes the update while the wolf's turn is open. The wolf plays that turn out,
/// but what it spends isn't counted, so its turn doesn't end by itself. A story told while it is
/// open is set aside unseen, the GM is asked once for the rules step, and ends the turn. Bram's
/// begins with everything back and limits him.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_monsters_turn_open_at_the_update_is_ended_by_the_gm() {
    let (fighter, state) = fighter_of_level(5);
    let mut before = bram_meets_the_wolf();
    before[1]["arguments"]["combat_scenes"] = json!([field(vec![
        body("bram", [0.0, 0.0, 0.0], "humanoid"),
        body("wolf-1", [45.0, 0.0, 0.0], "beast")
    ])]);
    before.extend([tool("take_dodge_action", json!({"actor": "bram"})), ends_the_turn()]);
    let mut stopped = step("I wait for it.", before, json!([committed(2), committed(3)]));
    stopped["replies"].as_array_mut().unwrap().pop();
    stopped["stopped"] = json!(true);
    let [update, resume] = takes_the_update();
    let turn_of = |who: &str| json!({"subject": "state", "path": [COMBAT, "active_actor"], "equals": who});
    let result = play_from_041(json!({
        "id": "update-open-monster-turn-041", "description": "The update lands in a monster's turn.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}},
                          {"key": "state", "value": rift_041_state()}],
        "participants": [fighter],
        "rolls": [d20(15), d20(5), d20(2), d20(2), d20(2), d20(2)],
        "steps": [
            stopped, update, resume,
            step("I stand my ground.", vec![
                wolf_moves_to(5.0),
                wolf_attacks(json!({"target": "bram"})),
                json!({"kind": "narration", "text": "The wolf's jaws close on air."}),
                when_shown(ends_the_turn(), json!([
                    "card: prepare_srd_creature", "card: start_combat_encounter_entities", "card: begin_combat_turn",
                    "card: take_dodge_action", "card: end_combat_turn", "card: advance_combat_encounter_turn",
                    "card: begin_combat_turn", "card: move_srd_scene_creature", "card: resolve_adjudicated_creature_attack"
                ])),
            ], json!([committed(0), committed(1), committed(2), turn_of("bram")])),
            step("My turn.", vec![bram_swings_at_wolf(), bram_swings_at_wolf(), bram_swings_at_wolf()], json!([
                committed(0), committed(1), refused(2, "No Attack left"), holds("bram", "action", json!(0))
            ]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The Haste action pays for the attack that says it uses it, once, and leaves the action.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_hasted_fighter_attacks_with_the_haste_action_and_keeps_the_action() {
    let (fighter, mut state) = fighter_of_level(5);
    state["spell_haste"] = json!(true);
    let mut hasted = bram_swings_at_wolf();
    hasted["arguments"]["use_haste_action"] = json!(true);
    let mut replies = bram_meets_the_wolf();
    replies.extend([hasted.clone(), hasted, bram_swings_at_wolf(), bram_swings_at_wolf()]);
    let result = play(json!({
        "id": "haste-action", "description": "A hasted fighter attacks.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [fighter],
        "rolls": [d20(15), d20(5), d20(2), d20(2), d20(2)],
        "steps": [step("I go for the wolf.", replies, json!([
            committed(2), refused(3, "No Haste action left"), committed(4), committed(5),
            holds("bram", "haste_action", json!(0)), holds("bram", "action", json!(0))
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// When the kill ends the fight, the zombie rises then.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn finger_of_deaths_victim_rises_when_the_fight_ends() {
    let (caster, caster_state) = finger_of_death_caster();
    let mut rolls = rolled(20, &[15, 5]);
    rolls.extend(a_killing_finger());
    let mut expect = vec![committed(2), committed(3)];
    expect.extend(the_guard_rose());
    let result = play(json!({
        "id": "finger-of-death-last-foe", "description": "Finger of Death kills the last foe.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": caster_state}}],
        "participants": [caster], "rolls": rolls,
        "steps": [step("I point at the guard.", vec![
            guard(11),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "guard-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("guard-1", [25.0, 0.0, 0.0], "humanoid")])]})),
            finger_of_death("cast_spell", json!({})),
            ends_the_fight(),
        ], J::Array(expect))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Outside a fight there are no turns, and the zombie rises with the cast.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn finger_of_deaths_victim_rises_outside_a_fight() {
    let (caster, caster_state) = finger_of_death_caster();
    let mut expect = vec![committed(1)];
    expect.extend(the_guard_rose());
    let result = play(json!({
        "id": "finger-of-death-no-fight", "description": "Finger of Death outside a fight.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": caster_state}}],
        "participants": [caster], "rolls": a_killing_finger(),
        "steps": [step("I point at the guard.", vec![
            guard(11),
            finger_of_death("cast_spell_outside_combat",
                            json!({"target_distance": 25, "caster_can_see_target": true})),
        ], J::Array(expect))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Long Rest a fight interrupts after its first hour still gives what a Short Rest would: the
/// level 5 bard has her Bardic Inspiration back.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_interrupted_long_rest_gives_a_short_rests_resources() {
    let (mut bard, mut bard_state) = rift_member(0, "neri", None);
    bard["data"]["level"] = json!(5);
    bard["data"]["classes"] = json!([{"id": "bard", "level": 5}]);
    bard_state["resources"]["bardic_inspiration"] = json!(0);
    let result = play(json!({
        "id": "interrupted-long-rest", "description": "A wolf wakes the bard after two hours.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": rolled(20, &[15, 5]),
        "steps": [step("I sleep under the trees.", vec![
            wolf(),
            tool("begin_srd_rest", json!({"target_state": "neri", "kind": "long", "activity": "sleep"})),
            tool("advance_srd_lasting_time", json!({"elapsed_rounds": 1200})),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [30.0, 0.0, 0.0], "beast")])]})),
            ends_the_fight(),
        ], json!([
            committed(3),
            {"subject": "state", "path": [ENTITIES, "neri", "rest_phase"], "equals": "interrupted"},
            {"subject": "state", "path": [ENTITIES, "neri", "resources", "bardic_inspiration"], "equals": 3}
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A creature with no character sheet can hold its breath under water.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_can_hold_its_breath() {
    let (character, state) = starter("fighter", "bram");
    let result = play(json!({
        "id": "creature-breath", "description": "The wolf falls into the lake.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [character], "rolls": [],
        "steps": [step("I push the wolf off the pier.", vec![
            wolf(),
            tool("set_srd_respiration", json!({"target_state": "wolf-1", "medium": "water"})),
        ], json!([committed(1)]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Rage counts on an Opportunity Attack made with Strength: 6 + 3 Strength + 2 Rage.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn rage_adds_its_damage_to_an_opportunity_attack() {
    let result = barbarian_fight_after(
        "rage-opportunity",
        |_| {},
        vec![hostile("mara", "wolf-1")],
        vec![step(
            "I rage and dare the wolf to run.",
            vec![
                rage(),
                ends_the_turn(),
                tool("move_srd_scene_creature", json!({"actor_state": "wolf-1", "destination": [20, 0, 0]})),
                tool(
                    "prepare_srd_coordinate_opportunity",
                    json!({"reactor_state": "mara", "actor_can_see_target": true, "target_can_see_actor": true,
                           "take_reaction": true, "weapon": "greataxe"}),
                ),
                tool(
                    "resolve_opportunity_attack",
                    json!({"target_is_charmer": false, "fear_source_in_sight": false, "advantage": false,
                           "disadvantage": false}),
                ),
                tool("complete_srd_coordinate_movement", json!({"continue_movement": true})),
                ends_the_turn(),
            ],
            json!([committed(7), wolf_hp(29)]),
        )],
        vec![d20(14), json!({"sides": 12, "value": 6})],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A campaign on the rules 0.4.2 shipped, stopped mid-fight with a cast open, takes these rules: no
/// conflict, its state as it was, and the open cast completes.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_fight_with_a_cast_open_takes_the_rules_update() {
    let result = updated_mid_cast_from(
        "shipped-0.4.2",
        "update-042-mid-cast",
        the_cast_settles(),
        &the_wolf_fails_its_save(),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A creature held under water runs out of breath, and the sixth level of Exhaustion kills it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn six_levels_of_exhaustion_kill() {
    let (character, state) = starter("fighter", "bram");
    let result = play(json!({
        "id": "exhaustion-kills", "description": "The wolf drowns.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [character], "rolls": [],
        "steps": [step("I hold the wolf under for an hour.", vec![
            wolf(),
            tool("set_srd_respiration", json!({"target_state": "wolf-1", "medium": "water"})),
            tool("advance_srd_lasting_time", json!({"elapsed_rounds": 600})),
        ], json!([
            committed(2),
            {"subject": "state", "path": [ENTITIES, "wolf-1", "exhaustion_level"], "equals": 6},
            {"subject": "state", "path": [ENTITIES, "wolf-1", "is_alive"], "equals": false}
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A campaign saved on SRD Lite 0.3.15 takes these rules: no conflict, its state as it was, and
/// its cleric makes a saving throw. `tests/fixtures` holds the package as it shipped and the
/// cleric's saved sheet and state.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_campaign_on_0_3_15_takes_the_rules_update() {
    let saved = read_json("tests/fixtures/alpha4-starter-cleric.json");
    let package = repository().join("tests/fixtures/alpha4-lite.sylvia-gm-package");
    let result = play_updating_archive(
        || std::fs::read(package).unwrap(),
        json!({
            "id": "update-0315", "description": "A campaign saved on 0.3.15 takes the rules update.",
            "covers": [], "initial_state": saved["initial_state"], "participants": [saved["participant"]],
            "rolls": rolled(20, &[12]),
            "steps": [
                {"kind": "rules_update", "expect": [
                    {"subject": "receipt", "path": ["preview", "conflicts"], "equals": []},
                    {"subject": "receipt", "path": ["preview", "compatible"], "equals": true},
                    {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
                    {"subject": "receipt", "path": ["state_kept"], "equals": true}]},
                {"kind": "resume", "expect": []},
                step("I look away from the singer.", vec![saves("hero", "wisdom", "charmed")], json!([
                    committed(0)]))
            ]
        }),
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// 0.4.2's rules let a Freezing Sphere ask to hold the globe, which never happened, and a cast left
/// open keeps the wish. These rules have no such input: the campaign updates, and the open cast
/// finishes as the burst.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_open_freezing_sphere_finishes_after_the_rules_update() {
    let neri = NeriCast::new("freezing_sphere", "cast-point", "spell_slot_6", json!({}));
    let mut after = the_cast_settles();
    after["expect"] = json!([
        {"subject": "receipt", "path": ["status"], "equals": "committed"},
        {"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"},
        {"subject": "state", "path": [LASTING, "pending_srd_actions"], "equals": {}},
        {"subject": "state", "path": [ENTITIES, "neri", "resources", "spell_slot_6"], "equals": 1},
        neri_hp_is(9),
        wolf_hp_is(1)
    ]);
    let result = updated_with_open_cast(
        "shipped-0.4.2",
        "update-042-freezing-sphere",
        neri.caster(Some("companion")),
        json!({"spell": "freezing_sphere", "caster": "neri", "caster_state": "neri",
               "slot_resource": "spell_slot_6", "verbal_component_available": true,
               "somatic_component_available": true, "material_component_available": true,
               "material_item_ids": ["component_pouch"], "environment_origin": [60, 20, 0],
               "targets": ["wolf-1"], "freezing_sphere_hold": true}),
        after,
        &[rolled(6, &[2; 10]), rolled(20, &[18])].concat(),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A character saved by 0.4.2 takes these rules between fights and has their species' traits from
/// then on, with nothing about them changed by the update.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_character_has_their_species_traits_after_the_rules_update() {
    let (character, state) = of_species("Elf");
    let result = play_updating(
        "shipped-0.4.2",
        json!({
            "id": "update-042-elf", "description": "An elf saved by 0.4.2 takes the rules update.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"bram": state}},
                              {"key": "state", "value": rift_state("shipped-0.4.2")}],
            "participants": [character], "rolls": rolled(20, &[3, 17]),
            "steps": [
                {"kind": "rules_update", "expect": [
                    {"subject": "receipt", "path": ["preview", "conflicts"], "equals": []},
                    {"subject": "receipt", "path": ["preview", "compatible"], "equals": true},
                    {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
                    {"subject": "receipt", "path": ["state_kept"], "equals": true}]},
                {"kind": "resume", "expect": []},
                step("I look away from the singer.", vec![saves("bram", "wisdom", "charmed")], json!([
                    committed(0),
                    {"subject": "tool_results", "path": [0, "result", "result", "result_card", "details", 0],
                     "equals": {"label": "D20 results", "value": [17, 3], "emphasis": false}}]))
            ]
        }),
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// `reactor` strikes with `weapon` at the creature walking out of its reach.
fn reactor_strikes(reactor: &str, weapon: &str) -> J {
    tool(
        "prepare_srd_coordinate_opportunity",
        json!({"reactor_state": reactor, "actor_can_see_target": true, "target_can_see_actor": true,
               "take_reaction": true, "weapon": weapon}),
    )
}

/// The prepared Opportunity Attack resolves.
fn the_opportunity_attack_resolves() -> J {
    tool(
        "resolve_opportunity_attack",
        json!({"target_is_charmer": false, "fear_source_in_sight": false, "advantage": false,
               "disadvantage": false}),
    )
}

/// The GM finishes (`go_on`) or cancels the move that waits.
fn the_waiting_move(go_on: bool) -> J {
    tool("complete_srd_coordinate_movement", json!({"continue_movement": go_on}))
}

/// The wolf's turn, standing between Neri and Bram, each 2.5 ft off its line, so that walking away
/// along it leaves both their reaches at once. Neri and Bram have already had their turns, so each
/// has a Reaction. The fight ends once `replies` are done.
fn wolf_walks_out_between_them(id: &str, wolf: J, replies: Vec<J>, rolls: Vec<J>, expect: J) -> JsonMap {
    wolf_walks_out_to(40.0, id, wolf, replies, rolls, expect)
}

/// The same, with the wolf on its way to `x`.
fn wolf_walks_out_to(x: f64, id: &str, wolf: J, replies: Vec<J>, rolls: Vec<J>, expect: J) -> JsonMap {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let (fighter, fighter_state) = rift_member(1, "bram", None);
    let mut all = vec![
        wolf,
        hostile("neri", "wolf-1"),
        hostile("bram", "wolf-1"),
        tool(
            "start_group_combat_encounter",
            json!({"combatants": ["neri", "wolf-1", "bram"],
                   "combat_scenes": [field(vec![body("neri", [0.0, 2.5, 0.0], "humanoid"),
                                                body("wolf-1", [5.0, 0.0, 0.0], "beast"),
                                                body("bram", [0.0, -2.5, 0.0], "humanoid")])]}),
        ),
        ends_the_turn(),
        ends_the_turn(),
        wolf_moves_to(x),
    ];
    all.extend(replies);
    all.push(ends_the_fight());
    let all_rolls = [rolled(20, &[20, 1, 10]), rolls].concat();
    play(json!({
        "id": id, "description": "The wolf walks away from Neri and Bram.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state}}],
        "participants": [bard, fighter],
        "rolls": all_rolls,
        "steps": [step("I let the wolf come to me.", all, expect)]
    }))
}

const NO_SAVED_MOVE: [&str; 2] = [LASTING, "pending_srd_movement"];
const HALTED: &str = "Ends here: the creature can no longer move";

/// The wolf walks away, and Neri's Opportunity Attack kills it. Its move ends there by itself:
/// Bram, whose reach it was leaving at the same step, is not asked, nobody has to cancel the rest
/// of the move, its turn ends, and Neri acts.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_killed_on_its_way_ends_its_move_and_its_turn() {
    let mut frail = wolf();
    frail["arguments"]["hit_points"] = json!(1);
    let result = wolf_walks_out_between_them(
        "move-killed",
        frail,
        vec![
            reactor_strikes("neri", "dagger"),
            the_opportunity_attack_resolves(),
            ends_the_turn(),
            tool("take_dodge_action", json!({"actor": "neri"})),
        ],
        vec![d20(18), json!({"sides": 4, "value": 3})],
        json!([
            committed(8),
            {"subject": "tool_results", "path": [8, "result", "result", "result_card", "summary", 6],
             "equals": {"label": "Movement", "value": HALTED, "emphasis": false}},
            committed(9),
            committed(10),
            wolf_hp(0),
            {"subject": "state", "path": NO_SAVED_MOVE, "equals": null},
            {"subject": "state", "path": [ENTITIES, "bram", "reaction_available"], "equals": true}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bram grabs the wolf as it walks away. Its Speed is 0, so the move ends there; the wolf still
/// has its action, tries to break free with it, and its turn ends.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_grappled_on_its_way_ends_its_move_and_can_still_act() {
    let result = wolf_walks_out_between_them(
        "move-grappled",
        wolf(),
        vec![
            reactor_strikes("bram", "unarmed_strike"),
            tool(
                "resolve_unarmed_opportunity_attack",
                json!({"effect": "grapple", "target_save_ability": "strength", "hand_free": true,
                       "target_is_charmer": false, "fear_source_in_sight": false}),
            ),
            wolf_takes("escape_srd_grapple_action", json!({"ability": "strength"})),
            ends_the_turn(),
        ],
        rolled(20, &[1, 1]),
        json!([
            committed(8),
            committed(9),
            committed(10),
            {"subject": "state", "path": [ENTITIES, "wolf-1", "conditions"], "equals": ["grappled"]},
            {"subject": "state", "path": NO_SAVED_MOVE, "equals": null}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bram shoves the wolf Prone as it walks away.
fn bram_shoves_it_prone() -> Vec<J> {
    vec![
        reactor_strikes("bram", "unarmed_strike"),
        tool(
            "resolve_unarmed_opportunity_attack",
            json!({"effect": "shove_prone", "target_save_ability": "strength", "hand_free": true,
                   "target_is_charmer": false, "fear_source_in_sight": false}),
        ),
    ]
}

/// The wolf wanted to run nearly all of its Speed and lies Prone part-way. Crawling costs twice as
/// much and standing up half its Speed, so it can't get there: its move ends where it lies, the card
/// says so, nobody else is asked, and it can still act. Once the fight is over it is up.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_shoved_prone_on_its_way_ends_a_move_it_cannot_finish() {
    let after = vec![wolf_takes("take_dodge_action", json!({})), ends_the_turn()];
    let result = wolf_walks_out_between_them(
        "move-prone",
        wolf(),
        [bram_shoves_it_prone(), after].concat(),
        rolled(20, &[1]),
        json!([
            committed(8),
            {"subject": "tool_results", "path": [8, "result", "result", "result_card", "summary", 2],
             "equals": {"label": "Movement", "emphasis": false,
                        "value": "Ends here: not enough movement left to go on while Prone"}},
            committed(9),
            committed(10),
            {"subject": "state", "path": [ENTITIES, "wolf-1", "conditions"], "equals": []},
            {"subject": "state", "path": [ENTITIES, "neri", "reaction_available"], "equals": true},
            {"subject": "state", "path": NO_SAVED_MOVE, "equals": null}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The wolf wanted to go only a little further, and has the movement to crawl there: its move waits
/// for the GM, as any that can go on.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_shoved_prone_on_its_way_waits_when_it_can_still_crawl_there() {
    let after = vec![ends_the_turn(), the_waiting_move(false), ends_the_turn()];
    let result = wolf_walks_out_to(
        15.0,
        "move-prone-crawls",
        wolf(),
        [bram_shoves_it_prone(), after].concat(),
        rolled(20, &[1]),
        json!([
            committed(8),
            {"subject": "tool_results", "path": [9, "result", "reason"],
             "equals": MOVE_WAITS},
            committed(10),
            committed(11),
            {"subject": "state", "path": NO_SAVED_MOVE, "equals": null}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Neri walks away from the wolf at 1 Hit Point and its bite drops her. Her turn ends and the wolf
/// acts, with no saved move in the way.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_character_dropped_on_her_way_ends_her_turn() {
    let (bard, mut bard_state) = rift_member(0, "neri", Some("companion"));
    bard_state["hp"] = json!(1);
    let rolls = [rolled(20, &[15, 5, 18]), rolled(4, &[1, 1])].concat();
    let result = play(json!({
        "id": "move-dropped", "description": "The wolf's bite drops Neri as she walks away.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": rolls,
        "steps": [step("I back away from the wolf.", vec![
            wolf(),
            hostile("wolf-1", "neri"),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
            tool("move_srd_scene_creature", json!({"actor_state": "neri", "destination": [-20, 0, 0]})),
            tool("prepare_srd_coordinate_opportunity", json!({
                "reactor_state": "wolf-1", "actor_can_see_target": true, "target_can_see_actor": true,
                "take_reaction": true, "attack_ability": "strength", "attack_modifier": 4,
                "damage_dice_count": 2, "damage_die_size": "4", "damage_modifier": 2,
                "damage_type": "piercing"})),
            the_opportunity_attack_resolves(),
            ends_the_turn(),
            wolf_takes("take_dodge_action", json!({})),
            ends_the_fight(),
        ], json!([
            committed(5),
            committed(6),
            committed(7),
            {"subject": "state", "path": [ENTITIES, "neri", "hp"], "equals": 0},
            {"subject": "state", "path": NO_SAVED_MOVE, "equals": null}
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The wolf's move waits after a miss, and only then does a fall kill it. Finishing the move ends it
/// where the wolf stands; so does ending the turn (`by_turn`).
fn halted_while_waiting(id: &str, by_turn: bool) {
    let mut replies = vec![
        reactor_strikes("neri", "dagger"),
        the_opportunity_attack_resolves(),
        tool("resolve_srd_fall", json!({"target_state": "wolf-1", "distance": 20})),
    ];
    if !by_turn {
        replies.push(the_waiting_move(true));
    }
    replies.push(ends_the_turn());
    let last = 6 + replies.len();
    let result = wolf_walks_out_between_them(
        id,
        wolf(),
        replies,
        [rolled(20, &[1]), rolled(6, &[6, 6])].concat(),
        json!([
            committed(9),
            wolf_hp(0),
            committed(last),
            {"subject": "state", "path": NO_SAVED_MOVE, "equals": null}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_killed_while_its_move_waits_ends_its_turn() {
    halted_while_waiting("move-killed-waiting-turn", true);
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_killed_while_its_move_waits_does_not_go_on() {
    halted_while_waiting("move-killed-waiting-finish", false);
}

/// A move that can still go on is the GM's to finish or cancel. Until then the turn does not end,
/// and the refusal says what is waiting and who settles it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_move_that_can_go_on_waits_for_the_gm() {
    let result = wolf_walks_out_between_them(
        "move-waits",
        wolf(),
        vec![
            reactor_strikes("neri", "dagger"),
            the_opportunity_attack_resolves(),
            ends_the_turn(),
            the_waiting_move(false),
            ends_the_turn(),
        ],
        rolled(20, &[1]),
        json!([
            committed(8),
            {"subject": "tool_results", "path": [9, "result", "reason"],
             "equals": MOVE_WAITS},
            committed(10),
            committed(11),
            {"subject": "state", "path": NO_SAVED_MOVE, "equals": null}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Tavin Bell of "A Debt in Iron" as the Plan ships him, and his entity state.
fn tavin() -> (J, J) {
    let file = read_json("campaign-plans/a-debt-in-iron/setting-files/characters/tavin-bell.json");
    let record = read_json("rulesets/srd-lite/package-record.json");
    let declaration = &record["participant_artifacts"][0];
    let data = file["participant"]["data"].as_object().or_else(|| file["participant"].as_object()).unwrap();
    let state = verify_initial_character_state(
        &J::Object(data.clone()),
        file["entity_state"].as_object().unwrap(),
        declaration["entity_state_schema"].as_object().unwrap(),
        declaration["initial_state_calculations"].as_array().unwrap(),
        declaration.get("initial_state_validation"),
        file.get("setting_data"),
    )
    .unwrap();
    let participant = json!({"id": "tavin", "kind": declaration["kind"],
                             "schema_id": declaration["schema_id"], "data": data});
    (participant, J::Object(state))
}

/// The GM saves pack changes, one entry a character: `[("tavin", {"gave": …})]`. Saved, it ends the turn.
fn save_packs(revision: u64, changes: &[(&str, J)]) -> J {
    let updates: Vec<J> = changes
        .iter()
        .map(|(id, fields)| json!({"participant_id": id, "expected_revision": revision, "fields": fields}))
        .collect();
    tool(
        "update_campaign_file",
        json!({"state_change": "changed", "state_change_summary": "Goods and coins changed hands.",
               "character_updates": updates,
               "revised_player_facing_response": [{"kind": "narration", "text": "The trade is settled."}]}),
    )
}

// Goods that change hands: what is bought, sold or carried is what the hands can use.

/// One trade: `who` receives `received` and gives `gave`, at the campaign's `revision`, which each committed
/// action raises by one.
fn trade(revision: u64, who: &str, received: &[(&str, u64)], gave: &[(&str, u64)], expect: J) -> J {
    let goods = |list: &[(&str, u64)]| -> J {
        list.iter().map(|(item, quantity)| json!({"inventory_item": item, "quantity": quantity})).collect()
    };
    json!({"kind": "gm_turn", "message": "We trade.",
           "replies": [save_packs(revision, &[(who, json!({"received": goods(received), "gave": goods(gave)}))])],
           "expect": expect})
}

/// Bram, at the start of his fight with the wolf 30 feet away, his `ranged` set in hand.
fn aims_at_the_wolf(ranged: &str) -> J {
    json!({"kind": "gm_turn", "message": "I take aim at the wolf.", "expect": [], "replies": [
        tool("prepare_srd_weapon_set", json!({"actor_state": "bram",
            "loadout": [{"set_name": "ranged", "main_hand": ranged, "off_hand": ranged}]})),
        tool("activate_srd_weapon_set", json!({"actor_state": "bram", "set_name": "ranged"})),
        wolf(),
        tool("start_combat_encounter_entities", json!({
            "first_actor": "bram", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("bram", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [15.0, 0.0, 0.0], "beast")])]})),
        tool("take_dodge_action", json!({"actor": "bram"})),
        tool("end_combat_turn", json!({})),
        tool("end_combat_turn", json!({})),
        {"kind": "narration", "text": "The wolf circles."}
    ]})
}

/// The Combat map's attack `action` on the wolf.
fn shoots(action: &str, expect: J) -> J {
    json!({"kind": "player_action",
           "source": {"kind": "panel", "surface_id": "srd-coordinate-map", "action_id": action},
           "selection": {"map_revision": 1, "actor": "bram", "target": "wolf-1"},
           "confirm": true, "expect": expect})
}

fn bram_trades(id: &str, rolls: Vec<J>, steps: Vec<J>) -> JsonMap {
    let (bram, state) = rift_member(1, "bram", Some("player_character"));
    play(json!({
        "id": id, "description": "Goods change hands, and the hands use them.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [bram], "rolls": rolls, "steps": steps
    }))
}

fn fight_rolls(more: &[(i64, i64)]) -> Vec<J> {
    [(20, 15), (20, 5)]
        .iter()
        .chain(more)
        .map(|(sides, value)| json!({"sides": sides, "value": value}))
        .collect()
}

/// Bolts bought in play are bolts to shoot. A crossbow gained in play could never be fired: its
/// bolts lay in the pack and the attack counted none.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_crossbow_bought_with_its_bolts_shoots() {
    let result = bram_trades(
        "crossbow-bought-and-shot",
        fight_rolls(&[(20, 15), (8, 4)]),
        vec![
            trade(
                0,
                "bram",
                &[("light_crossbow", 1), ("bolt", 20)],
                &[],
                json!([
                {"subject": "state", "path": [ENTITIES, "bram", "inventory_quantities", "bolt"], "equals": 20}]),
            ),
            aims_at_the_wolf("light_crossbow"),
            shoots(
                "attack-ranged-dexterity",
                json!([
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "state", "path": [ENTITIES, "bram", "ammunition", "bolt"], "equals": 19},
                {"subject": "state", "path": [ENTITIES, "bram", "inventory_quantities", "bolt"], "equals": 19}]),
            ),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A pack saved before its bolts were counted: the attack counts them from the pack.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_pack_whose_bolts_nobody_counted_shoots_too() {
    let (bram, mut state) = rift_member(1, "bram", Some("player_character"));
    for (item, count) in [("light_crossbow", 1), ("bolt", 7)] {
        state["inventory"].as_array_mut().unwrap().push(json!(item));
        state["inventory_quantities"][item] = json!(count);
    }
    let result = play(json!({
        "id": "bolts-nobody-counted", "description": "Bram has carried a crossbow for a while.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [bram], "rolls": fight_rolls(&[(20, 15), (8, 4)]),
        "steps": [aims_at_the_wolf("light_crossbow"),
                  shoots("attack-ranged-dexterity", json!([
                      {"subject": "receipt", "path": ["status"], "equals": "committed"},
                      {"subject": "state", "path": [ENTITIES, "bram", "ammunition", "bolt"], "equals": 6},
                      {"subject": "state", "path": [ENTITIES, "bram", "inventory_quantities", "bolt"], "equals": 6}]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// What Bram has left to shoot and what his pack says are one number.
fn arrows_left(count: u64) -> J {
    json!([{"subject": "state", "path": [ENTITIES, "bram", "ammunition", "arrow"], "equals": count},
           {"subject": "state", "path": [ENTITIES, "bram", "inventory_quantities", "arrow"], "equals": count}])
}

/// Bram as the Plan ships him, with `shots` left of the arrows his pack counts.
fn bram_who_shot(shots: u64, pack: u64, spent: u64) -> (J, J) {
    let (bram, mut state) = rift_member(1, "bram", Some("player_character"));
    state["ammunition"]["arrow"] = json!(shots);
    state["ammunition_expended"]["arrow"] = json!(spent);
    state["inventory_quantities"]["arrow"] = json!(pack);
    (bram, state)
}

/// The last arrow shot leaves the pack.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_last_arrow_shot_leaves_the_pack() {
    let (bram, state) = bram_who_shot(1, 1, 1);
    let mut carried = state["inventory"].as_array().unwrap().clone();
    carried.retain(|item| item != "arrow");
    let result = play(json!({
        "id": "the-last-arrow", "description": "Bram shoots his last arrow.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [bram], "rolls": fight_rolls(&[(20, 15), (6, 1)]),
        "steps": [
            aims_at_the_wolf("shortbow"),
            shoots("attack-ranged-dexterity", json!([
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "state", "path": [ENTITIES, "bram", "ammunition", "arrow"], "equals": 0},
                {"subject": "state", "path": [ENTITIES, "bram", "inventory"], "equals": carried}])),
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A pack saved while shooting never changed its count: the shots left are what he can sell.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_older_packs_arrow_count_becomes_the_shots_left() {
    let (bram, state) = bram_who_shot(5, 20, 15);
    let result = play(json!({
        "id": "an-older-pack", "description": "Bram shot fifteen arrows before the pack counted them.",
        "covers": [], "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [bram], "rolls": [],
        "steps": [trade(0, "bram", &[], &[("arrow", 2)], arrows_left(3)),
                  trade(1, "bram", &[("arrow", 20)], &[], arrows_left(23))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// 0.4.2 put bought arrows in the pack and never counted them as shots. Bram shot all twenty, bought
/// twenty more and was refused. They are his: he shoots one, and nineteen are left in both places. A pack that
/// says twenty after twenty shots is either his first quiver, shot empty, or twenty bought by somebody whose
/// first quiver was never listed. Nothing says which, so he has twenty.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn arrows_bought_before_the_update_are_shot() {
    for pack in [40, 20] {
        let (bram, state) = bram_who_shot(0, pack, 20);
        let mut shot = vec![json!({"subject": "receipt", "path": ["status"], "equals": "committed"})];
        shot.extend(arrows_left(19).as_array().unwrap().iter().cloned());
        let result = play(json!({
            "id": format!("arrows-bought-before-the-update-{pack}"), "description": "Bram bought arrows under 0.4.2.",
            "covers": [], "initial_state": [{"key": "entities", "value": {"bram": state}}],
            "participants": [bram], "rolls": fight_rolls(&[(20, 15), (6, 1)]),
            "steps": [aims_at_the_wolf("shortbow"), shoots("attack-ranged-dexterity", J::Array(shot))]
        }));
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// An older pack is given its arrows once. Bram's quiver of two was shot empty under 0.4.2 and the pack still
/// says two. After the update he has two, each shot takes one from the pack, and then he is out: the next shot
/// is refused, and a trade after the fight gives none back.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_older_pack_that_runs_dry_stays_dry() {
    let (bram, state) = bram_who_shot(0, 2, 2);
    let mut empty = state["inventory"].as_array().unwrap().clone();
    empty.retain(|item| item != "arrow");
    let status = |status: &str| json!({"subject": "receipt", "path": ["status"], "equals": status});
    let out = |inventory: &[J]| {
        vec![
            holds("bram", "inventory", json!(inventory)),
            json!({"subject": "state", "path": [ENTITIES, "bram", "ammunition", "arrow"], "equals": 0}),
        ]
    };
    let (mut first, mut last) = (vec![status("committed")], vec![status("committed")]);
    first.extend(arrows_left(1).as_array().unwrap().iter().cloned());
    last.extend(out(&empty));
    let around = || {
        json!({"kind": "gm_turn", "message": "I hold my ground.", "expect": [], "replies": [
            tool("end_combat_turn", json!({})), tool("end_combat_turn", json!({})),
            {"kind": "narration", "text": "The wolf circles."}]})
    };
    let mut roped = empty.clone();
    roped.push(json!("rope"));
    let result = play_updating(
        "shipped-0.4.2",
        json!({
            "id": "an-older-pack-runs-dry", "description": "A saved campaign takes the rules update.",
            "covers": [], "participants": [bram], "rolls": fight_rolls(&[(20, 2), (20, 2)]),
            "initial_state": [{"key": "entities", "value": {"bram": state}},
                              {"key": "state", "value": rift_state("shipped-0.4.2")}],
            "steps": [
                {"kind": "gm_turn", "message": "I look around.", "expect": [],
                 "replies": [{"kind": "narration", "text": "The road is quiet."}]},
                {"kind": "rules_update", "expect": [
                    {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
                    {"subject": "receipt", "path": ["state_kept"], "equals": true}]},
                {"kind": "resume", "expect": []},
                aims_at_the_wolf("shortbow"),
                shoots("attack-ranged-dexterity", J::Array(first)),
                around(),
                shoots("attack-ranged-dexterity", J::Array(last)),
                {"kind": "gm_turn", "message": "I shoot again.", "replies": [
                    tool("end_combat_turn", json!({})), tool("end_combat_turn", json!({})),
                    tool("begin_srd_character_attack", json!({
                        "actor": "bram", "target": "wolf-1", "weapon": "shortbow", "attack_sequence": "primary",
                        "use_graze_on_miss": false, "attack_mode": "ranged", "attack_ability": "dexterity",
                        "mounted": false, "circumstantial_modifier": 0, "advantage": false, "disadvantage": false,
                        "actor_can_see_target": true, "target_can_see_actor": true, "target_is_charmer": false,
                        "fear_source_in_sight": false, "attack_distance": 30, "wielding_two_handed": true})),
                    tool("end_combat_encounter", json!({"end_reason": "fighting_stopped"})),
                    {"kind": "narration", "text": "The quiver is empty, and the wolf slinks off."}],
                 "expect": J::Array([vec![
                    refused(2, "This ranged weapon requires one available piece of its declared ammunition."),
                    committed(3)], out(&empty)].concat())},
                trade(28, "bram", &[("rope", 1)], &[], J::Array(out(&roped)))
            ]
        }),
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Under 0.4.2 Bram shot his twenty arrows and found ten again. The pack went on saying twenty, and nothing
/// wrote down the ten he lost. After the update he has them back, once: he shoots one of twenty.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn arrows_lost_before_the_update_come_back_once() {
    let (bram, state) = bram_who_shot(10, 20, 0);
    let mut shot = vec![json!({"subject": "receipt", "path": ["status"], "equals": "committed"})];
    shot.extend(arrows_left(19).as_array().unwrap().iter().cloned());
    let result = play_updating(
        "shipped-0.4.2",
        json!({
            "id": "arrows-lost-before-the-update", "description": "A saved campaign takes the rules update.",
            "covers": [], "participants": [bram], "rolls": fight_rolls(&[(20, 15), (6, 1)]),
            "initial_state": [{"key": "entities", "value": {"bram": state}},
                              {"key": "state", "value": rift_state("shipped-0.4.2")}],
            "steps": [
                {"kind": "gm_turn", "message": "I look around.", "expect": [],
                 "replies": [{"kind": "narration", "text": "The road is quiet."}]},
                {"kind": "rules_update", "expect": [
                    {"subject": "receipt", "path": ["preview", "compatible"], "equals": true},
                    {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
                    {"subject": "receipt", "path": ["state_kept"], "equals": true}]},
                {"kind": "resume", "expect": []},
                aims_at_the_wolf("shortbow"),
                shoots("attack-ranged-dexterity", J::Array(shot))
            ]
        }),
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The same purchase, and the next thing Bram buys is something else. Every arrow stays, whether he had
/// shot his first twenty or none.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_trade_keeps_the_arrows_bought_before_the_update() {
    for (shots, spent, pack, left) in [(0, 20, 40, 20), (0, 20, 20, 20), (20, 0, 40, 40)] {
        let (bram, state) = bram_who_shot(shots, pack, spent);
        let result = play(json!({
            "id": format!("a-trade-keeps-{left}-of-{pack}-arrows"), "description": "Bram buys rope.",
            "covers": [], "initial_state": [{"key": "entities", "value": {"bram": state}}],
            "participants": [bram], "rolls": [],
            "steps": [trade(0, "bram", &[("rope", 1)], &[], arrows_left(left))]
        }));
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// Nobody goes into a fight with a wrong count: an older pack says twenty and five are left, or the pack
/// of a ready-made character lists no arrows at all. The fight starts, and the pack says what he can shoot.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_fight_starts_with_the_packs_arrows_counted() {
    let (bram, older) = bram_who_shot(5, 20, 15);
    let (_, mut unlisted) = bram_who_shot(20, 20, 0);
    unlisted["inventory"].as_array_mut().unwrap().retain(|item| item != "arrow");
    unlisted["inventory_quantities"].as_object_mut().unwrap().remove("arrow");
    for (state, left) in [(older, 5), (unlisted, 20)] {
        let mut carried = state["inventory"].as_array().unwrap().clone();
        if !carried.contains(&json!("arrow")) {
            carried.push(json!("arrow"));
        }
        let mut counted = arrows_left(left).as_array().unwrap().clone();
        counted.push(json!({"subject": "state", "path": [ENTITIES, "bram", "inventory"], "equals": carried}));
        let mut fight = aims_at_the_wolf("shortbow");
        fight["expect"] = J::Array(counted);
        let result = play(json!({
            "id": format!("a-fight-starts-with-{left}-arrows"), "description": "Bram faces a wolf.",
            "covers": [], "initial_state": [{"key": "entities", "value": {"bram": state}}],
            "participants": [bram.clone()], "rolls": fight_rolls(&[]), "steps": [fight]
        }));
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// Arrows bought on top of the ones he had, then some sold.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn arrows_bought_and_sold_change_the_shots_left() {
    let result = bram_trades(
        "arrows-bought-and-sold",
        vec![],
        vec![
            trade(0, "bram", &[("arrow", 20)], &[], arrows_left(40)),
            trade(1, "bram", &[], &[("arrow", 15)], arrows_left(25)),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Darts bought in play can be thrown.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn darts_bought_in_play_are_thrown() {
    let result = bram_trades(
        "darts-bought-and-thrown",
        fight_rolls(&[(20, 15), (4, 3)]),
        vec![
            trade(
                0,
                "bram",
                &[("dart", 5)],
                &[],
                json!([
                {"subject": "state", "path": [ENTITIES, "bram", "inventory_quantities", "dart"], "equals": 5}]),
            ),
            aims_at_the_wolf("dart"),
            shoots(
                "attack-thrown-dexterity",
                json!([
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "state", "path": [ENTITIES, "bram", "resources", "darts"], "equals": 4},
                {"subject": "state", "path": [ENTITIES, "bram", "inventory_quantities", "dart"], "equals": 4}]),
            ),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A spare of the sword in hand is bought and sold again: the one in hand stays there. The sale
/// was refused, because the pack was saved before the sold copy left it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_spare_of_the_sword_in_hand_is_sold() {
    let swords = |count: u64| {
        json!([
        {"subject": "state", "path": [ENTITIES, "bram", "inventory_quantities", "greatsword"], "equals": count},
        {"subject": "state", "path": [ENTITIES, "bram", "weapon_sets", "melee", "main_hand"], "equals": "greatsword"}])
    };
    let result = bram_trades(
        "a-spare-sword-sold",
        vec![],
        vec![
            trade(0, "bram", &[("greatsword", 1)], &[], swords(2)),
            trade(1, "bram", &[], &[("greatsword", 1)], swords(1)),
        ],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A step's expected pack: each item and its count, in order.
fn expect_pack<N: AsRef<str>>(id: &str, pack: &[(N, u64)]) -> [J; 2] {
    let items: Vec<&str> = pack.iter().map(|(item, _)| item.as_ref()).collect();
    let counts: JsonMap = pack.iter().map(|(item, count)| (item.as_ref().to_owned(), json!(count))).collect();
    [
        json!({"subject": "state", "path": [ENTITIES, id, "inventory"], "equals": items}),
        json!({"subject": "state", "path": [ENTITIES, id, "inventory_quantities"], "equals": counts}),
    ]
}

/// Tavin's pack as the Plan ships it, with `gold` for its gold, then `more`.
fn tavin_pack(gold: u64, more: &[(&str, u64)]) -> Vec<(String, u64)> {
    let (_, state) = tavin();
    let counts = &state["inventory_quantities"];
    let shipped = state["inventory"].as_array().unwrap().iter().map(|name| name.as_str().unwrap());
    let mut pack: Vec<(String, u64)> = shipped
        .map(|name| (name.to_owned(), if name == "gp" { gold } else { counts[name].as_u64().unwrap() }))
        .collect();
    pack.extend(more.iter().map(|(name, count)| ((*name).to_owned(), *count)));
    pack.retain(|(_, count)| *count > 0);
    pack
}

fn item(name: &str, quantity: u64) -> J {
    json!({"inventory_item": name, "quantity": quantity})
}

/// One GM turn: the player's words, the GM's replies, and what must hold after them.
fn pack_turn(message: &str, replies: Vec<J>, expect: Vec<J>) -> J {
    json!({"kind": "gm_turn", "message": message, "replies": replies, "expect": expect})
}

fn play_packs(id: &str, description: &str, cast: Vec<(J, J)>, rolls: J, steps: Vec<J>) {
    let entities: JsonMap =
        cast.iter().map(|(who, state)| (who["id"].as_str().unwrap().to_owned(), state.clone())).collect();
    let participants: Vec<&J> = cast.iter().map(|(who, _)| who).collect();
    let result = play(json!({
        "id": id, "description": description, "covers": [],
        "initial_state": [{"key": "entities", "value": entities}],
        "participants": participants, "rolls": rolls, "steps": steps
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Tavin starts with a count for everything he carries, and his Healer's Kit works.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn tavin_starts_counted_and_his_healers_kit_works() {
    let (who, state) = tavin();
    let (patient, patient_state) = (dying_creatures(1), "dying-1");
    let (items, counts) = (state["inventory"].as_array().unwrap(), &state["inventory_quantities"]);
    assert_eq!(items.len(), counts.as_object().unwrap().len());
    assert!(items.iter().all(|name| counts[name.as_str().unwrap()].as_u64() >= Some(1)));
    assert_eq!((&counts["gp"], &counts["javelin"]), (&json!(18), &json!(8)));
    let mut entities = patient;
    entities.insert("tavin".into(), state);
    let kit = tool(
        "use_srd_healers_kit",
        json!({"actor": "tavin", "actor_state": "tavin", "target_state": patient_state}),
    );
    let mut expect = vec![
        json!({"subject": "tool_results", "path": [0, "result", "status"], "equals": "action_committed"}),
        json!({"subject": "state", "path": [ENTITIES, patient_state, "stable"], "equals": true}),
        json!({"subject": "state", "path": [ENTITIES, "tavin", "healers_kit_uses"], "equals": 9}),
    ];
    expect.extend(expect_pack("tavin", &tavin_pack(18, &[])));
    let result = play(json!({
        "id": "tavin-healers-kit", "description": "Tavin stabilizes a dying creature.", "covers": [],
        "initial_state": [{"key": "entities", "value": entities}],
        "participants": [who], "rolls": [{"sides": 4, "value": 2}],
        "steps": [pack_turn("I use my kit on them.", vec![kit, json!({"kind": "narration", "text": "They breathe again."})], expect)]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Healer's Kit in a pack saved without any counts is one kit: it can be used down to its last
/// use, the pack records the kit while it holds it, and the used-up kit then leaves the pack.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_healers_kit_nobody_counted_is_used_and_then_counted() {
    let (who, mut state) = tavin();
    state.as_object_mut().unwrap().remove("inventory_quantities");
    state["healers_kit_uses"] = json!(2);
    let mut without_it = state["inventory"].as_array().unwrap().clone();
    without_it.retain(|name| name != "healers_kit");
    let mut entities = dying_creatures(3);
    entities.insert("tavin".into(), state);
    let kit = |n: usize| {
        tool(
            "use_srd_healers_kit",
            json!({"actor": "tavin", "actor_state": "tavin", "target_state": format!("dying-{n}")}),
        )
    };
    let tavin_has = |field: &str, value: J| json!({"subject": "state", "path": [ENTITIES, "tavin", field], "equals": value});
    let narration = |text: &str| json!({"kind": "narration", "text": text});
    let result = play(json!({
        "id": "uncounted-healers-kit", "description": "Tavin uses up a kit his saved pack never counted.",
        "covers": [], "initial_state": [{"key": "entities", "value": entities}],
        "participants": [who], "rolls": [{"sides": 4, "value": 2}, {"sides": 4, "value": 2}],
        "steps": [
            pack_turn(
                "I use my kit on the first of them.",
                vec![kit(1), narration("They breathe again.")],
                vec![
                    json!({"subject": "state", "path": [ENTITIES, "dying-1", "stable"], "equals": true}),
                    tavin_has("healers_kit_uses", json!(1)),
                    tavin_has("inventory_quantities", json!({"healers_kit": 1})),
                ],
            ),
            pack_turn(
                "Now the other two.",
                vec![kit(2), kit(3), narration("The kit is empty.")],
                vec![
                    json!({"subject": "state", "path": [ENTITIES, "dying-2", "stable"], "equals": true}),
                    json!({"subject": "state", "path": [ENTITIES, "dying-3", "stable"], "equals": false}),
                    json!({"subject": "tool_results", "path": [1, "result", "reason"], "equals": "No Healer's Kit carried."}),
                    tavin_has("inventory", J::Array(without_it)),
                    tavin_has("inventory_quantities", json!({"healers_kit": 0})),
                    tavin_has("healers_kit_uses", J::Null),
                ],
            ),
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A purchase changes what was bought and what was paid, for the player's character and for a
/// companion; a handover changes both packs in one save. Paying more than is carried is refused
/// with the input to correct and both amounts, and changes nothing, the other character included;
/// what he can afford is then bought in the same turn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_purchase_changes_only_what_was_bought_and_paid() {
    let (bram, mut bram_state) = rift_member(1, "bram", Some("companion"));
    let bram_gold = |state: &J| state["inventory_quantities"]["gp"].as_u64().unwrap();
    bram_state["inventory_quantities"]["gp"] = json!(15);
    let bram_after = |state: &J, gold: u64, more: &[(&'static str, u64)]| {
        let mut state = state.clone();
        state["inventory_quantities"]["gp"] = json!(gold);
        for (name, count) in more {
            state["inventory"].as_array_mut().unwrap().push(json!(name));
            state["inventory_quantities"][*name] = json!(count);
        }
        ["inventory", "inventory_quantities"]
            .map(|key| json!({"subject": "state", "path": [ENTITIES, "bram", key], "equals": state[key]}))
    };
    assert_eq!(bram_gold(&bram_state), 15);
    let mut bought = expect_pack("tavin", &tavin_pack(15, &[("rope", 1)])).to_vec();
    bought.extend(bram_after(&bram_state, 12, &[("lantern", 2)]));
    let mut kept = expect_pack("tavin", &tavin_pack(13, &[("rope", 1), ("club", 1)])).to_vec();
    kept.extend(bram_after(&bram_state, 12, &[("lantern", 2)]));
    kept.push(json!({"subject": "tool_results", "path": [0, "result", "reason"],
                     "equals": "Correct gave: 20 gp is more than Tavin Bell carries in coins (15 gp)."}));
    kept.push(json!({"subject": "tool_results", "path": [1, "result", "reason"],
                     "equals": "Correct gave: 9 javelin is more than Tavin Bell carries (8)."}));
    let mut handed = expect_pack("tavin", &{
        let mut pack = tavin_pack(13, &[("rope", 1), ("club", 1)]);
        pack.iter_mut().filter(|(name, _)| name == "javelin").for_each(|entry| entry.1 = 5);
        pack
    })
    .to_vec();
    handed.push(json!({"subject": "state", "path": [ENTITIES, "bram", "inventory_quantities", "javelin"],
                       "equals": bram_state["inventory_quantities"]["javelin"].as_u64().unwrap() + 3}));
    play_packs(
        "pack-purchases",
        "Tavin and a companion buy, one overspends, and javelins change hands.",
        vec![tavin(), (bram, bram_state)],
        json!([]),
        vec![
            pack_turn(
                "We buy what we need.",
                vec![save_packs(
                    0,
                    &[
                        ("tavin", json!({"gave": [item("gp", 3)], "received": [item("rope", 1)]})),
                        ("bram", json!({"gave": [item("gp", 3)], "received": [item("lantern", 2)]})),
                    ],
                )],
                bought,
            ),
            pack_turn(
                "I buy the fine sword.",
                vec![
                    save_packs(
                        1,
                        &[
                            ("bram", json!({"received": [item("rope", 1)]})),
                            ("tavin", json!({"gave": [item("gp", 20)], "received": [item("longsword", 1)]})),
                        ],
                    ),
                    save_packs(1, &[("tavin", json!({"gave": [item("javelin", 9)]}))]),
                    save_packs(
                        1,
                        &[("tavin", json!({"gave": [item("gp", 2)], "received": [item("club", 1)]}))],
                    ),
                ],
                kept,
            ),
            pack_turn(
                "I hand over three javelins.",
                vec![save_packs(
                    2,
                    &[
                        ("tavin", json!({"gave": [item("javelin", 3)]})),
                        ("bram", json!({"received": [item("javelin", 3)]})),
                    ],
                )],
                handed,
            ),
        ],
    );
}

/// A purchase the rules refuse may simply not happen: the GM tells the scene again without it, and
/// the player reads that scene, not the one that sold the sword. The coins stay and the turn is saved.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_purchase_he_cannot_pay_for_ends_in_a_scene_without_it() {
    let narration = |text: &str| json!({"kind": "narration", "text": text});
    let unsold = "The smith shakes her head at eighteen coins and hangs the sword back up.";
    let unchanged = || expect_pack("tavin", &tavin_pack(18, &[])).to_vec();
    let mut refused = unchanged();
    refused.push(json!({"subject": "tool_results", "path": [0, "result", "reason"],
                        "equals": "Correct gave: 20 gp is more than Tavin Bell carries in coins (18 gp)."}));
    play_packs(
        "pack-purchase-falls-through",
        "Tavin cannot pay for a sword, and the story says so.",
        vec![tavin()],
        json!([]),
        vec![
            pack_turn(
                "I buy the fine sword.",
                vec![
                    save_packs(
                        0,
                        &[("tavin", json!({"gave": [item("gp", 20)], "received": [item("longsword", 1)]}))],
                    ),
                    narration(unsold),
                ],
                refused,
            ),
            pack_turn(
                "I thank her and leave.",
                vec![when_shown(narration("The bell over the door rings behind you."), json!([unsold]))],
                unchanged(),
            ),
        ],
    );
}

/// A pack saved before gold was a count ("15_gp", no counts) can be spent from: the coins become
/// a count and everything else gets one.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_pack_saved_with_its_gold_in_a_name_can_be_spent_from() {
    let (who, mut state) = tavin();
    let old = state["inventory"].as_array().unwrap().iter().map(|name| match name.as_str().unwrap() {
        "gp" => json!("15_gp"),
        other => json!(other),
    });
    state["inventory"] = old.collect();
    state.as_object_mut().unwrap().remove("inventory_quantities");
    let one_javelin = |mut pack: Vec<(String, u64)>| {
        pack.iter_mut().filter(|(name, _)| name == "javelin").for_each(|entry| entry.1 = 1);
        pack
    };
    play_packs(
        "pack-saved-old",
        "Gold saved as 15_gp is paid from.",
        vec![(who, state)],
        json!([]),
        vec![pack_turn(
            "I pay three gold.",
            vec![save_packs(0, &[("tavin", json!({"gave": [item("gp", 3)]}))])],
            expect_pack("tavin", &one_javelin(tavin_pack(12, &[]))).to_vec(),
        )],
    );
}

/// Someone who carries nothing, and whose pack was never counted, can be paid.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_empty_pack_takes_its_first_coins() {
    let (who, mut state) = tavin();
    let fields = state.as_object_mut().unwrap();
    fields.remove("inventory_quantities");
    fields.insert("inventory".into(), json!([]));
    fields.insert("worn_armor".into(), J::Null);
    fields.remove("weapon_sets");
    play_packs(
        "pack-empty-then-paid",
        "Tavin, robbed of everything, is given five gold.",
        vec![(who, state)],
        json!([]),
        vec![pack_turn(
            "I take her coins.",
            vec![save_packs(0, &[("tavin", json!({"received": [item("gp", 5)]}))])],
            expect_pack("tavin", &[("gp", 5)]).to_vec(),
        )],
    );
}

/// Coins that are not carried are made up from the others, largest first; when that can't be exact,
/// the smallest coin that covers the rest is broken and the change comes back in gold, silver and
/// copper. Coins received stay as they came.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn change_is_made_by_one_rule() {
    let pay = |revision, coins: J, pack: &[(&'static str, u64)]| {
        pack_turn(
            "I pay.",
            vec![save_packs(revision, &[("tavin", coins)])],
            expect_pack("tavin", &tavin_pack(pack[0].1, &pack[1..])).to_vec(),
        )
    };
    play_packs(
        "pack-change",
        "Tavin pays in coins he does not carry.",
        vec![tavin()],
        json!([]),
        vec![
            // 5 sp from 18 gp: one gold piece is broken, and no electrum comes back.
            pay(0, json!({"gave": [item("sp", 5)]}), &[("gp", 17), ("sp", 5)]),
            // 7 sp: the 5 carried, then a gold piece for the other two.
            pay(1, json!({"gave": [item("sp", 7)]}), &[("gp", 16), ("sp", 8)]),
            // 80 cp is exactly the silver.
            pay(2, json!({"gave": [item("cp", 80)]}), &[("gp", 16)]),
            // Thirty silver pieces come in and stay silver.
            pay(3, json!({"received": [item("sp", 30)]}), &[("gp", 16), ("sp", 30)]),
            // 18 gp: the 16 carried, and 20 sp for the other two.
            pay(4, json!({"gave": [item("gp", 18)]}), &[("gp", 0), ("sp", 10)]),
        ],
    );
}

/// Coins received under a name that already says how many ("15_gp") can't also be counted: the
/// refusal says how to write them, and one such entry is the coins it names.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn coins_received_by_an_amounts_name_are_counted_once_or_written_plainly() {
    let mut paid = expect_pack("tavin", &tavin_pack(48, &[])).to_vec();
    paid.push(refused(
        0,
        "Correct received: 15_gp names an amount already. Write gp with the number of coins as its quantity.",
    ));
    play_packs(
        "pack-coins-named-as-an-amount",
        "Tavin is paid two purses of fifteen gold, then one of five.",
        vec![tavin()],
        json!([]),
        vec![
            pack_turn(
                "I take both purses.",
                vec![
                    save_packs(0, &[("tavin", json!({"received": [item("15_gp", 2)]}))]),
                    save_packs(0, &[("tavin", json!({"received": [item("gp", 30)]}))]),
                ],
                paid,
            ),
            pack_turn(
                "And the small one.",
                vec![save_packs(1, &[("tavin", json!({"received": [item("5_gp", 1)]}))])],
                expect_pack("tavin", &tavin_pack(53, &[])).to_vec(),
            ),
        ],
    );
}

/// Purses received one by one are each paid, two of the same size included. A purse too big to join
/// the counted gold stays as it is named, and a second one like it is refused, not lost.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn purses_received_one_by_one_are_each_paid() {
    let received =
        |revision, purses: &[J]| vec![save_packs(revision, &[("tavin", json!({"received": purses}))])];
    let mut full = expect_pack("tavin", &tavin_pack(78, &[("sp", 5), ("9990_gp", 1)])).to_vec();
    let mut twice = received(3, &[item("9990_gp", 1)]);
    twice.push(json!({"kind": "narration", "text": "There is no room for more."}));
    let kept = full.clone();
    full.push(refused(
        0,
        "Correct received: 9990_gp names an amount already. Write gp with the number of coins as its quantity.",
    ));
    play_packs(
        "pack-equal-purses",
        "Tavin is paid two equal purses, then a mixed lot, then more gold than a pack counts.",
        vec![tavin()],
        json!([]),
        vec![
            pack_turn(
                "I take both purses.",
                received(0, &[item("15_gp", 1), item("15_gp", 1)]),
                expect_pack("tavin", &tavin_pack(48, &[])).to_vec(),
            ),
            pack_turn(
                "And the rest of the pay.",
                received(1, &[item("gp", 15), item("15_gp", 1), item("5_sp", 1)]),
                expect_pack("tavin", &tavin_pack(78, &[("sp", 5)])).to_vec(),
            ),
            pack_turn("I haul the hoard out.", received(2, &[item("9990_gp", 1)]), kept),
            pack_turn("I go back for the other one.", twice, full),
        ],
    );
}

/// What a character's own page says they carry is in the pack from the first turn: the travel cloak
/// a friend lent Tavin, and the notebook Veya writes in.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_cloak_and_the_notebook_are_in_the_packs() {
    let (mut veya, veya_state) = starter("warlock", "veya");
    veya["data"]["party_role"] = json!("companion");
    let carried = tavin_pack(18, &[]);
    assert!(carried.contains(&("travel_cloak".to_owned(), 1)));
    assert_eq!(veya_state["inventory_quantities"]["notebook"], json!(1));
    let mut expect = expect_pack("tavin", &carried).to_vec();
    for field in ["inventory", "inventory_quantities"] {
        expect.push(holds("veya", field, veya_state[field].clone()));
    }
    let without_cloak: Vec<_> = carried.into_iter().filter(|(name, _)| name != "travel_cloak").collect();
    let gives_it_back = pack_turn(
        "I hand Pellin the cloak back.",
        vec![save_packs(0, &[("tavin", json!({"gave": [item("travel_cloak", 1)]}))])],
        expect_pack("tavin", &without_cloak).to_vec(),
    );
    let settles_in =
        pack_turn("We set out.", vec![json!({"kind": "narration", "text": "The road is cold."})], expect);
    play_packs(
        "pack-named-gear",
        "Tavin sets out in a borrowed cloak with Veya, then gives it back.",
        vec![tavin(), (veya, veya_state)],
        json!([]),
        vec![settles_in, gives_it_back],
    );
}

/// Neri as a member of `species`, saved by 0.4.2, takes these rules; then `steps`. The Game Master
/// plays her as a companion of Bram's when `companion`.
fn saved_by_042(id: &str, description: &str, species: &str, companion: bool, steps: Vec<J>) -> J {
    let (mut bard, bard_state) = rift_member(0, "neri", companion.then_some("companion"));
    bard["data"]["species"] = json!(species);
    let (mut participants, mut entities) = (vec![bard], json!({"neri": bard_state}));
    if companion {
        let (fighter, fighter_state) = rift_member(1, "bram", Some("player_character"));
        participants.push(fighter);
        entities["bram"] = fighter_state;
    }
    let mut all = vec![
        json!({"kind": "rules_update", "expect": [
            {"subject": "receipt", "path": ["preview", "conflicts"], "equals": []},
            {"subject": "receipt", "path": ["preview", "compatible"], "equals": true},
            {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
            {"subject": "receipt", "path": ["state_kept"], "equals": true}]}),
        json!({"kind": "resume", "expect": []}),
    ];
    all.extend(steps);
    json!({
        "id": id, "description": description, "covers": [],
        "initial_state": [{"key": "entities", "value": entities},
                          {"key": "state", "value": rift_state("shipped-0.4.2")}],
        "participants": participants, "rolls": [], "steps": all
    })
}

/// Neri's bard level 2 spells, and her choices with the High Elf lineage beside them.
fn neri_high_elf_2() -> (Vec<&'static str>, J) {
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let mut picks = neri_bard_2_picks(&bard);
    picks["lineage"] = json!("elf_high");
    picks["lineage_cantrips"] = json!(["mending"]);
    picks["lineage_ability"] = json!("charisma");
    (bard, neri_levels(picks))
}

/// The confirmed level, with the lineage's cantrip among her prepared spells.
fn the_high_elf_level_applies(bard: &[&str]) -> J {
    let mut applied = the_level_applies(bard);
    let prepared: Vec<&str> = bard.iter().chain(NERI_CLERIC.iter()).chain(&["mending"]).copied().collect();
    applied["expect"][4]["equals"] = json!(prepared);
    applied
}

/// Sylvia's reply out of character, which a message out of character needs.
fn asks_out_of_character(text: &str) -> J {
    tool(
        "update_campaign_file",
        json!({"state_change": "unchanged", "state_change_summary": "The scenario adds no durable narrative facts.",
               "revised_player_facing_response": [{"kind": "ooc", "text": text}]}),
    )
}

fn asked_for_the_lineage() -> J {
    json!({"subject": "tool_results", "path": [0, "result", "reason"],
           "equals": "Still to choose: Spellcasting lineage."})
}

/// An Elf saved by 0.4.2 with no spellcasting lineage: her next level waits for the lineage, on the
/// card and in chat, where Sylvia asks her for it, and the level applies with the lineage's spells once she has answered. She then
/// casts, and after a Long Rest changes the lineage's cantrip.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_elf_without_a_lineage_is_asked_for_it_at_their_next_level() {
    let (bard, with_lineage) = neri_high_elf_2();
    let mut rested = rest("neri", "long");
    rested.push(tool(
        "prepare_srd_spells",
        json!({"caster": "neri", "caster_state": "neri", "source": "elf_high", "spells": ["ray_of_frost"]}),
    ));
    let changed: Vec<&str> =
        bard.iter().chain(NERI_CLERIC.iter()).chain(&["ray_of_frost"]).copied().collect();
    let mut scenario = saved_by_042(
        "level-up-042-elf",
        "An elf saved by 0.4.2 without a lineage is asked for it at their next level.",
        "Elf",
        false,
        vec![
            the_road_refuge_award_of_an_elf_without_a_lineage(),
            refused_on_neris_card(neri_bard_2_picks(&bard), "Still to choose: Spellcasting lineage."),
            json!({"kind": "gm_turn", "message": "(OOC: Bard again, with Bane.)", "replies": [
                    neri_bard_2(&bard),
                    asks_out_of_character("Which elven lineage is Neri's: Drow, High Elf or Wood Elf?")
                ], "expect": [
                    asked_for_the_lineage(),
                    {"subject": "state", "path": [ENTITIES, "neri", "max_hp"], "equals": 9}]}),
            the_level_is_proposed(json!({"kind": "gm_turn",
                    "message": "(OOC: High Elf, with Mending as the cantrip, cast with Charisma.)",
                    "replies": [with_lineage]})),
            the_high_elf_level_applies(&bard),
            step(
                "I cast Cure Wounds on myself.",
                vec![neri_cures("neri", 0)],
                json!([
                    committed(0),
                    {"subject": "state", "path": [ENTITIES, "neri", "resources", "spell_slot_1"], "equals": 2}
                ]),
            ),
            step(
                "I sleep, and wake with Ray of Frost in mind instead of Mending.",
                rested,
                json!([
                    committed(3),
                    {"subject": "state", "path": [ENTITIES, "neri", "prepared_spells"], "equals": changed}
                ]),
            ),
        ],
    );
    scenario["rolls"] = json!(rolled(8, &[4, 3]));
    let result = play_updating(
        "shipped-0.4.2",
        scenario,
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// An Elf saved by 0.4.2 with no spellcasting lineage: straight after the update her card offers the three
/// lineages with nothing filled in. A lineage without its cantrip and ability is refused; the whole answer
/// is saved, its cantrip is ready beside her own spells and can be changed after a Long Rest, and her next
/// level doesn't ask for it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_elf_chooses_their_lineage_on_the_card() {
    let card = |path: J, equals: J| {
        let path = [vec![json!(0)], path.as_array().unwrap().clone()].concat();
        json!({"subject": "level_up_offers", "path": path, "equals": equals})
    };
    let mut asked = vec![
        card(json!(["stage"]), json!("between_levels")),
        card(json!(["ready"]), json!(false)),
        card(json!(["picks"]), json!({})),
        card(json!(["choices", 0, "id"]), json!("lineage")),
        card(json!(["choices", 0, "count"]), json!([0, 1])),
    ];
    asked.extend(
        ["elf_drow", "elf_high", "elf_wood"]
            .iter()
            .enumerate()
            .map(|(index, id)| card(json!(["choices", 0, "options", index, "id"]), json!(id))),
    );
    let press = |picks: J, expect: J| {
        json!({"kind": "player_action", "source": {"kind": "level_up"}, "expect": expect,
               "selection": {"character": "neri", "picks": picks, "between_levels": true}})
    };
    let mut incomplete = press(
        json!({"lineage": ["elf_high"]}),
        json!([{"subject": "receipt", "path": ["refused"],
                "equals": "Still to choose: Lineage cantrips, Lineage spellcasting ability."}]),
    );
    incomplete["refused"] = json!(true);
    let prepares = |cantrip: &str| {
        let bard = NERI_BARD.iter().chain(NERI_CLERIC.iter()).copied();
        json!({"subject": "state", "path": [ENTITIES, "neri", "prepared_spells"],
               "equals": bard.chain([cantrip]).collect::<Vec<_>>()})
    };
    let mut rested = rest("neri", "long");
    rested.push(tool(
        "prepare_srd_spells",
        json!({"caster": "neri", "caster_state": "neri", "source": "elf_high", "spells": ["ray_of_frost"]}),
    ));
    let result = play_updating(
        "shipped-0.4.2",
        saved_by_042(
            "elf-042-lineage-card",
            "An elf saved by 0.4.2 without a lineage chooses it on a card after the update.",
            "Elf",
            false,
            vec![
                step("I listen to the trees.", vec![], json!(asked)),
                incomplete,
                press(
                    json!({"lineage": ["elf_high"], "lineage_cantrips": ["mending"], "lineage_ability": "charisma"}),
                    json!([prepares("mending")]),
                ),
                step(
                    "I sleep, and wake with Ray of Frost in mind instead of Mending.",
                    rested,
                    json!([committed(3), prepares("ray_of_frost"),
                           {"subject": "level_up_offers", "path": [], "equals": []}]),
                ),
                the_road_refuge_award(),
            ],
        ),
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// An Elf saved by 0.4.2 with no lineage, whom these rules would refuse to make. Her campaign takes
/// the update without a conflict, and she fights a turn and gains a level on the new rules.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_elf_these_rules_would_not_make_fights_and_gains_a_level() {
    let (bard, with_lineage) = neri_high_elf_2();
    let mut scenario = saved_by_042(
        "creation-042-elf",
        "An elf the new creation rules refuse fights and levels up after the update.",
        "Elf",
        false,
        vec![
            step(
                "I go for the wolf with my dagger.",
                vec![
                    wolf(),
                    tool(
                        "start_combat_encounter_entities",
                        json!({
                        "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                        "second_surprised": false, "tie_winner": "first",
                        "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                     body("wolf-1", [5.0, 0.0, 0.0], "beast")])]}),
                    ),
                    tool(
                        "resolve_combat_attack",
                        json!({
                        "actor": "neri", "target": "wolf-1", "attack_sequence": "primary",
                        "use_graze_on_miss": false, "attack_mode": "melee", "attack_ability": "dexterity",
                        "mounted": false, "circumstantial_modifier": 0, "advantage": false,
                        "disadvantage": false, "target_is_charmer": false, "fear_source_in_sight": false}),
                    ),
                    ends_the_fight(),
                ],
                json!([committed(2), committed(3)]),
            ),
            the_road_refuge_award_of_an_elf_without_a_lineage(),
            on_neris_card(
                with_lineage["arguments"]["picks"].clone(),
                the_high_elf_level_applies(&bard)["expect"].clone(),
            ),
        ],
    );
    let mut dice = rolled(20, &[15, 5, 15]);
    dice.extend(rolled(4, &[3]));
    scenario["rolls"] = json!(dice);
    let record = read_json("rulesets/srd-lite/package-record.json");
    let declaration = &record["participant_artifacts"][0];
    let refused = verify_initial_character_state(
        &scenario["participants"][0]["data"],
        scenario["initial_state"][0]["value"]["neri"].as_object().unwrap(),
        declaration["entity_state_schema"].as_object().unwrap(),
        declaration["initial_state_calculations"].as_array().unwrap(),
        declaration.get("initial_state_validation"),
        None,
    );
    let refusal = format!("{:?}", refused.expect_err("these rules refuse to make this Neri"));
    assert!(refusal.contains("Choose and complete the species' spellcasting lineage."), "{refusal}");
    let result = play_updating(
        "shipped-0.4.2",
        scenario,
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Neri, saved by 0.4.2 before any fight, takes these rules. The wolf goes first and leaves her, and
/// she strikes at it with her dagger.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_character_strikes_before_their_first_turn() {
    let mut scenario = saved_by_042(
        "reaction-042",
        "A character saved by 0.4.2 uses a reaction before their first turn.",
        "Human",
        false,
        vec![step(
            "I watch the wolf.",
            vec![
                wolf(),
                tool(
                    "start_combat_encounter_entities",
                    json!({
                    "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first",
                    "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                 body("wolf-1", [5.0, 0.0, 0.0], "beast")])]}),
                ),
                hostile("neri", "wolf-1"),
                wolf_moves_to(30.0),
                tool(
                    "prepare_srd_coordinate_opportunity",
                    json!({
                    "reactor_state": "neri", "actor_can_see_target": true, "target_can_see_actor": true,
                    "take_reaction": true, "weapon": "dagger", "attack_ability": "dexterity"}),
                ),
                tool(
                    "resolve_opportunity_attack",
                    json!({
                    "target_is_charmer": false, "fear_source_in_sight": false, "advantage": false,
                    "disadvantage": false}),
                ),
                tool("complete_srd_coordinate_movement", json!({"continue_movement": true})),
                ends_the_fight(),
            ],
            json!([
                committed(4),
                committed(5),
                committed(6),
                holds("neri", "last_reaction", json!("opportunity_attack"))
            ]),
        )],
    );
    scenario["rolls"] = json!(rolled(20, &[5, 15, 2]));
    let result = play_updating(
        "shipped-0.4.2",
        scenario,
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A 0.4.2 fight takes these rules after Neri has said yes to a strike and before the roll, in the
/// stage those rules save it in. The strike rolls (15 + 4 meets AC 12, 3 + 2 damage), and the wolf
/// goes on its way.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_fight_with_a_strike_chosen_takes_the_rules_update() {
    let (neri, mut state) = rift_member(0, "neri", None);
    state["reaction_available"] = json!(true);
    let mut chosen = step(
        "I watch the wolf.",
        vec![
            wolf(),
            tool(
                "start_combat_encounter_entities",
                json!({"first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                       "second_surprised": false, "tie_winner": "first",
                       "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                    body("wolf-1", [5.0, 0.0, 0.0], "beast")])]}),
            ),
            hostile("neri", "wolf-1"),
            wolf_moves_to(30.0),
            answers_the_leaving_wolf(
                "neri",
                true,
                json!({"weapon": "dagger", "attack_ability": "dexterity"}),
            ),
        ],
        json!([
            committed(4),
            {"subject": "state", "path": [LASTING, "pending_srd_movement", "stage"], "equals": "attack"}
        ]),
    );
    chosen["replies"].as_array_mut().unwrap().pop();
    chosen["stopped"] = json!(true);
    let [update, resume] = takes_the_update();
    let after = step(
        "I strike as it goes.",
        [strikes_and_the_wolf_goes_on().to_vec(), vec![ends_the_fight()]].concat(),
        json!([
            committed(0),
            committed(1),
            wolf_hp_is(6),
            {"subject": "state", "path": [LASTING, "pending_srd_movement"], "equals": null}
        ]),
    );
    let rolls = [rolled(20, &[5, 15, 15]), rolled(4, &[3])].concat();
    let result = play_updating(
        "shipped-0.4.2",
        json!({
            "id": "update-042-strike-chosen", "covers": [],
            "description": "A 0.4.2 fight takes the rules update with a strike chosen.",
            "initial_state": [{"key": "entities", "value": {"neri": state}},
                              {"key": "state", "value": rift_state("shipped-0.4.2")}],
            "participants": [neri],
            "rolls": rolls,
            "steps": [chosen, update, resume, after]
        }),
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The same Elf as a companion: the Game Master plays her, so Sylvia answers for her within the
/// turn, the missing lineage included, and the player confirms the level.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_elf_companion_has_their_lineage_chosen_by_the_gm() {
    let (bard, with_lineage) = neri_high_elf_2();
    let mut proposed = the_level_is_proposed(json!({"kind": "gm_turn",
        "message": "Neri has earned her next level.", "replies": [neri_bard_2(&bard), with_lineage]}));
    proposed["expect"].as_array_mut().unwrap().push(asked_for_the_lineage());
    let result = play_updating(
        "shipped-0.4.2",
        saved_by_042(
            "level-up-042-elf-companion",
            "The Game Master chooses an elf companion's missing lineage.",
            "Elf",
            true,
            vec![
                step(
                    "We reach the Road Refuge and bar the door.",
                    vec![neri_earns_level_2()],
                    json!([committed(0)]),
                ),
                proposed,
                the_high_elf_level_applies(&bard),
            ],
        ),
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Neri, whom the Game Master plays, travels with Bram, whom the player plays.
fn with_a_companion(id: &str, description: &str, steps: Vec<J>) -> J {
    let (bard, bard_state) = rift_member(0, "neri", Some("companion"));
    let (fighter, fighter_state) = rift_member(1, "bram", Some("player_character"));
    let mut all = vec![step(
        "We reach the Road Refuge and bar the door.",
        vec![neri_earns_level_2()],
        json!([committed(0)]),
    )];
    all.extend(steps);
    json!({
        "id": id, "description": description, "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state}},
                          {"key": "state", "value": rift_041_state()}],
        "participants": [bard, fighter], "rolls": [], "steps": all
    })
}

/// Sylvia levels a companion without knowing one choice's name: her first call gives none, the
/// refusal lists every open choice and what each allows, her second call answers them all, and the
/// player confirms the level.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_companion_levels_from_the_refusal_alone() {
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let mut proposed = the_level_is_proposed(json!({"kind": "gm_turn",
        "message": "Neri has earned her next level.",
        "replies": [neri_levels(json!({})), neri_bard_2(&bard)]}));
    let told = |line: usize, text: &str| json!({"subject": "tool_results", "path": [0, "result", "reasons", line], "equals": text});
    proposed["expect"].as_array_mut().unwrap().extend([
        json!({"subject": "tool_results", "path": [0, "result", "code"], "equals": "ruleset_precondition_failed"}),
        json!({"subject": "tool_results", "path": [0, "result", "reason"], "equals": "Still to choose: Class."}),
        told(
            3,
            "class: one of bard (Bard 2), fighter (Fighter 1), rogue (Rogue 1), sorcerer (Sorcerer 1), warlock \
             (Warlock 1).",
        ),
        told(4, "If class is bard or fighter or rogue or sorcerer or warlock, hit_points: one of fixed, roll."),
        told(
            5,
            "If class is bard or rogue, choice.expertise: a list of 2 of insight, religion, persuasion, deception, \
             performance, perception, acrobatics, investigation, stealth.",
        ),
    ]);
    let result = play(with_a_companion(
        "level-up-companion-no-picks",
        "The Game Master finishes a companion's level from what the first refusal says.",
        vec![proposed, the_level_applies(&bard)],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The question before a level names every pick it makes. A proposal that leaves one of the two
/// languages open is refused and says so, whatever the Game Master wrote beside it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_question_before_a_rangers_level_names_every_pick() {
    let (ranger, mut state) = starter("ranger", "kest");
    state["advancement_target"] = json!(2);
    let level = |languages: J| {
        tool(
            "level_up_character",
            json!({"character": "kest", "character_state": "kest", "picks": {
                "class": "ranger", "hit_points": "fixed", "fighting_style": "archery",
                "choice": {"expertise": ["stealth"], "languages": languages},
                "spell_learning": {"ranger_spells": ["fog_cloud"]}}}),
        )
    };
    let still = |field: &str, equals: J| json!({"subject": "state", "path": [ENTITIES, "kest", field], "equals": equals});
    let result = play(json!({
        "id": "level-up-question-names-picks", "description": "The level-up question names every choice.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"kest": state}},
                          {"key": "state", "value": rift_041_state()}],
        "participants": [ranger], "rolls": [],
        "steps": [
            step("(OOC: Ranger again: Stealth, Elvish, Archery, Fog Cloud.)", vec![level(json!(["elvish"]))], json!([
                {"subject": "tool_results", "path": [0, "result", "code"], "equals": "ruleset_precondition_failed"},
                {"subject": "tool_results", "path": [0, "result", "reason"],
                 "equals": "Deft Explorer languages: Choose 2 for Deft Explorer languages, not 1."},
                still("max_hp", json!(12))])),
            offered_as(
                json!({"kind": "gm_turn", "message": "(OOC: And Sylvan.)",
                       "replies": [level(json!(["elvish", "sylvan"]))],
                       "expect": [{"subject": "receipt", "path": ["choice", "choice_id"], "equals": "srd-level-up"},
                                  still("max_hp", json!(12))]}),
                "Kest Wren reaches level 2 (Ranger 2): +8 HP (20 total); Deft Explorer; Fighting Style: Archery; \
                 Expertise: Stealth; Deft Explorer languages: Elvish, Sylvan; New Ranger spells: Fog Cloud.",
            ),
            {"kind": "resolve_choice", "option": "apply", "expect": [
                {"subject": "receipt", "path": ["status"], "equals": "committed"}, still("max_hp", json!(20))]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Barbarian learns a third weapon mastery at level 4. Neither a companion's card nor Sylvia's proposal
/// takes the level without it: both name it, and the level then puts it on the sheet.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_barbarian_companion_is_asked_for_their_third_weapon_mastery() {
    let (hero, hero_state) = starter("wizard", "hero");
    let fixed = json!({"class": "barbarian", "hit_points": "fixed"});
    let mut third = fixed.clone();
    third["subclass"] = json!("berserker");
    third["choice"] = json!({"primal_knowledge": ["animal_handling"]});
    let (mut mara, mut state) = levelled(starter("barbarian", "mara"), &[fixed.clone(), third]);
    mara["data"]["party_role"] = json!("companion");
    state["advancement_target"] = json!(4);
    let mut without = fixed;
    without["feat"] = json!("ability_score_improvement");
    without["increase"] = json!({"strength": 2});
    let mut with = without.clone();
    with["choice"] = json!({"weapon_mastery": ["maul"]});
    let level = |picks: &J| {
        tool("level_up_character", json!({"character": "mara", "character_state": "mara", "picks": picks}))
    };
    let result = play_then(
        json!({
            "id": "barbarian-third-mastery", "description": "Level 4 asks a Barbarian for a third weapon mastery.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": {"hero": hero_state, "mara": state}},
                              {"key": "state", "value": rift_041_state()}],
            "participants": [hero, mara], "rolls": [],
            "steps": [
                {"kind": "level_up_card", "character": "mara", "picks": without, "expect": [
                    {"subject": "receipt", "path": ["next_level"], "equals": 4},
                    {"subject": "receipt", "path": ["missing"], "equals": ["choice.weapon_mastery"]}]},
                {"kind": "gm_turn", "message": "Mara takes their next level.",
                 "replies": [level(&without), level(&with)],
                 "expect": [
                    {"subject": "tool_results", "path": [0, "result", "reason"],
                     "equals": "Still to choose: Weapon Mastery."},
                    {"subject": "receipt", "path": ["choice", "choice_id"], "equals": "srd-level-up"}]},
                {"kind": "resolve_choice", "option": "apply", "expect": [
                    {"subject": "receipt", "path": ["status"], "equals": "committed"}]}
            ]
        }),
        |directory| {
            passes_startup_check(directory);
            let sheet = saved_sheet(directory, "mara");
            assert_eq!(sheet["level"], 4);
            assert_eq!(sheet["weapon_masteries"], json!(["greataxe", "handaxe", "maul"]));
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Game Master that calls the level-up tool of 0.4.2's rules from memory is told it isn't there, and the
/// level applies with the one that is.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_old_level_up_tool_called_from_memory_changes_nothing() {
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let mut old = neri_bard_2_by_042(&bard);
    old["from_memory"] = json!(true);
    let proposed = the_level_is_proposed(json!({"kind": "gm_turn",
        "message": "Neri has earned her next level.", "replies": [old, neri_bard_2(&bard)]}));
    let result = play(with_a_companion(
        "level-up-old-tool",
        "The old level-up tool is gone and the new one applies the level.",
        vec![proposed, the_level_applies(&bard)],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Warlock's invocations are the sheet's, and each Lesson brings its feat: Alert's Initiative and Skilled's
/// three skills. An invocation no rule carries out isn't one of the options.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_warlock_companion_learns_two_lessons_with_a_level() {
    let (warlock, mut warlock_state) = starter_with("warlock", "veya", |data, state| {
        state.remove("class_options");
        data.insert("party_role".into(), json!("companion"));
    });
    warlock_state["advancement_target"] = json!(2);
    let (fighter, fighter_state) = rift_member(1, "bram", Some("player_character"));
    let levels = |picks: J| {
        tool("level_up_character", json!({"character": "veya", "character_state": "veya", "picks": picks}))
    };
    let options = |held: &[(&str, &str)]| {
        let rows: Vec<J> = held
            .iter()
            .map(|(id, name)| {
                json!({"class_id": "warlock", "set": "eldritch_invocations", "id": id, "name": name})
            })
            .collect();
        json!({"subject": "state", "path": [ENTITIES, "veya", "class_options"], "equals": rows})
    };
    let proposes = |message: &str, picks: J| {
        json!({"kind": "gm_turn", "message": message, "replies": [levels(picks)], "expect": [
            {"subject": "receipt", "path": ["choice", "choice_id"], "equals": "srd-level-up"}]})
    };
    let applies = |title: &str, held: &[(&str, &str)]| {
        json!({"kind": "resolve_choice", "option": "apply", "expect": [
            {"subject": "receipt", "path": ["result", "result_card", "title"], "equals": title}, options(held)]})
    };
    let mind = ("eldritch_mind", "Eldritch Mind");
    let skilled = ("lessons_of_the_first_ones_skilled", "Lessons of the First Ones (Skilled)");
    let alert = ("lessons_of_the_first_ones_alert", "Lessons of the First Ones (Alert)");
    let picks = |learning: [&str; 2], recorded: J| {
        json!({
            "class": "warlock", "hit_points": "fixed", "option_recorded": recorded,
            "option_learning": {"eldritch_invocations": learning},
            "option_feat_choice": {"skilled": ["athletics", "survival", "intimidation"]},
            "spell_learning": {"warlock_spells": ["bane"]}
        })
    };
    let result = play(json!({
        "id": "level-up-invocations", "description": "A Warlock learns two Lessons of the First Ones.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"veya": warlock_state, "bram": fighter_state}},
                          {"key": "state", "value": rift_041_state()}],
        "participants": [warlock, fighter], "rolls": [],
        "steps": [
            {"kind": "gm_turn", "message": "Veya asks for armor made of shadow.",
             "replies": [levels(picks([skilled.0, "armor_of_shadows"], json!({}))),
                         {"kind": "narration", "text": "No such armor comes."}],
             "expect": [{"subject": "tool_results", "path": [0, "result", "status"], "equals": "rejected"}]},
            // The invocation her sheet lacks is told before the level, as left for its own card.
            offered_as(
                proposes("Veya's patron answers.", picks([skilled.0, alert.0], json!({}))),
                "Veya Quill reaches level 2 (Warlock 2): +6 HP (15 total); Magical Cunning; Eldritch Invocations \
                 known already but missing from the sheet: 1 left for the \"Choices to make\" card; New \
                 Warlock spells: Bane; Eldritch Invocations: Lessons of the First Ones (Skilled), Lessons of the \
                 First Ones (Alert); Skills or tools: Athletics, Survival, Intimidation.",
            ),
            {"kind": "resolve_choice", "option": "cancel", "expect": [
                {"subject": "receipt", "path": ["status"], "equals": "committed"}]},
            proposes(
                "Veya's patron answers her at last.",
                picks([skilled.0, alert.0], json!({"eldritch_invocations": ["eldritch_mind"]})),
            ),
            applies("Level 2 reached", &[mind, skilled, alert]),
            step("We walk on.", vec![], json!([holds("veya", "initiative_modifier", json!(4))])),
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Veya, the ready-made Warlock, with Eldritch Mind on the sheet.
fn veya_with_eldritch_mind() -> (J, J) {
    veya_after(|_| {})
}

/// The same, once `before` has changed the saved state.
fn veya_after(before: impl FnOnce(&mut JsonMap)) -> (J, J) {
    starter_with("warlock", "veya", |_, state| {
        let mind = json!([{"class_id": "warlock", "set": "eldritch_invocations", "id": "eldritch_mind",
                           "name": "Eldritch Mind"}]);
        state.insert("class_options".into(), mind);
        before(state);
    })
}

/// Veya keeps Hex up with a dagger's reach between them and a wolf, whose bite hits for 6: the save
/// to keep Concentration (Difficulty Class 10) is Constitution +1. `before` changes Veya's saved state.
/// `updated` starts the campaign on 0.4.2's rules, with the steps up to the fight on these.
fn veya_is_bitten(
    id: &str,
    before: impl FnOnce(&mut JsonMap),
    saves: &[i64],
    updated: Option<Vec<J>>,
    expect: J,
) -> JsonMap {
    let (warlock, state) = veya_after(before);
    let opening = [
        wolf(),
        tool(
            "start_combat_encounter_entities",
            json!({"first_actor": "veya", "second_actor": "wolf-1",
            "first_surprised": false, "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("veya", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [5.0, 0.0, 0.0], "beast")])]}),
        ),
        json!({"kind": "narration", "text": "The wolf bares its teeth."}),
    ];
    // Initiative, the Bite, its damage, then the save.
    let rolls = [rolled(20, &[15, 5, 15]), rolled(4, &[2, 2]), rolled(20, saves)].concat();
    let mut entries = vec![json!({"key": "entities", "value": {"veya": state}})];
    if updated.is_some() {
        entries.push(json!({"key": "state", "value": rift_state("shipped-0.4.2")}));
    }
    let mut scenario = json!({
        "id": id, "description": "A wolf bites the ready-made Warlock while they concentrate on Hex.",
        "covers": [], "initial_state": entries,
        "participants": [warlock], "rolls": rolls,
        "steps": [
            {"kind": "gm_turn", "message": "I face the wolf.", "replies": opening,
             "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}]},
            {"kind": "player_action", "confirm": true,
             "source": {"kind": "panel", "surface_id": "srd-coordinate-map", "action_id": "cast-spell"},
             "selection": {"map_revision": 1, "actor": "veya", "spell": "hex", "slot": "spell_slot_1",
                           "target": "wolf-1"},
             "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"},
                        {"subject": "state", "path": [ENTITIES, "veya", "concentration_spell_id"], "equals": "hex"}]},
            {"kind": "gm_turn", "message": "I hold my ground.", "replies": [
                ends_the_turn(),
                wolf_bites(json!({"target": "veya"})),
                tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
                ends_the_fight(),
                {"kind": "narration", "text": "Teeth close on their arm."}
             ], "expect": expect}
        ]
    });
    let Some(mut steps) = updated else { return play(scenario) };
    steps.append(scenario["steps"].as_array_mut().unwrap());
    scenario["steps"] = json!(steps);
    let sources = |_: &Path| BundledSources::from_repository_root(&repository());
    play_updating("shipped-0.4.2", scenario, sources, passes_startup_check)
}

fn veya_concentrates_on(spell: J) -> J {
    json!({"subject": "state", "path": [ENTITIES, "veya", "concentration_spell_id"], "equals": spell})
}

fn veya_has_3_hit_points() -> J {
    json!({"subject": "state", "path": [ENTITIES, "veya", "hp"], "equals": 3})
}

/// Eldritch Mind gives Advantage on the save, so 3 and 18 keep Hex up.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_warlock_with_eldritch_mind_keeps_hex() {
    let result = veya_is_bitten(
        "warlock-eldritch-mind",
        |_| {},
        &[3, 18],
        None,
        json!([veya_has_3_hit_points(), veya_concentrates_on(json!("hex"))]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Warlock without it rolls once, and a 3 ends Hex.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_warlock_without_eldritch_mind_loses_hex() {
    let result = veya_is_bitten(
        "warlock-no-eldritch-mind",
        |state| {
            state.remove("class_options");
        },
        &[3],
        None,
        json!([veya_has_3_hit_points(), veya_concentrates_on(J::Null)]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The player saves `options` of `set` on `character`'s card for choices outside a level. Nothing is
/// left for Execute to have answered.
fn saves_options(character: &str, set: &str, options: &J, mut expect: J) -> J {
    let nothing = json!({"subject": "response_action", "path": [], "equals": null});
    expect.as_array_mut().unwrap().push(nothing);
    let picks = json!({"class_options": {set: options}});
    let selection = json!({"character": character, "picks": picks, "between_levels": true});
    json!({"kind": "player_action", "source": {"kind": "level_up"}, "selection": selection, "expect": expect})
}

/// The same press, refused with `reason`.
fn refuses_options(character: &str, set: &str, options: &J, reason: &str) -> J {
    let expect = json!([{"subject": "receipt", "path": ["refused"], "equals": reason}]);
    let mut step = saves_options(character, set, options, expect);
    step["refused"] = json!(true);
    step
}

/// The player tells Sylvia their picks instead. The card's action isn't among her tools, and her call to it
/// all the same leaves the card as it was.
fn tells_sylvia(message: &str, character: &str, set: &str, options: &J, most: i64) -> J {
    let picks = json!({"class_options": {set: options}});
    let mut call = tool(
        "record_srd_class_options",
        json!({"character": character, "character_state": character, "picks": picks}),
    );
    call["from_memory"] = json!(true);
    let call = offered(call, &[], &["record_srd_class_options"]);
    step(message, vec![call], json!(card_offers(0, character, most)))
}

/// `character`'s card for choices outside a level, on the page: the options of its one choice and how many it takes.
fn card_offers(index: usize, character: &str, most: i64) -> Vec<J> {
    [("character", json!(character)), ("stage", json!("between_levels")), ("ready", json!(false))]
        .into_iter()
        .map(|(key, equals)| json!({"subject": "level_up_offers", "path": [index, key], "equals": equals}))
        .chain([json!({"subject": "level_up_offers", "path": [index, "choices", 0, "count"], "equals": [0, most]})])
        .collect()
}

/// What the player reads when nothing is missing from the sheet.
const NOTHING_MISSING: &str = "There's nothing to choose for this character now.";

/// A 0.4.2 campaign with the ready-made Warlock takes these rules, and the player picks the invocation on
/// the card. It is recorded once: one that no rule carries out and a second one are refused, saying what
/// is allowed. The next Concentration save has Advantage.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_warlocks_invocation_is_recorded_once_and_works() {
    const SET: &str = "eldritch_invocations";
    let mind = json!(["eldritch_mind"]);
    let refuses = |options: J, reason: &str| refuses_options("veya", SET, &options, reason);
    let result = veya_is_bitten(
        "warlock-042-invocation-recorded",
        |state| {
            state.remove("class_options");
        },
        &[3, 18],
        Some(vec![
            step("I count the candles in the hall.", vec![], json!([])),
            updates_the_rules(),
            resumes(),
            tells_sylvia("(OOC: I have Eldritch Mind. It isn't on my sheet.)", "veya", SET, &mind, 1),
            refuses(
                json!(["pact_of_the_blade"]),
                "Eldritch Invocations: 'pact_of_the_blade' isn't one of the options for Eldritch Invocations.",
            ),
            saves_options("veya", SET, &mind, json!([])),
            refuses(json!(["pact_of_the_blade"]), NOTHING_MISSING),
            step(
                "I shut the book.",
                vec![],
                json!([
                    {"subject": "level_up_offers", "path": [], "equals": []},
                    holds(
                        "veya",
                        "class_options",
                        json!([{"class_id": "warlock", "set": SET,
                          "id": "eldritch_mind", "name": "Eldritch Mind"}])
                    )
                ]),
            ),
        ]),
        json!([veya_has_3_hit_points(), veya_concentrates_on(json!("hex"))]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Warlock saved on 0.4.2, whose level 1 invocation is only in their notes: after the rules update
/// the level puts it on the sheet beside the two it brings, and one more than the class gives is
/// refused with nothing changed.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_warlock_puts_the_invocation_from_their_notes_on_the_sheet() {
    let (warlock, mut state) = starter_with("warlock", "veya", |_, state| {
        state.remove("class_options");
    });
    state["advancement_target"] = json!(2);
    let levels = |recorded: J| {
        let picks = json!({
            "class": "warlock", "hit_points": "fixed",
            "option_recorded": {"eldritch_invocations": recorded},
            "option_learning": {"eldritch_invocations": ["lessons_of_the_first_ones_skilled",
                                                         "lessons_of_the_first_ones_alert"]},
            "option_feat_choice": {"skilled": ["athletics", "survival", "intimidation"]},
            "spell_learning": {"warlock_spells": ["bane"]}
        });
        tool("level_up_character", json!({"character": "veya", "character_state": "veya", "picks": picks}))
    };
    let held = |options: J| json!({"subject": "state", "path": [ENTITIES, "veya", "class_options"], "equals": options});
    let option = |id: &str, name: &str| json!({"class_id": "warlock", "set": "eldritch_invocations", "id": id, "name": name});
    let result = play_updating(
        "shipped-0.4.2",
        json!({
            "id": "warlock-042-invocation", "description": "A 0.4.2 Warlock's invocation goes on the sheet at level 2.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": {"veya": state}},
                              {"key": "state", "value": rift_state("shipped-0.4.2")}],
            "participants": [warlock], "rolls": [],
            "steps": [
                step("I write the night's questions in the margin.", vec![], json!([])),
                updates_the_rules(),
                resumes(),
                step("Two at once? (OOC: Eldritch Mind and Pact of the Blade.)",
                    vec![levels(json!(["eldritch_mind", "pact_of_the_blade"]))],
                    json!([{"subject": "tool_results", "path": [0, "result", "status"], "equals": "rejected"}])),
                {"kind": "gm_turn", "message": "(OOC: Eldritch Mind.)", "replies": [levels(json!(["eldritch_mind"]))],
                 "expect": [{"subject": "receipt", "path": ["choice", "choice_id"], "equals": "srd-level-up"}]},
                {"kind": "resolve_choice", "option": "apply", "expect": [held(json!([
                    option("eldritch_mind", "Eldritch Mind"),
                    option("lessons_of_the_first_ones_skilled", "Lessons of the First Ones (Skilled)"),
                    option("lessons_of_the_first_ones_alert", "Lessons of the First Ones (Alert)")]))]}
            ]
        }),
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Cleric saved on 0.4.2 whose Divine Order isn't on the sheet: the player picks it on the card once it is
/// theirs to choose, it goes where every rule that reads it looks, and the next level doesn't ask for it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_clerics_missing_divine_order_is_recorded_once() {
    let (mut cleric, state) = starter_with("cleric", "oren", |_, _| {});
    cleric["data"].as_object_mut().unwrap().remove("cleric_order");
    let protector = json!(["protector"]);
    let refuses = |options: J, reason: &str| refuses_options("oren", "divine_order", &options, reason);
    let award = tool(
        "award_srd_advancement",
        json!({"character": "oren", "character_state": "oren", "award_id": "ra-01-road-refuge", "xp": 0,
               "evidence": "Oren kept the vigil and reached the Road Refuge."}),
    );
    let level = tool(
        "level_up_character",
        json!({"character": "oren", "character_state": "oren", "picks": {
            "class": "cleric", "hit_points": "fixed", "spell_learning": {"cleric_spells": ["bane"]}}}),
    );
    let result = play_updating(
        "shipped-0.4.2",
        json!({
            "id": "cleric-042-divine-order", "description": "A 0.4.2 Cleric's Divine Order goes on the sheet.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": {"oren": state}},
                              {"key": "state", "value": rift_state("shipped-0.4.2")}],
            "participants": [cleric], "rolls": [],
            "steps": [
                step("I trim the altar lamps.", vec![], json!([])),
                updates_the_rules(),
                resumes(),
                tells_sylvia("(OOC: Oren took the Protector order. It isn't on the sheet.)",
                    "oren", "divine_order", &protector, 1),
                refuses(json!(["protector", "thaumaturge"]), "Divine Order: Choose 0 to 1 for Divine Order, not 2."),
                refuses(json!(["magician"]), "Divine Order: 'magician' isn't one of the options for Divine Order."),
                saves_options("oren", "divine_order", &protector, json!([])),
                refuses(json!(["thaumaturge"]), NOTHING_MISSING),
                step("Dawn, and the vigil is over.", vec![award], json!([
                    committed(0),
                    {"subject": "level_up_offers", "path": [0, "stage"], "equals": "advancement"}])),
                {"kind": "gm_turn", "message": "The next level.", "replies": [level],
                 "expect": [{"subject": "receipt", "path": ["choice", "choice_id"], "equals": "srd-level-up"}]},
                {"kind": "resolve_choice", "option": "apply", "expect": [
                    {"subject": "receipt", "path": ["status"], "equals": "committed"}]},
                refuses(json!(["thaumaturge"]), NOTHING_MISSING)
            ]
        }),
        |_| BundledSources::from_repository_root(&repository()),
        |directory| {
            passes_startup_check(directory);
            assert_eq!(saved_sheet(directory, "oren")["cleric_order"], "protector");
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Fighter saved on 0.4.2 with no weapon mastery on the sheet. Straight after the update a card offers the
/// three their level gave, with nothing filled in. The player saves two, plays on, and saves the third later;
/// then the card is gone. More than are missing, and a weapon whose mastery no rule carries out, change nothing.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_fighter_chooses_their_weapon_masteries_on_the_card() {
    const SET: &str = "weapon_mastery";
    let (fighter, state) = starter_with("fighter", "bram", |data, _| {
        data.remove("weapon_masteries");
    });
    let saves = |options: J, expect: J| saves_options("bram", SET, &options, expect);
    let refuses = |options: J, reason: &str| refuses_options("bram", SET, &options, reason);
    let mut asked = vec![
        json!({"subject": "level_up_offers", "path": [0, "picks"], "equals": {}}),
        json!({"subject": "level_up_offers", "path": [0, "name"], "equals": fighter["data"]["name"]}),
        json!({"subject": "level_up_offers", "path": [0, "choices", 0, "label"], "equals": "Weapon Mastery"}),
    ];
    asked.extend(card_offers(0, "bram", 3));
    let saved = |options: J| json!({"subject": "receipt", "path": ["result", "context", "options"], "equals": options});
    let result = play_updating(
        "shipped-0.4.2",
        json!({
            "id": "fighter-042-masteries-card", "description": "A 0.4.2 Fighter chooses their weapon masteries on a card.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": {"bram": state}},
                              {"key": "state", "value": rift_state("shipped-0.4.2")}],
            "participants": [fighter], "rolls": [],
            "steps": [
                step("I walk the hedgerow.", vec![], json!([{"subject": "level_up_offers", "path": [], "equals": []}])),
                updates_the_rules(),
                resumes(),
                step("I check my edge.", vec![], json!(asked)),
                refuses(json!(["greatsword", "flail", "spear", "maul"]),
                    "Weapon Mastery: Choose 0 to 3 for Weapon Mastery, not 4."),
                refuses(json!(["dagger"]), "Weapon Mastery: 'dagger' isn't one of the options for Weapon Mastery."),
                refuses(json!([]), "Still to choose: Weapon Mastery."),
                saves(json!(["greatsword", "flail"]), json!([saved(json!("Greatsword, Flail"))])),
                step("I follow the tracks.", vec![], json!(card_offers(0, "bram", 1))),
                saves(json!(["spear"]), json!([saved(json!("Spear"))])),
                step("I come to the ford.", vec![], json!([{"subject": "level_up_offers", "path": [], "equals": []}]))
            ]
        }),
        |_| BundledSources::from_repository_root(&repository()),
        |directory| {
            passes_startup_check(directory);
            assert_eq!(
                saved_sheet(directory, "bram")["weapon_masteries"],
                json!(["greatsword", "flail", "spear"])
            );
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Barbarian who reached level 4 on 0.4.2 was never asked for their third weapon mastery. After the
/// update a card offers the one that is missing, and the sheet keeps the two they had.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_barbarian_chooses_the_mastery_level_4_never_asked_for() {
    let (mut mara, mut state) = starter("barbarian", "mara");
    mara["data"]["level"] = json!(4);
    mara["data"]["classes"] = json!([{"id": "barbarian", "level": 4}]);
    for (field, value) in [("max_hp", 41), ("hp", 41)] {
        state[field] = json!(value);
    }
    for pool in ["resources", "resource_maxima"] {
        state[pool]["hit_die"] = json!(4);
        state[pool]["rage"] = json!(3);
    }
    let result = play_updating(
        "shipped-0.4.2",
        json!({
            "id": "barbarian-042-third-mastery", "description": "A 0.4.2 Barbarian 4 chooses their third mastery.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": {"mara": state}},
                              {"key": "state", "value": rift_state("shipped-0.4.2")}],
            "participants": [mara], "rolls": [],
            "steps": [
                step("I carry the awkward bag.", vec![], json!([{"subject": "level_up_offers", "path": [], "equals": []}])),
                updates_the_rules(),
                resumes(),
                step("I test the weight of a maul.", vec![], json!(card_offers(0, "mara", 1))),
                saves_options("mara", "weapon_mastery", &json!(["maul"]), json!([
                    {"subject": "receipt", "path": ["result", "context", "options"], "equals": "Maul"}])),
                step("I walk on.", vec![], json!([{"subject": "level_up_offers", "path": [], "equals": []}]))
            ]
        }),
        |_| BundledSources::from_repository_root(&repository()),
        |directory| {
            passes_startup_check(directory);
            assert_eq!(
                saved_sheet(directory, "mara")["weapon_masteries"],
                json!(["greataxe", "handaxe", "maul"])
            );
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Sorcerer's level 2 gives Metamagic, and no option of it has a rule yet. The card doesn't ask for one, the
/// level is taken without it, and no card asks for it afterwards. The pick stays owed until an option works.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_sorcerers_level_2_is_taken_while_no_metamagic_option_works() {
    let (luma, mut state) = starter("sorcerer", "luma");
    state["advancement_target"] = json!(2);
    let card = |picks: &J, missing: J| {
        json!({"kind": "level_up_card", "character": "luma", "picks": picks,
               "expect": [{"subject": "receipt", "path": ["missing"], "equals": missing}]})
    };
    let open = json!({"class": "sorcerer", "hit_points": "fixed"});
    let mut picks = open.clone();
    picks["spell_learning"] = json!({"sorcerer_spells": ["burning_hands", "sleep"]});
    let nothing = json!([{"subject": "level_up_offers", "path": [], "equals": []}]);
    let result = play_then(
        json!({
            "id": "sorcerer-2-no-metamagic", "description": "A Sorcerer's level 2 while no Metamagic option works.",
            "covers": [],
            "initial_state": [{"key": "entities", "value": {"luma": state}},
                              {"key": "state", "value": rift_041_state()}],
            "participants": [luma], "rolls": [],
            "steps": [
                card(&open, json!(["spell_learning.sorcerer_spells"])),
                card(&picks, json!([])),
                {"kind": "player_action", "source": {"kind": "level_up"},
                 "selection": {"character": "luma", "picks": picks},
                 "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}]},
                step("I warm my hands.", vec![], nothing)
            ]
        }),
        |directory| {
            passes_startup_check(directory);
            assert_eq!(saved_sheet(directory, "luma")["level"], 2);
            let options = saved_state(directory, "luma")["class_options"].clone();
            let chosen = options.as_array().into_iter().flatten();
            assert_eq!(chosen.filter(|option| option["set"] == "metamagic").count(), 0, "{options}");
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A companion's missing picks have a card too, and a level that is due shows alone.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_companions_missing_picks_have_a_card() {
    let (hero, hero_state) = starter("wizard", "hero");
    let (fighter, state) = starter_with("fighter", "bram", |data, _| {
        data.remove("weapon_masteries");
        data.insert("party_role".into(), json!("companion"));
    });
    let mut due = state.clone();
    due["advancement_target"] = json!(2);
    let three = json!(["greatsword", "flail", "spear"]);
    let play_on = |id: &str, state: J, steps: Vec<J>| {
        let mut all = vec![step("We walk the hedgerow.", vec![], json!([])), updates_the_rules(), resumes()];
        all.extend(steps);
        let result = play_updating(
            "shipped-0.4.2",
            json!({
                "id": id, "description": "A 0.4.2 Fighter travels with the player.", "covers": [],
                "initial_state": [{"key": "entities", "value": {"hero": hero_state, "bram": state}},
                                  {"key": "state", "value": rift_state("shipped-0.4.2")}],
                "participants": [hero, fighter], "rolls": [], "steps": all
            }),
            |_| BundledSources::from_repository_root(&repository()),
            passes_startup_check,
        );
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    };
    let nothing = json!([{"subject": "level_up_offers", "path": [], "equals": []}]);
    let mut asked = card_offers(0, "bram", 3);
    asked.push(json!({"subject": "level_up_offers", "path": [0, "played"], "equals": false}));
    play_on(
        "companion-042-masteries-card",
        state,
        vec![
            step("We rest our feet.", vec![], json!(asked)),
            tells_sylvia(
                "Bram knows the greatsword, the flail and the spear.",
                "bram",
                "weapon_mastery",
                &three,
                3,
            ),
            saves_options("bram", "weapon_mastery", &three, json!([])),
            step("We go on.", vec![], nothing),
        ],
    );
    play_on(
        "companion-042-masteries-level-due",
        due,
        vec![step(
            "We rest our feet.",
            vec![],
            json!([
                {"subject": "level_up_offers", "path": [0, "stage"], "equals": "advancement"},
                {"subject": "level_up_offers", "path": [0, "next_level"], "equals": 2}
            ]),
        )],
    );
}

/// Neri's choices for bard level 3, after [`neri_bard_2_picks`]: the College of Lore, three skills
/// and one more spell.
fn neri_bard_3_picks() -> J {
    json!({
        "class": "bard", "hit_points": "fixed", "subclass": "college_of_lore",
        "subclass_choice": {"bonus_proficiencies": ["arcana", "history", "nature"]},
        "spell_learning": {"bard_spells": ["hold_person"]}
    })
}

/// A campaign on 0.4.2's rules with Neri played by the player, its two level awards and `steps`.
fn levelling_from_042(id: &str, description: &str, steps: Vec<J>) -> J {
    let (bard, bard_state) = rift_member(0, "neri", None);
    json!({
        "id": id, "description": description, "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}},
                          {"key": "state", "value": rift_state("shipped-0.4.2")}],
        "participants": [bard], "rolls": [], "steps": steps
    })
}

fn updates_the_rules() -> J {
    json!({"kind": "rules_update", "expect": [
        {"subject": "receipt", "path": ["preview", "conflicts"], "equals": []},
        {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
        {"subject": "receipt", "path": ["state_kept"], "equals": true}]})
}

fn resumes() -> J {
    json!({"kind": "resume", "expect": []})
}

/// `member` at the start of an adventure whose Plan begins at `campaign`'s starting level, with
/// each level they still have to take in order.
fn at_the_start((participant, state): (J, J), campaign: &J) -> (J, J) {
    let manifest = manifest_from_record(&read_json("rulesets/srd-lite/package-record.json"), None).unwrap();
    let state = initialize_campaign_character_state(
        &participant["data"],
        state.as_object().unwrap(),
        &manifest.participant_artifacts[0],
        &json!({"state": campaign}),
        None,
    )
    .unwrap();
    (participant, J::Object(state))
}

/// An adventure that begins at level 3, with a companion called `companion`. The player takes both levels for
/// their bard on her card, before the companion's or after them. The companion's wait on his: Sylvia proposes
/// one, and the player takes the other. The story doesn't start until everyone has theirs.
fn begins_at_level_3(method: &str, companion: &str, own_first: bool) {
    let campaign = plan_from_level_3(method);
    let (neri, neri_state) = at_the_start(rift_member(0, "neri", None), &campaign);
    let (bram, bram_state) = at_the_start(rift_member(1, companion, Some("companion")), &campaign);
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    // One Hit Point Die for each level.
    let level = |id: &str, level: i64| json!({"subject": "state", "path": [ENTITIES, id, "resource_maxima", "hit_die"], "equals": level});
    let brams = |picks: J| {
        tool(
            "level_up_character",
            json!({"character": companion, "character_state": companion, "picks": picks}),
        )
    };
    let proposes = |message: &str, reply: J, offered: J| {
        json!({"kind": "gm_turn", "message": message, "replies": [reply], "expect": [
            {"subject": "receipt", "path": ["choice", "choice_id"], "equals": "srd-level-up"}, offered]})
    };
    let applies = |expect: J| json!({"kind": "resolve_choice", "option": "apply", "expect": expect});
    let offers = |next: J| json!({"subject": "level_up_offers", "path": [0, "next_level"], "equals": next});
    let offers_nothing = json!({"subject": "level_up_offers", "path": [], "equals": []});
    let bram_name = bram["data"]["name"].clone();
    let first = |name: &J, played: bool| {
        [
            ("name", name.clone()),
            ("played", json!(played)),
            ("next_level", json!(2)),
            ("holds_start", json!(true)),
        ]
        .map(|(key, value)| json!({"subject": "level_up_offers", "path": [0, key], "equals": value}))
    };
    let neri_name = neri["data"]["name"].clone();
    let still = |own: J, card: [J; 4]| J::Array([vec![own], card.to_vec()].concat());
    // Sylvia can't start the story while anyone's levels wait: she isn't offered its creatures.
    let held_back = |card: [J; 4]| {
        let waits = offered(
            asks_out_of_character("Some levels are still to take first."),
            &["level_up_character"],
            &["prepare_srd_creature"],
        );
        json!({"kind": "gm_turn", "message": "We walk up to the stalled wagon.", "replies": [waits],
               "expect": card.to_vec()})
    };
    // What the story asks once this character has both: the other's first level, or nothing more.
    let after = |own_waits: bool, others_wait: bool| match (own_waits, others_wait) {
        (true, _) => Some(first(&neri_name, true)),
        (_, true) => Some(first(&bram_name, false)),
        _ => None,
    };
    let closes = |own: J, card: Option<[J; 4]>| match card {
        Some(card) => still(own, card),
        None => json!([own, offers_nothing]),
    };
    let neris = vec![
        on_neris_card(neri_bard_2_picks(&bard), json!([level("neri", 2), offers(json!(3))])),
        on_neris_card(neri_bard_3_picks(), closes(level("neri", 3), after(false, own_first))),
    ];
    let companions = vec![
        proposes(
            "(OOC: And Bram.)",
            brams(json!({"class": "fighter", "hit_points": "fixed"})),
            level(companion, 1),
        ),
        applies(json!([level(companion, 2)])),
        json!({"kind": "player_action", "source": {"kind": "level_up"},
               "selection": {"character": companion,
                             "picks": {"class": "fighter", "hit_points": "fixed", "subclass": "champion"}},
               "expect": closes(level(companion, 3), after(!own_first, false))}),
    ];
    let asks = json!({"kind": "gm_turn", "message": "(OOC: Which levels do we take first?)",
        "replies": [asks_out_of_character("Neri and Bram each take levels 2 and 3. What does Neri choose?")],
        "expect": [offers(json!(2)),
                   {"subject": "level_up_offers", "path": [0, "name"], "equals": neri_name},
                   {"subject": "level_up_offers", "path": [0, "played"], "equals": true},
                   {"subject": "level_up_offers", "path": [0, "open"], "equals": true},
                   {"subject": "level_up_offers", "path": [1, "name"], "equals": bram_name},
                   {"subject": "level_up_offers", "path": [1, "open"], "equals": true},
                   {"subject": "level_up_offers", "path": [0, "choices", 0, "options", 1, "id"], "equals": "bard"},
                   {"subject": "level_up_offers", "path": [0, "choices", 0, "options", 1, "available"], "equals": true}]});
    let halfway = held_back(after(!own_first, own_first).expect("one of them still waits"));
    let (one, other) = if own_first { (neris, companions) } else { (companions, neris) };
    let begins = step("We walk up to the stalled wagon.", vec![wolf()], json!([committed(0)]));
    let steps = [vec![asks], one, vec![halfway], other, vec![begins]].concat();
    let result = play(json!({
        "id": format!("level-up-start-{method}-{companion}-{}", if own_first { "last" } else { "first" }), "covers": [],
        "description": "An adventure that begins at level 3 asks for each starting level.",
        "initial_state": [{"key": "entities", "value": {"neri": neri_state, companion: bram_state}},
                          {"key": "state", "value": campaign}],
        "participants": [neri, bram], "rolls": [],
        "steps": steps
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Plan's mechanics state for an adventure that begins at level 3.
fn plan_from_level_3(method: &str) -> J {
    let plan = read_json("campaign-plans/last-cart-through/plan.json");
    let mut campaign = plan["initial_state"]["mechanics"][0]["value"].clone();
    assert_eq!(campaign["advancement"]["method"], "fixed");
    for (field, value) in
        [("method", json!(method)), ("starting_level", json!(3)), ("maximum_level", json!(3))]
    {
        campaign["advancement"][field] = value;
    }
    campaign
}

/// An adventure begins at level 3 on rules that can't give a companion's level, broken in the runtime's text at
/// `at` by putting `broken` before it. Everyone else's levels are taken first, the companion's card says it can't
/// be, and the story starts.
fn begins_without_a_companions_level(id: &str, at: &str, broken: &str, companions_card: J) {
    let campaign = plan_from_level_3("fixed");
    let (neri, neri_state) = at_the_start(rift_member(0, "neri", None), &campaign);
    let (bram, bram_state) = at_the_start(rift_member(1, "bram", Some("companion")), &campaign);
    let bram_name = bram["data"]["name"].clone();
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let card = |index: usize, key: &str, value: J| json!({"subject": "level_up_offers", "path": [index, key], "equals": value});
    let asks = |creature: &[&str], withheld: &[&str], expect: J| {
        let reply = offered(asks_out_of_character("What does Neri choose?"), creature, withheld);
        json!({"kind": "gm_turn", "message": "(OOC: What is left to choose?)", "replies": [reply], "expect": expect})
    };
    let result = play_package(
        json!({
            "id": id, "covers": [],
            "description": "A companion's starting level that can't be taken doesn't hold the story up.",
            "initial_state": [{"key": "entities", "value": {"neri": neri_state, "bram": bram_state}},
                              {"key": "state", "value": campaign}],
            "participants": [neri, bram], "rolls": [],
            "steps": [
                asks(&["level_up_character"], &["prepare_srd_creature"], json!([
                    card(0, "holds_start", json!(true)),
                    card(1, "name", bram_name.clone()), card(1, "holds_start", json!(false))])),
                on_neris_card(neri_bard_2_picks(&bard), json!([card(0, "holds_start", json!(true))])),
                on_neris_card(neri_bard_3_picks(), json!([
                    card(0, "name", bram_name), card(0, "holds_start", json!(false)), companions_card])),
                step("We walk up to the stalled wagon.", vec![wolf()], json!([committed(0)]))
            ]
        }),
        |folder| {
            srd_lite_with_runtime(folder, |yaml| {
                assert_eq!(yaml.matches(at).count(), 1, "{at}");
                yaml.replace(at, &format!("{broken}{at}"))
            })
        },
        |directory| {
            for (character, level) in [("neri", 3), ("bram", 1)] {
                assert_eq!(saved_sheet(directory, character)["level"], level);
            }
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The rules don't let the companion take a level now, a mistake closes the card, or the action refuses it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_starting_level_that_cannot_be_taken_does_not_hold_the_story_up() {
    let card =
        |key: &str, value: &str| json!({"subject": "level_up_offers", "path": [0, key], "equals": value});
    begins_without_a_companions_level(
        "level-start-companion-closed",
        "    - condition: state.initial_advancement_queue == null or len(state.initial_advancement_queue) == 0",
        "    - condition: character.data.party_role != 'companion'\n      reason: Not on this road.\n",
        card("reason", "Not on this road."),
    );
    begins_without_a_companions_level(
        "level-start-companion-mistake",
        "        label: Hit Points\n        label_from: definitions.srd_advancement_card_labels.hit_points\n",
        "        when: character.data.party_role != 'companion' or definitions.no_such_table['hit_points'] == 1\n",
        card("reason", "These rules have a mistake, so this level can't be taken."),
    );
    begins_without_a_companions_level(
        "level-start-companion-refused",
        "    - require:\n        condition: len(_build.features) >= 1 and len(_build.features) <= 50\n",
        "    - require:\n        condition: character.data.party_role != 'companion'\n        error: Not on this road.\n",
        json!({"subject": "level_up_offers", "path": [0, "open"], "equals": true}),
    );
}

/// However a Plan awards levels afterwards, its starting levels are there to take.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_plan_that_starts_above_level_1_asks_for_each_starting_level() {
    for method in ["fixed", "milestone", "xp"] {
        begins_at_level_3(method, "bram", true);
    }
    // The characters are kept in the order of their ids: one companion's is before the player's own, and one's after.
    begins_at_level_3("fixed", "zed", false);
    begins_at_level_3("fixed", "bram", false);
}

/// A character with a level due when the campaign takes these rules levels on them.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_character_with_a_level_due_takes_the_update_then_the_level() {
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let result = play_updating(
        "shipped-0.4.2",
        levelling_from_042(
            "level-up-042-level-due",
            "A level due before the rules update applies after it.",
            vec![
                step(
                    "We reach the Road Refuge and bar the door.",
                    vec![neri_earns_level_2()],
                    // The rules she is on have no card: the story says a level is due.
                    json!([committed(0),
                        {"subject": "level_up_offers", "path": [0, "next_level"], "equals": 2},
                        {"subject": "level_up_offers", "path": [0, "open"], "equals": false},
                        {"subject": "level_up_offers", "path": [0, "old_rules"], "equals": true}]),
                ),
                updates_the_rules(),
                resumes(),
                neri_takes_bard_2(&bard),
            ],
        ),
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Neri takes level 2 on 0.4.2's rules, from a build the Game Master wrote, and level 3 on these,
/// from her choices.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_character_levelled_on_042_rules_takes_the_next_level_on_these() {
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let mut second_award = neri_earns_level_2();
    second_award["arguments"]["award_id"] = json!("ra-02-underroot-evidence");
    second_award["arguments"]["evidence"] =
        json!("The Underroot expedition ended with the theft established.");
    let learned: Vec<&str> = bard.iter().chain(&["hold_person"]).chain(NERI_CLERIC.iter()).copied().collect();
    let mut skills = J::Null;
    let result = play_updating(
        "shipped-0.4.2",
        levelling_from_042(
            "level-up-042-then-these",
            "A level taken on 0.4.2's rules is followed by one on these.",
            vec![
                step(
                    "We reach the Road Refuge and bar the door.",
                    vec![neri_earns_level_2()],
                    json!([committed(0)]),
                ),
                the_level_is_proposed(json!({"kind": "gm_turn",
                    "message": "(OOC: Bard again: Expertise in Performance and Persuasion, and I'll learn Bane.)",
                    "replies": [neri_bard_2_by_042(&bard)]})),
                the_level_applies(&bard),
                updates_the_rules(),
                resumes(),
                step("We lay out what we found below.", vec![second_award], json!([committed(0)])),
                on_neris_card(
                    neri_bard_3_picks(),
                    json!([
                    {"subject": "receipt", "path": ["status"], "equals": "committed"},
                    {"subject": "state", "path": [ENTITIES, "neri", "max_hp"], "equals": 21},
                    {"subject": "state", "path": [ENTITIES, "neri", "resource_maxima", "spell_slot_1"], "equals": 4},
                    {"subject": "state", "path": [ENTITIES, "neri", "resource_maxima", "spell_slot_2"], "equals": 2},
                    {"subject": "state", "path": [ENTITIES, "neri", "expertise_skills"], "equals": ["performance", "persuasion"]},
                    {"subject": "state", "path": [ENTITIES, "neri", "prepared_spells"], "equals": learned}]),
                ),
            ],
        ),
        |_| BundledSources::from_repository_root(&repository()),
        |directory| {
            passes_startup_check(directory);
            skills = saved_sheet(directory, "neri")["skill_proficiencies"].clone();
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    let Some(skills) = skills.as_array() else { return }; // Played in another shard.
    for skill in ["arcana", "history", "nature", "insight"] {
        assert!(skills.contains(&json!(skill)), "{skill}: {skills:?}");
    }
}

/// A campaign on 0.4.2's rules whose level-up still waits for the player's answer can't take these
/// rules. The update says what to do; once the player has answered, it goes ahead.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_level_up_waiting_for_its_answer_holds_the_update_until_it_is_given() {
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let archive = || {
        let shipped = repository().join("tests/fixtures/shipped-0.4.2");
        BundledPackages::new(BundledSources::from_repository_root(&shipped)).bundled_srd_archive().unwrap()
    };
    let result = play_through_updates(
        archive,
        levelling_from_042(
            "level-up-042-waiting",
            "A level-up waiting for its answer holds the rules update.",
            vec![
                step(
                    "We reach the Road Refuge and bar the door.",
                    vec![neri_earns_level_2()],
                    json!([committed(0)]),
                ),
                the_level_is_proposed(json!({"kind": "gm_turn",
                    "message": "(OOC: Bard again: Expertise in Performance and Persuasion, and I'll learn Bane.)",
                    "replies": [neri_bard_2_by_042(&bard)]})),
                json!({"kind": "rules_update", "expect": [
                    {"subject": "receipt", "path": ["preview", "compatible"], "equals": false},
                    {"subject": "receipt", "path": ["preview", "conflicts"], "equals": [{"path": "session",
                     "message": "A choice is still waiting for your answer in the story. Answer it, then update."}]},
                    {"subject": "receipt", "path": ["state_kept"], "equals": true}]}),
                the_level_applies(&bard),
                updates_the_rules(),
            ],
        ),
        |_| {
            let these = || BundledSources::from_repository_root(&repository());
            vec![these(), these()]
        },
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A character saved by 0.4.2 with a species these rules don't know levels up as before: nothing
/// about a lineage is asked.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_character_of_an_unknown_species_levels_up_unasked() {
    let bard = [NERI_BARD.as_slice(), &["bane"]].concat();
    let result = play_updating(
        "shipped-0.4.2",
        saved_by_042(
            "level-up-042-unknown-species",
            "A character of a species the rules don't know levels up.",
            "Moonkin",
            false,
            vec![the_road_refuge_award(), neri_takes_bard_2(&bard)],
        ),
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// `member` after the levels `picks` choose, each worked out by the package's own character rules.
/// A choice the picks leave out and the rules let them take none of is answered with none.
fn levelled(member: (J, J), picks: &[J]) -> (J, J) {
    levelled_by(&character_rules(), member, picks)
}

/// The package's own character rules.
fn character_rules() -> Rules {
    let manifest = manifest_from_record(&read_json("rulesets/srd-lite/package-record.json"), None).unwrap();
    let declaration = &manifest.participant_artifacts[0];
    let runtime = std::fs::read(repository().join("rulesets/srd-lite/runtime/ruleset.yaml")).unwrap();
    Rules::load("sylvia.srd-lite.bg3", &runtime, Some(declaration))
        .unwrap_or_else(|unavailable| panic!("{unavailable:#?}"))
}

/// A campaign where each character takes levels of their own, to 20.
fn levels_to_20() -> J {
    json!({"advancement": {"method": "milestone", "starting_level": 1, "maximum_level": 20,
                           "recipients": "per_character"}})
}

/// [`levelled`] on `rules` that are loaded already.
fn levelled_by(rules: &Rules, (mut participant, state): (J, J), picks: &[J]) -> (J, J) {
    let campaign = levels_to_20();
    let mut character = Character { data: participant["data"].take(), state, ..rules.blank_character() };
    for picks in picks {
        character.state["advancement_target"] = json!(character.data["level"].as_i64().unwrap() + 1);
        let mut picks = picks.clone();
        for choice in rules.offer(Stage::Advancement, &character, &picks, &campaign).choices {
            let (Some(row), Some((0, _))) = (&choice.row, choice.count) else { continue };
            let answers =
                picks.as_object_mut().unwrap().entry(choice.id.clone()).or_insert_with(|| json!({}));
            answers.as_object_mut().unwrap().entry(row.clone()).or_insert_with(|| json!([]));
        }
        character = rules
            .apply(Stage::Advancement, &character, &picks, &campaign, "levels")
            .unwrap_or_else(|refusal| panic!("{picks}: {:#?}", refusal.findings))
            .character;
    }
    participant["data"] = character.data;
    (participant, character.state)
}

fn slot_is(id: &str, field: &str, slot: &str, count: i64) -> J {
    json!({"subject": "state", "path": [ENTITIES, id, field, slot], "equals": count})
}

/// Two levels worked out from the player's choices alone bring a bard two level 2 slots, and they
/// cast a level 2 spell with one.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_levelled_bard_casts_with_the_slot_the_level_gave() {
    let (bard, bard_state) = levelled(
        rift_member(0, "neri", None),
        &[
            json!({"class": "bard", "hit_points": "fixed", "choice": {"expertise": ["performance", "persuasion"]},
                   "spell_learning": {"bard_spells": ["bane"]}}),
            json!({"class": "bard", "hit_points": "fixed", "subclass": "college_of_lore",
                   "subclass_choice": {"bonus_proficiencies": ["arcana", "history", "nature"]},
                   "spell_learning": {"bard_spells": ["suggestion"]}}),
        ],
    );
    let (fighter, fighter_state) = rift_member(1, "bram", Some("companion"));
    let suggestion = tool(
        "cast_spell_outside_combat",
        json!({"spell": "suggestion", "caster": "neri", "caster_state": "neri", "target": "bram",
               "targets": ["bram"], "slot_resource": "spell_slot_2", "verbal_component_available": true,
               "material_component_available": true, "material_item_ids": ["lute"],
               "targets_max_distance": 10, "caster_can_see_all_targets": true,
               "all_targets_have_clear_path": true, "activity_words": ["go", "home", "and", "rest"],
               "activity_achievable": true, "activity_harmful": false}),
    );
    let result = play(json!({
        "id": "level-slot-cast", "description": "A level 3 bard casts Suggestion.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "bram": fighter_state}}],
        "participants": [bard, fighter], "rolls": rolled(20, &[3]),
        "steps": [step("\"Go home and rest.\"", vec![suggestion], json!([
            committed(0),
            slot_is("neri", "resources", "spell_slot_2", 1), slot_is("neri", "resource_maxima", "spell_slot_2", 2),
            slot_is("neri", "resources", "spell_slot_1", 4), slot_is("neri", "resource_maxima", "spell_slot_1", 4),
            {"subject": "state", "path": [ENTITIES, "bram", "conditions"], "equals": ["charmed"]}
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Warlock's Pact Magic moves to level 2 slots at level 3. Spent, both come back on a Short Rest.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_levelled_warlock_gets_their_slots_back_on_a_short_rest() {
    let (warlock, state) = levelled(
        veya_with_eldritch_mind(),
        &[
            json!({"class": "warlock", "hit_points": "fixed",
                   "option_learning": {"eldritch_invocations": ["lessons_of_the_first_ones_skilled",
                                                                "lessons_of_the_first_ones_alert"]},
                   "option_feat_choice": {"skilled": ["athletics", "survival", "intimidation"]},
                   "spell_learning": {"warlock_spells": ["bane"]}}),
            json!({"class": "warlock", "hit_points": "fixed", "subclass": "fiend_patron",
                   "spell_learning": {"warlock_spells": ["misty_step"]}}),
        ],
    );
    let mut replies = vec![spend("veya", "spell_slot_2", 2)];
    replies.extend(rest("veya", "short"));
    let result = play(json!({
        "id": "level-slot-short-rest", "description": "A level 3 Warlock takes a Short Rest.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"veya": state}}],
        "participants": [warlock], "rolls": [],
        "steps": [step("I rest for an hour.", replies, json!([
            committed(0), committed(3),
            slot_is("veya", "resources", "spell_slot_2", 2), slot_is("veya", "resource_maxima", "spell_slot_2", 2),
            slot_is("veya", "resource_maxima", "spell_slot_1", 0)
        ]))]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Neri's first Fighter level: Archery and three masteries, fixed Hit Points.
fn neri_fighter_1() -> J {
    neri_levels(json!({"class": "fighter", "hit_points": "fixed", "fighting_style": "archery",
                       "choice": {"weapon_mastery": ["longsword", "rapier", "shortbow"]}}))
}

/// The same level on 0.4.2's rules, whose tool takes the finished build.
fn neri_fighter_1_by_042() -> J {
    let mut level = neri_bard_2_by_042(&NERI_BARD);
    let arguments = level["arguments"].as_object_mut().unwrap();
    arguments.remove("expertise");
    arguments["class_id"] = json!("fighter");
    arguments["choices_summary"] =
        json!("Fighter 1: Archery, Second Wind, and Weapon Mastery with the dagger, rapier and shortbow.");
    let build = &mut arguments["build"][0];
    build["weapon_proficiencies"] = json!(["simple_weapons", "martial_weapons"]);
    build["weapon_masteries"] = json!(["dagger", "rapier", "shortbow"]);
    build["fighting_styles"] = json!([{"source": "fighter", "style": "archery"}]);
    build["mechanical_sources"] = json!("SRD 5.2.1 Fighter class table, level 1, and Multiclassing.");
    build["resources"] = json!([{"id": "bardic_inspiration", "maximum": 3, "source": "bard"},
                                {"id": "spell_slot_1", "maximum": 2, "source": "bard"}]);
    build["features"] = json!([{"id": "fighting_style", "source": "fighter", "choice": "archery"},
                               {"id": "second_wind", "source": "fighter", "choice": "none"},
                               {"id": "weapon_mastery", "source": "fighter", "choice": "dagger, rapier, shortbow"}]);
    level
}

/// Neri, hurt, takes her second level as a Fighter with `level`. A wolf attacks, and her turn starts with the
/// Bonus Actions `turn_starts_with`. After `mid_fight` she uses Second Wind from the Character panel:
/// 1d10 + 1 Hit Points for one use and her Bonus Action. A second one that turn is refused.
fn second_wind_as_a_second_class(id: &str, level: J, turn_starts_with: &[&str], mid_fight: Vec<J>) -> J {
    let (bard, mut bard_state) = rift_member(0, "neri", None);
    bard_state["hp"] = json!(4);
    let hp = |hp: i64| json!({"subject": "state", "path": [ENTITIES, "neri", "hp"], "equals": hp});
    let uses = |left: i64| json!({"subject": "state", "path": [ENTITIES, "neri", "resources", "second_wind"], "equals": left});
    let mut steps = vec![
        step("We reach the Road Refuge and bar the door.", vec![neri_earns_level_2()], json!([committed(0)])),
        the_level_is_proposed(json!({"kind": "gm_turn",
            "message": "(OOC: I'll take a level of Fighter, with Archery.)", "replies": [level]})),
        json!({"kind": "resolve_choice", "option": "apply", "expect": [
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            {"subject": "state", "path": [ENTITIES, "neri", "max_hp"], "equals": 16},
            hp(11), uses(2)]}),
    ];
    let mut begins = vec![committed(1)];
    // The rules of 0.4.2 don't keep this.
    if !turn_starts_with.is_empty() {
        begins.push(holds("neri", "turn_bonus_actions", json!(turn_starts_with)));
    }
    steps.push(step(
        "A wolf slips past the door.",
        vec![
            wolf(),
            tool(
                "start_combat_encounter_entities",
                json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [30.0, 0.0, 0.0], "beast")])]}),
            ),
        ],
        json!(begins),
    ));
    // The Bonus Actions of a turn that began on 0.4.2's rules aren't counted: the next turn's are.
    let counted = mid_fight.is_empty();
    steps.extend(mid_fight);
    let mut second_wind = sheet_action("second-wind", "neri");
    let mut healed =
        vec![json!({"subject": "receipt", "path": ["status"], "equals": "committed"}), hp(16), uses(1)];
    if counted {
        healed.push(holds("neri", "bonus_action", json!(0)));
    }
    second_wind["expect"] = json!(healed);
    steps.push(second_wind);
    if counted {
        steps.push(step(
            "(OOC: Second Wind again.)",
            vec![tool("use_srd_second_wind", json!({"actor": "neri"}))],
            json!([refused(0, "No Bonus Action left"), hp(16), uses(1)]),
        ));
    }
    json!({
        "id": id, "description": "A bard with a Fighter level uses Second Wind in a fight.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}},
                          {"key": "state", "value": rift_state("shipped-0.4.2")}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 10, "value": 4}],
        "steps": steps
    })
}

/// Second Wind comes with the first Fighter level, whichever class the character began in.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_bard_with_a_fighter_level_uses_second_wind_in_a_fight() {
    let result = play(second_wind_as_a_second_class(
        "second-wind-second-class",
        neri_fighter_1(),
        &["second_wind"],
        vec![],
    ));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The same character, who took that level and started the fight on 0.4.2's rules, which left Second
/// Wind out of her turn's Bonus Actions, takes the update mid-turn: Second Wind works at once.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_bard_with_a_fighter_level_uses_second_wind_after_the_update() {
    let result = play_updating(
        "shipped-0.4.2",
        second_wind_as_a_second_class(
            "second-wind-042-second-class",
            neri_fighter_1_by_042(),
            &[],
            takes_the_update().to_vec(),
        ),
        |_| BundledSources::from_repository_root(&repository()),
        passes_startup_check,
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A character with no Fighter level who asks for Second Wind in a fight is refused by name and keeps
/// her Bonus Action.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_bard_without_a_fighter_level_has_no_second_wind() {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let fight = tool(
        "start_combat_encounter_entities",
        json!({
            "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [30.0, 0.0, 0.0], "beast")])]}),
    );
    let scenario = json!({
        "id": "second-wind-no-fighter", "description": "A bard with no Fighter level asks for Second Wind.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard], "rolls": [d20(15), d20(5)],
        "steps": [step(
            "I catch my second wind.",
            vec![
                wolf(),
                fight,
                tool("spend_srd_bonus_action", json!({"actor": "neri", "bonus_action": "second_wind"})),
                {
                    // The action is not offered to a character without the level.
                    let mut second_wind = tool("use_srd_second_wind", json!({"actor": "neri"}));
                    second_wind["from_memory"] = json!(true);
                    second_wind
                },
            ],
            json!([
                committed(1),
                refused(2, "Only a Fighter has Second Wind. Check input 'bonus_action'."),
                {"subject": "tool_results", "path": [3, "result", "code"], "equals": "unavailable_catalog_tool"},
            ]),
        )]
    });
    let result = play_then(scenario, |directory| {
        // A turn's Bonus Action is written down once it is spent.
        assert_eq!(saved_state(directory, "neri")["bonus_action"], J::Null);
        passes_startup_check(directory);
    });
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Rage for a character who takes Barbarian second: Bram, a Fighter out of his armor, gains it with
/// the level and rages in his next fight, for one use and his Bonus Action.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_fighter_with_a_barbarian_level_rages_in_a_fight() {
    let (bram, bram_state) = starter_with("fighter", "bram", |_, state| {
        state.insert("worn_armor".into(), J::Null);
    });
    let has = |field: &[&str], value: J| {
        let path: Vec<&str> = [ENTITIES, "bram"].iter().chain(field).copied().collect();
        json!({"subject": "state", "path": path, "equals": value})
    };
    let award = tool(
        "award_srd_advancement",
        json!({"character": "bram", "character_state": "bram", "award_id": "ra-01-road-refuge", "xp": 0,
               "evidence": "Bram drove off the wolves and reached the Road Refuge."}),
    );
    let level = tool(
        "level_up_character",
        json!({"character": "bram", "character_state": "bram",
               "picks": {"class": "barbarian", "hit_points": "fixed",
                         "choice": {"weapon_mastery": ["greataxe", "handaxe"]}}}),
    );
    let fight = tool(
        "start_combat_encounter_entities",
        json!({
            "first_actor": "bram", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("bram", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [5.0, 0.0, 0.0], "beast")])]}),
    );
    let result = play(json!({
        "id": "rage-second-class", "description": "A fighter with a Barbarian level rages in a fight.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": bram_state}},
                          {"key": "state", "value": rift_state("shipped-0.4.2")}],
        "participants": [bram],
        "rolls": [d20(15), d20(5)],
        "steps": [
            step("We reach the Road Refuge and bar the door.", vec![award], json!([committed(0)])),
            {"kind": "gm_turn", "message": "(OOC: I'll take a level of Barbarian.)", "replies": [level],
             "expect": [{"subject": "receipt", "path": ["choice", "choice_id"], "equals": "srd-level-up"}]},
            {"kind": "resolve_choice", "option": "apply", "expect": [
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                has(&["max_hp"], json!(21)), has(&["resources", "rage"], json!(2))]},
            step(
                "A wolf slips past the door. I rage.",
                vec![wolf(), fight, tool("use_srd_rage", json!({"actor": "bram"}))],
                json!([
                    committed(1),
                    committed(2),
                    has(&["rage_active"], json!(true)),
                    has(&["resources", "rage"], json!(1)),
                    has(&["bonus_action"], json!(0)),
                    has(&["damage_resistances"], json!(["bludgeoning", "piercing", "slashing"]))
                ]),
            ),
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A Barbarian who has every skill on the class's list reaches level 3, where Primal Knowledge adds
/// one more. Neither the card nor the rules ask for it, and the level applies without it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_level_with_nothing_left_to_choose_applies() {
    let (mut hero, mut state) = starter_with("barbarian", "mara", |data, _| {
        for skill in data["skill_proficiencies"].as_array_mut().unwrap() {
            if *skill == "insight" {
                *skill = json!("animal_handling");
            }
        }
    });
    hero["data"]["level"] = json!(2);
    hero["data"]["classes"] = json!([{"id": "barbarian", "level": 2}]);
    state["advancement_target"] = json!(3);
    for (field, value) in [("max_hp", 23), ("hp", 23)] {
        state[field] = json!(value);
    }
    for pool in ["resources", "resource_maxima"] {
        state[pool]["hit_die"] = json!(2);
    }
    let mara = |kind: &str, picks: J, expect: J| match kind {
        "card" => json!({"kind": "level_up_card", "character": "mara", "picks": picks, "expect": expect}),
        _ => json!({"kind": "player_action", "source": {"kind": "level_up"},
                    "selection": {"character": "mara", "picks": picks}, "expect": expect}),
    };
    let asked = json!({"class": "barbarian", "hit_points": "fixed"});
    let picks = json!({"class": "barbarian", "hit_points": "fixed", "subclass": "berserker"});
    let result = play(json!({
        "id": "level-up-nothing-left", "description": "A level with nothing left to choose applies.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"mara": state}},
                          {"key": "state", "value": rift_041_state()}],
        "participants": [hero], "rolls": [],
        "steps": [
            {"kind": "gm_turn", "message": "Mara takes the path of the Berserker.", "replies": [
                tool("level_up_character", json!({"character": "mara", "character_state": "mara", "picks": asked})),
                {"kind": "narration", "text": "(OOC: Your level is on the card.)"}
            ], "expect": [{"subject": "tool_results", "path": [0, "result", "reason"],
                           "equals": "Still to choose: Subclass."}]},
            mara("card", asked, json!([{"subject": "receipt", "path": ["missing"], "equals": ["subclass"]}])),
            mara("card", picks.clone(), json!([{"subject": "receipt", "path": ["ready"], "equals": true}])),
            mara("press", picks, json!([
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "state", "path": [ENTITIES, "mara", "max_hp"], "equals": 32},
                {"subject": "level_up_offers", "path": [], "equals": []}]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The Game Master levels a companion Cleric who has Bless and Cure Wounds prepared to 3, with the Life
/// Domain, which always gives both, so the level asks for three spells and not one. Too few of them, or one
/// the domain gives, are sent back; with three of the Cleric's own it is asked about and applies.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_companions_subclass_spells_use_no_place() {
    let (ada, ada_state) = levelled(
        starter_with("cleric", "ada", |data, _| {
            data.insert("party_role".into(), json!("companion"));
        }),
        &[json!({"class": "cleric", "hit_points": "fixed",
                 "spell_learning": {"cleric_spells": ["shield_of_faith"]}})],
    );
    let mut state = ada_state.clone();
    state["advancement_target"] = json!(3);
    let picks = |spells: &[&str]| {
        json!({"class": "cleric", "hit_points": "fixed", "subclass": "life_domain",
               "spell_learning": {"cleric_spells": spells}})
    };
    let own = ["hold_person", "blindness_deafness", "inflict_wounds"];
    let (_, healed) = levelled((ada.clone(), ada_state), &[picks(&own)]);
    let level = |spells: &[&str]| {
        tool(
            "level_up_character",
            json!({"character": "ada", "character_state": "ada", "picks": picks(spells)}),
        )
    };
    let result = play(json!({
        "id": "companion-subclass-spells", "description": "A companion's subclass spells use no place.",
        "covers": [],
        "initial_state": [{"key": "entities", "value": {"ada": state}}, {"key": "state", "value": rift_041_state()}],
        "participants": [ada], "rolls": [],
        "steps": [
            {"kind": "gm_turn", "message": "OOC: please take Ada to level 3 in the Life Domain.",
             // One spell for the level, as before the domain gave two back; then one the domain gives.
             "replies": [level(&own[..1]), level(&["hold_person", "blindness_deafness", "aid"]), level(&own)],
             "expect": [
                {"subject": "tool_results", "path": [0, "result", "status"], "equals": "rejected"},
                {"subject": "tool_results", "path": [1, "result", "status"], "equals": "rejected"},
                {"subject": "receipt", "path": ["choice", "choice_id"], "equals": "srd-level-up"}]},
            {"kind": "resolve_choice", "option": "apply", "expect": [
                {"subject": "receipt", "path": ["status"], "equals": "committed"},
                {"subject": "state", "path": [ENTITIES, "ada", "prepared_spells"],
                 "equals": healed["prepared_spells"]}]}
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The wolf, 5 ft from the player's own bard, and the start of their fight. The bard goes first.
fn the_players_fight_starts() -> Vec<J> {
    vec![
        wolf(),
        hostile("wolf-1", "neri"),
        tool(
            "start_combat_encounter_entities",
            json!({
            "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [5.0, 0.0, 0.0], "beast")])]}),
        ),
    ]
}

/// Bram's Unarmed Strike on the wolf with `effect`; the wolf saves with Dexterity (+2).
fn bram_strikes(effect: &str) -> J {
    tool(
        "resolve_unarmed_strike",
        json!({"actor": "bram", "target_state": "wolf-1", "effect": effect, "hand_free": true,
               "target_save_ability": "dexterity", "actor_can_see_target": true,
               "target_can_see_actor": true, "fear_source_in_sight": false}),
    )
}

fn bram_walks_to(x: f64, y: f64) -> J {
    tool("move_srd_scene_creature", json!({"actor_state": "bram", "destination": [x, y, 0]}))
}

/// Row `row` of the card of the tool result at `index`.
fn result_row(index: usize, row: usize, label: &str, value: &str) -> J {
    json!({"subject": "tool_results", "path": [index, "result", "result", "result_card", "summary", row],
           "equals": {"label": label, "value": value, "emphasis": false}})
}

/// The ready fighter's fight with the sturdy wolf 5 feet away, on his turn, then `steps`.
fn bram_faces_the_wolf(id: &str, steps: Vec<J>, rolls: Vec<J>) -> JsonMap {
    bram_faces_the_wolf_then(id, steps, rolls, |_| {})
}

/// [`bram_faces_the_wolf`], then a look at what the campaign saved.
fn bram_faces_the_wolf_then(id: &str, steps: Vec<J>, rolls: Vec<J>, saved: impl FnOnce(&Path)) -> JsonMap {
    let (fighter, fighter_state) =
        ready_member("the-cartographers-wake", 1, "bram", Some("player_character"));
    let scene =
        field(vec![body("bram", [0.0, 0.0, 0.0], "humanoid"), body("wolf-1", [5.0, 0.0, 0.0], "beast")]);
    let start = tool(
        "start_combat_encounter_entities",
        json!({"first_actor": "bram", "second_actor": "wolf-1", "first_surprised": false,
               "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene]}),
    );
    let mut all = vec![step("I face the wolf.", vec![sturdy_wolf(), start], json!([committed(1)]))];
    all.extend(steps);
    let mut all_rolls = vec![d20(20), d20(3)];
    all_rolls.extend(rolls);
    let scenario = json!({
        "id": id, "description": "A creature drops Prone and stands up in a fight.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": fighter_state}}],
        "participants": [fighter], "rolls": all_rolls, "steps": all
    });
    play_then(scenario, saved)
}

fn takes_a_stance(actor: &str, stance: &str) -> J {
    tool("change_srd_posture", json!({"actor": actor, "stance": stance}))
}

/// `actor`'s conditions and the feet its turn has left.
fn on_the_ground(actor: &str, conditions: J, feet: J) -> [J; 2] {
    [holds(actor, "conditions", conditions), holds(actor, "movement_remaining", feet)]
}

/// The Combat map's two buttons: dropping Prone is free, a Prone creature crawls at double cost, and
/// standing up takes the half of its Speed the button showed first.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_player_drops_prone_crawls_and_stands_up() {
    let press = |action: &str, revision: i64, more: J| {
        let mut step = json!({"kind": "player_action", "selection": {"map_revision": revision, "actor": "bram"}, "confirm": true,
            "source": {"kind": "panel", "surface_id": "srd-coordinate-map", "action_id": action}});
        step.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        step
    };
    let done = |conditions: J, feet: J| {
        let mut expect = vec![json!({"subject": "receipt", "path": ["status"], "equals": "committed"})];
        expect.extend(on_the_ground("bram", conditions, feet));
        json!({"expect": expect})
    };
    let result = bram_faces_the_wolf(
        "prone-by-the-buttons",
        vec![
            press("drop-prone", 1, done(json!(["prone"]), json!(30))),
            step(
                "I crawl around it.",
                vec![bram_walks_to(0.0, 5.0)],
                J::Array(on_the_ground("bram", json!(["prone"]), json!(20.0)).to_vec()),
            ),
            press(
                "stand-up",
                2,
                json!({"preview_only": true, "expect": [
                {"subject": "receipt", "path": ["preview", "summary"],
                 "equals": [{"label": "Movement", "value": "15 feet, then 5 left", "emphasis": false}]}]}),
            ),
            press("stand-up", 2, done(json!([]), json!(5.0))),
        ],
        vec![],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A creature the GM runs stands up by the same action: the wolf, shoved Prone, pays half its Speed.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_enemy_knocked_prone_stands_up_on_its_turn() {
    let mut expect = vec![
        committed(0),
        refused(1, "In a fight, a creature does this on its own turn. Check input 'actor'."),
        committed(3),
        result_row(3, 0, "Creature", "Wolf"),
        result_row(3, 1, "Now", "Standing"),
        result_row(3, 2, "Movement", "20 feet, then 20 left"),
    ];
    expect.extend(on_the_ground("wolf-1", json!([]), json!(20)));
    let result = bram_faces_the_wolf(
        "prone-enemy-stands",
        vec![step(
            "I trip the wolf.",
            vec![
                bram_strikes("shove_prone"),
                takes_a_stance("wolf-1", "standing"),
                ends_the_turn(),
                takes_a_stance("wolf-1", "standing"),
                ends_the_turn(),
            ],
            J::Array(expect),
        )],
        vec![d20(2)],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Standing up needs somebody Prone with half their Speed left, and dropping Prone somebody standing.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_change_of_posture_that_cannot_be_is_refused() {
    let result = bram_faces_the_wolf(
        "prone-refused",
        vec![step(
            "I hop up and down.",
            vec![
                takes_a_stance("bram", "standing"),
                bram_walks_to(0.0, 20.0),
                takes_a_stance("bram", "prone"),
                takes_a_stance("bram", "standing"),
                takes_a_stance("bram", "prone"),
            ],
            json!([
                refused(0, "The creature isn't Prone. Check input 'stance'."),
                committed(1),
                committed(2),
                refused(3, "Standing up takes 15 feet, half the Speed. This turn has 10 left."),
                refused(4, "The creature is already Prone. Check input 'stance'."),
                holds("bram", "conditions", json!(["prone"]))
            ]),
        )],
        vec![],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bram, the sturdy wolf and Neri on the map, five feet apart, after `edit` on the two characters' saved
/// state. The creatures of `order` start a fight and act in that order, then `steps`. The first of them
/// is the player's character, and a step ends on that character's turn.
fn the_pair_meets_the_wolf(
    id: &str,
    edit: impl FnOnce(&mut J),
    order: &[&str],
    steps: Vec<J>,
    rolls: Vec<J>,
    saved: impl FnOnce(&Path),
) -> JsonMap {
    let role = |id: &str| Some(if order[0] == id { "player_character" } else { "companion" });
    let (fighter, fighter_state) = rift_member(1, "bram", role("bram"));
    let (bard, bard_state) = rift_member(0, "neri", role("neri"));
    let mut entities = json!({"bram": fighter_state, "neri": bard_state});
    edit(&mut entities);
    let scene = field(vec![
        body("bram", [0.0, 0.0, 0.0], "humanoid"),
        body("wolf-1", [5.0, 0.0, 0.0], "beast"),
        body("neri", [0.0, 5.0, 0.0], "humanoid"),
    ]);
    let start = match order {
        [first, second] => tool(
            "start_combat_encounter_entities",
            json!({"first_actor": first, "second_actor": second, "first_surprised": false,
                   "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene]}),
        ),
        _ => tool("start_group_combat_encounter", json!({"combatants": order, "combat_scenes": [scene]})),
    };
    let mut all = vec![step("We face the wolf.", vec![sturdy_wolf(), start], json!([committed(1)]))];
    all.extend(steps);
    let mut all_rolls: Vec<J> = [20, 12, 2].into_iter().take(order.len()).map(d20).collect();
    all_rolls.extend(rolls);
    let scenario = json!({
        "id": id, "description": "Two characters and a wolf get up from the ground.", "covers": [],
        "initial_state": [{"key": "entities", "value": entities}],
        "participants": [fighter, bard], "rolls": all_rolls, "steps": all
    });
    play_then(scenario, saved)
}

const ALL_THREE: [&str; 3] = ["bram", "wolf-1", "neri"];

/// Bram has 3 Hit Points left.
fn bram_is_nearly_down(entities: &mut J) {
    entities["bram"]["hp"] = json!(3);
}

/// Bram ends his turn and the wolf's Bite takes his last 3 Hit Points, and not enough more to kill him.
fn the_wolf_drops_bram() -> Vec<J> {
    vec![
        ends_the_turn(),
        wolf_bites(json!({"target": "bram"})),
        tool("complete_srd_pending_action", json!({"pending_action_id": "action-1"})),
    ]
}

fn the_bites_dice() -> Vec<J> {
    [rolled(20, &[18]), rolled(4, &[3, 2])].concat()
}

fn neri_cures_bram_in_the_fight() -> J {
    tool(
        "cast_spell",
        json!({"spell": "cure_wounds", "caster": "neri", "caster_state": "neri", "target": "bram",
               "slot_resource": "spell_slot_1", "verbal_component_available": true,
               "somatic_component_available": true}),
    )
}

/// Bram drops to 0 Hit Points and falls Prone. Healed, he is awake and still Prone, and on his turn
/// standing up takes half his Speed.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_character_healed_from_0_hit_points_is_still_prone() {
    let result = the_pair_meets_the_wolf(
        "healed-and-prone",
        bram_is_nearly_down,
        &ALL_THREE,
        vec![
            step(
                "The wolf goes for me. Neri, help!",
                [
                    the_wolf_drops_bram(),
                    vec![ends_the_turn(), neri_cures_bram_in_the_fight(), ends_the_turn()],
                ]
                .concat(),
                json!([
                    committed(2),
                    committed(4),
                    committed(5),
                    holds("bram", "conditions", json!(["prone"])),
                    holds("bram", "movement_remaining", json!(30))
                ]),
            ),
            step(
                "I get up.",
                vec![takes_a_stance("bram", "standing")],
                json!([
                    result_row(0, 2, "Movement", "15 feet, then 15 left"),
                    holds("bram", "conditions", json!([])),
                    holds("bram", "movement_remaining", json!(15))
                ]),
            ),
        ],
        [the_bites_dice(), rolled(8, &[4, 3])].concat(),
        |_| {},
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A fight saved before that rule has a dying creature Unconscious and not Prone: healed, it is Prone
/// all the same.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_saved_at_0_hit_points_wakes_prone() {
    let result = the_pair_meets_the_wolf(
        "saved-at-0-wakes-prone",
        |entities| {
            entities["bram"]["hp"] = json!(0);
            entities["bram"]["conditions"] = json!(["unconscious"]);
        },
        &["neri", "wolf-1"],
        vec![step(
            "Neri kneels by Bram.",
            vec![neri_cures_bram_in_the_fight()],
            json!([committed(0), holds("bram", "conditions", json!(["prone"]))]),
        )],
        rolled(8, &[4, 3]),
        |_| {},
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// "I stand up", said to the Game Master, gets a player's character, a companion and an enemy up. Each
/// pays half its Speed once, and walks on at the ordinary price.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn everybody_stands_up_when_told_and_pays_once() {
    let mut after_bram = vec![
        committed(0),
        committed(1),
        result_row(0, 1, "Now", "Standing"),
        result_row(0, 2, "Movement", "15 feet, then 15 left"),
        json!({"subject": "tool_results", "path": [1, "result", "result", "result_card", "summary", 2, "label"],
               "equals": "Movement spent (feet)"}),
    ];
    after_bram.extend(on_the_ground("bram", json!([]), json!(0.0)));
    let mut the_others_stand = vec![
        committed(4),
        result_row(1, 2, "Movement", "20 feet, then 20 left"),
        result_row(3, 2, "Movement", "15 feet, then 15 left"),
    ];
    the_others_stand.extend(on_the_ground("wolf-1", json!([]), json!(20)));
    the_others_stand.extend(on_the_ground("neri", json!([]), json!(15)));
    let result = the_pair_meets_the_wolf(
        "stand-up-when-told",
        |_| {},
        &ALL_THREE,
        vec![
            step(
                "Everybody down!",
                vec![
                    takes_a_stance("bram", "prone"),
                    ends_the_turn(),
                    takes_a_stance("wolf-1", "prone"),
                    ends_the_turn(),
                    takes_a_stance("neri", "prone"),
                    ends_the_turn(),
                ],
                json!([
                    committed(4),
                    holds("bram", "conditions", json!(["prone"])),
                    holds("wolf-1", "conditions", json!(["prone"])),
                    holds("neri", "conditions", json!(["prone"]))
                ]),
            ),
            step(
                "I stand up and come 15 feet down the slope.",
                vec![takes_a_stance("bram", "standing"), bram_walks_to(0.0, -15.0)],
                J::Array(after_bram),
            ),
            step(
                "On your feet, Neri!",
                vec![
                    ends_the_turn(),
                    takes_a_stance("wolf-1", "standing"),
                    ends_the_turn(),
                    takes_a_stance("neri", "standing"),
                    ends_the_turn(),
                ],
                J::Array(the_others_stand),
            ),
        ],
        vec![],
        |_| {},
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A move made while Prone says on its card that it was a crawl, on the map and off it, and off the map
/// it costs the extra foot too.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_move_while_prone_says_it_was_a_crawl() {
    let feet = |distance: i64| {
        tool("spend_combat_movement", json!({"distance": distance, "difficult_terrain": false}))
    };
    let crawling = |index: usize| result_row(index, 2, "Crawling", "Prone: each foot costs 1 extra foot");
    let result = bram_faces_the_wolf(
        "crawl-on-the-card",
        vec![step(
            "I drop flat and crawl off.",
            vec![takes_a_stance("bram", "prone"), bram_walks_to(0.0, 5.0), feet(5), feet(10)],
            json!([
                committed(1),
                crawling(1),
                committed(2),
                crawling(2),
                refused(
                    3,
                    "A Prone creature crawls, at 1 extra foot for each foot, and this turn has too little \
                     movement left for that. To get up, use change_srd_posture instead."
                ),
                holds("bram", "movement_remaining", json!(10.0))
            ]),
        )],
        vec![],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Bram falls 20 feet with no fight on and no map, then `after`.
fn bram_falls_and(id: &str, after: Vec<J>, expect: J) -> JsonMap {
    let (fighter, fighter_state) = rift_member(1, "bram", Some("player_character"));
    let falls = tool("resolve_srd_fall", json!({"target_state": "bram", "distance": 20}));
    play(json!({
        "id": id, "description": "A fall outside a fight, and what comes after.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": fighter_state}}],
        "participants": [fighter], "rolls": rolled(6, &[2, 3]),
        "steps": [
            step("I jump down.", vec![falls],
                 json!([committed(0), holds("bram", "conditions", json!(["prone"]))])),
            step("We go on.", after, expect)
        ]
    }))
}

/// A fall outside a fight leaves nobody Prone for good: he is up after a walk, after a Long Rest, and when
/// a fight starts.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_fall_outside_a_fight_is_over_when_the_story_goes_on() {
    let up = |index: usize| json!([committed(index), holds("bram", "conditions", json!([]))]);
    let walk = tool("advance_srd_lasting_time", json!({"elapsed_rounds": 3000}));
    let night = tool("take_srd_party_rest", json!({"kind": "long", "members": ["bram"]}));
    let mut listed = up(0);
    listed.as_array_mut().unwrap().push(json!(
        {"subject": "state", "path": [LASTING, "prone_creature_ids"], "equals": []}));
    all_pass(vec![
        bram_falls_and("fall-then-walk", vec![walk], listed),
        bram_falls_and("fall-then-rest", vec![night], up(0)),
    ]);
}

/// A campaign saved with characters Prone from before: when a fight starts, one that can stand is on its
/// feet, and one that can't is still Prone.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_fight_starts_with_an_old_prone_gone() {
    let result = the_pair_meets_the_wolf(
        "old-prone-at-the-start",
        |entities| {
            entities["bram"]["conditions"] = json!(["prone"]);
            entities["neri"]["conditions"] = json!(["restrained", "prone"]);
        },
        &ALL_THREE,
        vec![step(
            "I look around.",
            vec![],
            json!([
                holds("bram", "conditions", json!([])),
                holds("bram", "movement_remaining", json!(30)),
                holds("neri", "conditions", json!(["restrained", "prone"]))
            ]),
        )],
        vec![],
        |_| {},
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A fight starts with everybody who can stand on their feet. Neri is asleep, Paralyzed or under a spell
/// that keeps her down, and stays Prone.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_fight_starts_with_a_helpless_creature_still_prone() {
    let starts = |id: &str, edit: fn(&mut J), conditions: J| {
        the_pair_meets_the_wolf(
            id,
            edit,
            &ALL_THREE,
            vec![step("I look around.", vec![], json!([holds("neri", "conditions", conditions)]))],
            vec![],
            |_| {},
        )
    };
    all_pass(vec![
        starts(
            "asleep-at-the-start",
            |entities| entities["neri"]["conditions"] = json!(["unconscious", "prone"]),
            json!(["unconscious", "prone"]),
        ),
        starts(
            "paralyzed-at-the-start",
            |entities| entities["neri"]["conditions"] = json!(["paralyzed", "prone"]),
            json!(["paralyzed", "prone"]),
        ),
        starts(
            "kept-down-at-the-start",
            |entities| {
                entities["neri"]["conditions"] = json!(["prone"]);
                entities["neri"]["timed_control_cannot_stand"] = json!(true);
            },
            json!(["prone"]),
        ),
    ]);
}

/// Somebody knocked down once the fight is on stays Prone while the turns go by, until they stand up.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_knocked_prone_in_the_fight_stays_down_until_it_stands() {
    let mut she_stands =
        vec![committed(1), result_row(2, 2, "Movement", "15 feet, then 15 left"), committed(3)];
    she_stands.extend(on_the_ground("neri", json!([]), json!(15)));
    let result = the_pair_meets_the_wolf(
        "knocked-down-in-the-fight",
        |_| {},
        &ALL_THREE,
        vec![
            step(
                "The ledge gives way under Neri.",
                vec![tool("resolve_srd_fall", json!({"target_state": "neri", "distance": 10}))],
                json!([committed(0), holds("neri", "conditions", json!(["prone"]))]),
            ),
            step(
                "Go on, wolf. Get up, Neri!",
                vec![ends_the_turn(), ends_the_turn(), takes_a_stance("neri", "standing"), ends_the_turn()],
                J::Array(she_stands),
            ),
        ],
        rolled(6, &[2]),
        |_| {},
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The same when two creatures start a fight. Somebody who only stands by on the map is up once time
/// passes.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_bystander_with_an_old_prone_is_up_once_time_passes() {
    let result = the_pair_meets_the_wolf(
        "old-prone-bystander",
        |entities| {
            entities["bram"]["conditions"] = json!(["prone"]);
            entities["neri"]["conditions"] = json!(["prone"]);
        },
        &["bram", "wolf-1"],
        vec![
            step(
                "The wolf runs off.",
                vec![takes_a_stance("bram", "standing"), ends_the_fight()],
                json!([
                    refused(0, "The creature isn't Prone. Check input 'stance'."),
                    committed(1),
                    holds("neri", "conditions", json!(["prone"]))
                ]),
            ),
            step(
                "We walk on for a minute.",
                vec![tool("advance_srd_lasting_time", json!({"elapsed_rounds": 10}))],
                json!([committed(0), holds("neri", "conditions", json!([]))]),
            ),
        ],
        vec![],
        |_| {},
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// No result of the calls `tools` names says that anybody stood up or lost a condition, on its card or
/// to the Game Master.
fn nothing_is_said_of_standing(directory: &Path, tools: &[&str]) {
    let results = saved_results(directory, tools);
    assert_eq!(results.len(), tools.len(), "{results:?}");
    for result in &results {
        for part in ["result_card", "narrative_directives", "narrative_hooks", "logs"] {
            let said = result["result"].get(part).expect(part).to_string().to_lowercase();
            for word in ["prone", "stand", "condition is removed"] {
                assert!(!said.contains(word), "{part}: {said}");
            }
        }
    }
}

/// When a fight ends there is time to get up. The creature does so without a word about it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_end_of_a_fight_gets_a_prone_creature_up() {
    let result = bram_faces_the_wolf_then(
        "prone-at-the-end",
        vec![step(
            "I drop flat, and the wolf leaves.",
            vec![takes_a_stance("bram", "prone"), ends_the_fight()],
            json!([committed(0), committed(1), holds("bram", "conditions", json!([]))]),
        )],
        vec![],
        |directory| nothing_is_said_of_standing(directory, &["end_combat_encounter"]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A raging character's last Hit Points go to a hit like anybody's: Mara falls Unconscious and Prone, and
/// her Rage is over.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_raging_character_dropped_to_0_hit_points_falls_prone() {
    let mut wolfs_turn = the_wolf_drops_bram();
    wolfs_turn[1] = wolf_bites(json!({"target": "mara"}));
    let result = barbarian_fight(
        "raging-and-dropped",
        |state| state["hp"] = json!(3),
        vec![step(
            "I rage and stand my ground.",
            [vec![rage()], wolfs_turn, vec![ends_the_fight()]].concat(),
            json!([
                committed(2),
                committed(4),
                committed(5),
                mara(&["hp"], json!(0)),
                mara(&["conditions"], json!(["unconscious", "prone"])),
                mara(&["rage_active"], json!(false)),
                mara(&["damage_resistances"], json!([]))
            ]),
        )],
        the_bites_dice(),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A raging character's last 3 Hit Points go to a spell of one damage type, to a spell of two, and to a
/// fall in a fight, as they do to a bite: Unconscious, Prone, and the Rage is over.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_spell_or_a_fall_drops_a_raging_character_prone() {
    let rages = |state: &mut J| {
        let rage = json!({"hp": 3, "rage_active": true, "damage_resistances": ["bludgeoning"],
                          "rage_added_resistances": ["bludgeoning"]});
        state.as_object_mut().unwrap().extend(rage.as_object().unwrap().clone());
    };
    let is_down = |who: &str| {
        json!([
            holds(who, "hp", json!(0)),
            holds(who, "conditions", json!(["unconscious", "prone"])),
            holds(who, "rage_active", json!(false)),
            holds(who, "damage_resistances", json!([]))
        ])
    };
    for (spell, slot, dice) in [("fireball", "spell_slot_3", 8), ("flame_strike", "spell_slot_5", 10)] {
        let mut cast = NeriCast::new(spell, "cast-point", slot, json!({"aim_point": [40, 0, 0]}))
            .wolf_at(-40.0)
            .with_bram([40.0, 0.0, 0.0])
            .dice([rolled(6, &vec![1; dice]), rolled(20, &[1])].concat());
        rages(&mut cast.others[0].2);
        cast.passes(&format!("raging-under-{spell}"), is_down("bram"));
    }
    all_pass(vec![the_pair_meets_the_wolf(
        "raging-and-falling",
        |entities| rages(&mut entities["neri"]),
        &ALL_THREE,
        vec![step(
            "The ledge gives way under Neri.",
            vec![tool("resolve_srd_fall", json!({"target_state": "neri", "distance": 10}))],
            is_down("neri"),
        )],
        rolled(6, &[6]),
        |_| {},
    )]);
}

/// What the page is sent of each call of `tool`, as text, apart from the call's own inputs: the page is
/// sent those with every call, and draws no card from them.
fn the_page_is_sent(directory: &Path, tool: &str) -> Vec<String> {
    use sylvia_app::authority::player_projection::player_projection;
    use sylvia_store::{AuthorityStore, StoreHandle};

    let database = directory.join("campaign.sqlite3");
    let (store, _thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let sent = runtime.block_on(player_projection(&store, "scenario-campaign"));
    let Ok(sent) = sent else { panic!("the page can't be read") };
    let sent = sent.into_iter().map(|mut item| {
        item.safe_payload.remove("parameters");
        J::Object(item.safe_payload).to_string()
    });
    sent.filter(|item| item.contains(tool)).collect()
}

/// The wolf hides, drops Prone, crawls and stands up. The player is shown no card of its posture, and
/// neither its name nor its id is in the saved results of those calls, there or as the page is sent them.
/// The Game Master is told. Its crawl isn't named on the card of its move.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_the_player_cannot_see_changes_its_posture_in_private() {
    let hides = wolf_takes(
        "hide_srd_action",
        json!({"heavily_obscured": true, "cover": "none", "outside_enemy_line_of_sight": true,
               "enemy_within_5_feet": false, "circumstantial_modifier": 0, "advantage": false,
               "disadvantage": false}),
    );
    let in_private = |index: usize, now: &str, feet: &str| {
        let told =
            format!("The player can't see this creature and isn't shown this. Now: {now}. Movement: {feet}");
        vec![
            json!({"subject": "tool_results", "path": [index, "result", "result", "result_card"], "equals": null}),
            json!({"subject": "tool_results",
                   "path": [index, "result", "result", "narrative_directives", 0, "text"], "equals": told}),
        ]
    };
    let mut expect = vec![committed(1), committed(3), committed(6)];
    expect.extend(in_private(2, "Prone", "Free"));
    expect.extend(in_private(4, "Standing", "20 feet, then 10 left"));
    let result = the_pair_meets_the_wolf(
        "posture-unseen",
        |_| {},
        &ALL_THREE,
        vec![step(
            "Where did it go?",
            vec![
                ends_the_turn(),
                hides,
                takes_a_stance("wolf-1", "prone"),
                tool("move_srd_scene_creature", json!({"actor_state": "wolf-1", "destination": [5, 5, 0]})),
                takes_a_stance("wolf-1", "standing"),
                ends_the_turn(),
                ends_the_turn(),
            ],
            J::Array(expect),
        )],
        vec![d20(18)],
        |directory| {
            passes_startup_check(directory);
            let posture = "change_srd_posture";
            let saved: Vec<String> =
                saved_results(directory, &[posture]).iter().map(ToString::to_string).collect();
            for told in [saved, the_page_is_sent(directory, posture)] {
                assert_eq!(told.len(), 2, "{told:?}");
                assert!(!told.concat().to_lowercase().contains("wolf"), "{told:?}");
            }
            let moves = saved_results(directory, &["move_srd_scene_creature"]);
            assert_eq!(moves.len(), 1, "{moves:?}");
            assert!(!moves[0]["result"]["result_card"].to_string().contains("rawl"), "{moves:?}");
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Healed when no fight is on, a creature is on its feet at once, and again nothing says so.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_character_healed_after_the_fight_stands() {
    let mut replies = the_wolf_drops_bram();
    replies.extend([ends_the_fight(), neri_cures("bram", 5)]);
    let result = the_pair_meets_the_wolf(
        "healed-after-the-fight",
        bram_is_nearly_down,
        &ALL_THREE,
        vec![step(
            "The wolf brings me down and leaves.",
            replies,
            json!([committed(3), committed(4), holds("bram", "conditions", json!([]))]),
        )],
        [the_bites_dice(), rolled(8, &[4, 3])].concat(),
        |directory| {
            nothing_is_said_of_standing(directory, &["end_combat_encounter", "cast_spell_outside_combat"])
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A creature that can't stand when the fight ends stays Prone, and is Prone when the next one starts:
/// Neri at 0 Hit Points, and Bram held at Speed 0.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_that_cannot_stand_starts_the_next_fight_prone() {
    let both_are_down = |index: usize| {
        json!([
            committed(index),
            holds("neri", "conditions", json!(["unconscious", "prone"])),
            holds("bram", "conditions", json!(["restrained", "prone"]))
        ])
    };
    let mut replies = the_wolf_drops_bram();
    replies[1] = wolf_bites(json!({"target": "neri"}));
    replies.push(ends_the_fight());
    let result = the_pair_meets_the_wolf(
        "still-down-next-fight",
        |entities| {
            entities["neri"]["hp"] = json!(3);
            entities["bram"]["conditions"] = json!(["restrained", "prone"]);
        },
        &ALL_THREE,
        vec![
            step("It brings Neri down. The fighting stops.", replies, both_are_down(3)),
            step(
                "It starts again.",
                vec![tool(
                    "start_group_combat_encounter",
                    json!({"combatants": ALL_THREE, "combat_scenes": []}),
                )],
                both_are_down(0),
            ),
        ],
        [the_bites_dice(), vec![d20(20), d20(12), d20(2)]].concat(),
        |_| {},
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// A creature held in a grapple has Speed 0: knocked Prone as well, it can't stand up.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_held_creature_cannot_stand_up() {
    let result = bram_faces_the_wolf(
        "prone-held",
        vec![step(
            "I pin the wolf.",
            vec![
                bram_strikes("grapple"),
                tool("use_srd_action_surge", json!({"actor": "bram"})),
                bram_strikes("shove_prone"),
                ends_the_turn(),
                takes_a_stance("wolf-1", "standing"),
                ends_the_turn(),
            ],
            json!([
                committed(2),
                refused(4, "The creature's Speed is 0 while this condition persists."),
                holds("wolf-1", "conditions", json!(["grappled", "prone"]))
            ]),
        )],
        vec![d20(2), d20(2)],
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The GM moves the player's own bard 20 ft out of the wolf's reach.
fn the_players_bard_backs_away() -> J {
    tool("move_srd_scene_creature", json!({"actor_state": "neri", "destination": [-20, 0, 0]}))
}

/// The wolf's Opportunity Attack on the bard, and the bard's move after it.
fn the_wolf_snaps(goes_on: bool) -> Vec<J> {
    vec![
        tool(
            "prepare_srd_coordinate_opportunity",
            json!({
            "reactor_state": "wolf-1", "actor_can_see_target": true, "target_can_see_actor": true,
            "take_reaction": true, "attack_ability": "strength", "attack_modifier": 4,
            "damage_dice_count": 2, "damage_die_size": "4", "damage_modifier": 2,
            "damage_type": "piercing"}),
        ),
        tool(
            "resolve_opportunity_attack",
            json!({"target_is_charmer": false, "fear_source_in_sight": false, "advantage": false,
                   "disadvantage": false}),
        ),
        tool("complete_srd_coordinate_movement", json!({"continue_movement": goes_on})),
    ]
}

/// Each reply's own operation is offered when the GM gets to it.
fn each_offered(replies: Vec<J>) -> impl Iterator<Item = J> {
    replies.into_iter().map(|reply| {
        let tool = reply["tool"].as_str().unwrap().to_owned();
        offered(reply, &[&tool], &[])
    })
}

/// The player's own bard, with `hp` Hit Points, plays `steps` against the wolf. `rolls` follow the
/// two Initiative rolls. The saved move is gone at the end and the fight is over.
fn the_player_backs_away(id: &str, hp: Option<i64>, steps: Vec<J>, rolls: Vec<J>) {
    let (bard, mut bard_state) = rift_member(0, "neri", None);
    if let Some(hp) = hp {
        bard_state["hp"] = json!(hp);
    }
    let rolls = [rolled(20, &[15, 5]), rolls].concat();
    let result = play(json!({
        "id": id, "description": "The player's own character walks out of a wolf's reach.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": rolls,
        "steps": steps
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The player's first words start the fight and walk the bard away, all in one response: the wolf
/// attacks, the bard's move is settled, her turn ends and the wolf acts. With no `goes_on` nobody
/// settles her move: the attack has ended it.
fn the_player_backs_away_at_once(id: &str, hp: Option<i64>, goes_on: Option<bool>, rolls: Vec<J>, expect: J) {
    let mut replies = the_players_fight_starts();
    replies.push(the_players_bard_backs_away());
    let snaps = the_wolf_snaps(goes_on == Some(true));
    let settled = if goes_on.is_some() { snaps.len() } else { snaps.len() - 1 };
    replies.extend(each_offered(snaps.into_iter().take(settled).collect()));
    replies.extend([ends_the_turn(), wolf_takes("take_dodge_action", json!({})), ends_the_fight()]);
    let mut wanted: Vec<J> = (4..replies.len() - 1).map(committed).collect();
    wanted.push(json!({"subject": "state", "path": [LASTING, "pending_srd_movement"], "equals": null}));
    wanted.extend(expect.as_array().unwrap().iter().cloned());
    the_player_backs_away(id, hp, vec![step("I back away from the wolf.", replies, json!(wanted))], rolls);
}

/// The rules hold the bard's move until the wolf's Opportunity Attack is settled, so the GM can
/// settle it on the player's own turn, while what the player asked for is still being carried out.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_players_move_is_attacked_and_finished() {
    the_player_backs_away_at_once("player-move-finished", None, Some(true), rolled(20, &[1]), json!([]));
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_players_move_is_attacked_and_cancelled() {
    the_player_backs_away_at_once("player-move-cancelled", None, Some(false), rolled(20, &[1]), json!([]));
}

/// The bite takes the bard's last Hit Point as she walks away. The rules end the rest of her move, and
/// her turn ends.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_player_dropped_on_the_move_ends_their_turn() {
    let rolls = [rolled(20, &[18]), rolled(4, &[1, 1])].concat();
    the_player_backs_away_at_once("player-move-dropped", Some(1), None, rolls, json!([neri_hp_is(0)]));
}

/// An Action Surge leaves the player's action open too. The player's fighter surges and walks out of
/// the wolf's reach in one message, on a turn that began in an earlier one.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_players_move_after_an_action_surge_is_attacked_and_finished() {
    let (fighter, fighter_state) = ready_member("last-cart-through", 0, "bram", None);
    let fight = vec![
        wolf(),
        hostile("wolf-1", "bram"),
        tool(
            "start_combat_encounter_entities",
            json!({
            "first_actor": "bram", "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [field(vec![body("bram", [0.0, 0.0, 0.0], "humanoid"),
                                         body("wolf-1", [5.0, 0.0, 0.0], "beast")])]}),
        ),
    ];
    let mut replies = vec![
        tool("use_srd_action_surge", json!({"actor": "bram", "actor_state": "bram"})),
        tool("move_srd_scene_creature", json!({"actor_state": "bram", "destination": [-20, 0, 0]})),
    ];
    replies.extend(each_offered(the_wolf_snaps(true)));
    replies.extend([ends_the_turn(), wolf_takes("take_dodge_action", json!({})), ends_the_fight()]);
    let result = play(json!({
        "id": "player-surge-move", "description": "The player's fighter surges and walks away.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": fighter_state}}],
        "participants": [fighter],
        "rolls": rolled(20, &[15, 5, 1]),
        "steps": [
            step("I face the wolf.", fight, json!([committed(2)])),
            step("I surge, and back away from the wolf.", replies, json!([
                committed(0),
                committed(1),
                committed(2),
                committed(3),
                committed(4),
                committed(5),
                {"subject": "state", "path": [LASTING, "pending_srd_movement"], "equals": null}
            ]))
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The fight started in an earlier message; the player then writes the move on their own turn.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_players_move_in_a_later_message_is_attacked_and_finished() {
    let mut replies = vec![the_players_bard_backs_away()];
    replies.extend(the_wolf_snaps(true));
    replies.extend([ends_the_turn(), wolf_takes("take_dodge_action", json!({})), ends_the_fight()]);
    let steps = vec![
        step("I face the wolf.", the_players_fight_starts(), json!([committed(2)])),
        step(
            "I back away from the wolf.",
            replies,
            json!([
                committed(3),
                committed(4),
                committed(5),
                {"subject": "state", "path": [LASTING, "pending_srd_movement"], "equals": null}
            ]),
        ),
    ];
    the_player_backs_away("player-move-later", None, steps, rolled(20, &[1]));
}

/// What the map says of its End turn button: whether it can be pressed, and if not, why.
fn end_turn_button(directory: &Path) -> (J, J) {
    use sylvia_app::authority::{campaign_reads::CampaignReads, direct_actions::player_action_availability};
    use sylvia_store::{AuthorityStore, StoreHandle};

    let database = directory.join("campaign.sqlite3");
    let (store, _thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let id = "scenario-campaign";
    let answer =
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let revision = CampaignReads::new(store.clone()).campaign_head(id).await.unwrap().state.revision;
            let asked = json!([{"source": the_maps("end-turn"), "selection": null}]);
            player_action_availability(&store, id, revision, &asked, &json!([])).await.unwrap()
        });
    (answer["results"][0]["available"].clone(), answer["results"][0]["reason"].clone())
}

/// The Combat map's `action`.
fn the_maps(action: &str) -> J {
    json!({"kind": "panel", "surface_id": "srd-coordinate-map", "action_id": action})
}

/// The player queues the Combat map's `actions` with the bard and executes them. `expect` is what the
/// receipt says of its steps.
fn queues(actions: &[&str], aim: J, expect: &[(usize, &str, J)]) -> J {
    let steps: Vec<J> = actions
        .iter()
        .map(|action| {
            let mut selection = json!({"map_revision": 1, "actor": "neri"});
            selection.as_object_mut().unwrap().extend(aim.as_object().unwrap().clone());
            let selection = if *action == "end-turn" { J::Null } else { selection };
            json!({"step_id": action, "source": the_maps(action), "selection": selection})
        })
        .collect();
    let expect: Vec<J> = expect
        .iter()
        .map(|(step, field, says)| json!({"subject": "receipt", "path": ["steps", step, field], "equals": says}))
        .collect();
    json!({"kind": "action_sequence", "steps": steps, "expect": expect})
}

/// The player walks the bard out of the wolf's reach from the map, and the wolf attacks. Then `after`.
fn the_player_walks_away_from_the_map(
    hp: Option<i64>,
    rolls: Vec<J>,
    after: Vec<J>,
    id: &str,
    button: (J, J),
) {
    let (bard, mut bard_state) = rift_member(0, "neri", None);
    if let Some(hp) = hp {
        bard_state["hp"] = json!(hp);
    }
    let mut snaps = the_wolf_snaps(true);
    snaps.pop();
    let walks =
        queues(&["move-walk"], json!({"aim_point": [-20, 0, 0]}), &[(0, "status", json!("committed"))]);
    let mut steps = vec![
        step("I face the wolf.", the_players_fight_starts(), json!([])),
        walks,
        step("I hope it lets me go.", snaps, json!([])),
    ];
    steps.extend(after);
    let result = play_then(
        json!({
            "id": id, "description": "The player walks out of a wolf's reach from the map.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
            "participants": [bard], "rolls": ([rolled(20, &[15, 5]), rolls].concat()), "steps": steps
        }),
        |directory| assert_eq!(end_turn_button(directory), button),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The wolf missed, so the rest of the player's own move waits for the Game Master. Until then End
/// turn is off on the map and says why. In a queue it carries the same warning as the action before it:
/// that is how the page knows to keep the queue instead of dropping its steps.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn end_turn_is_off_while_the_players_move_can_go_on() {
    let told = [
        (0, "warning", json!(MOVE_WAITS)),
        (1, "warning", json!(MOVE_WAITS)),
        (0, "error", json!(MOVE_WAITS)),
    ];
    // Her first inches out of its reach made the map a new one.
    let queue = queues(&["dash", "end-turn"], json!({"map_revision": 2}), &told);
    let button = (json!(false), json!(MOVE_WAITS));
    the_player_walks_away_from_the_map(None, rolled(20, &[1]), vec![queue], "map-move-waits", button);
}

/// The Game Master finishes the move, or the bite drops the bard and the move ends by itself: End turn
/// is on.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn end_turn_is_on_once_the_players_move_has_ended() {
    let on = (json!(true), J::Null);
    let finished = step("On I go.", vec![the_waiting_move(true)], json!([]));
    the_player_walks_away_from_the_map(None, rolled(20, &[1]), vec![finished], "map-move-done", on.clone());
    let bite = [rolled(20, &[18]), rolled(4, &[1, 1])].concat();
    the_player_walks_away_from_the_map(Some(1), bite, vec![], "map-move-dropped", on);
}

/// The steps of a fight in which the player attacks from the Combat map and the GM's response makes
/// game calls of its own before it narrates, and that fight's scenario. `connection` is the one every
/// reply comes from.
fn a_response_that_makes_calls(id: &str, connection: &str, after: Vec<J>) -> J {
    let (bard, bard_state) = rift_member(0, "neri", None);
    let mut steps = vec![
        json!({"kind": "gm_turn", "message": "I keep my guard up against the wolf.", "replies": [
            wolf(),
            tool("start_combat_encounter_entities", json!({
                "first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                "second_surprised": false, "tie_winner": "first",
                "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                             body("wolf-1", [5.0, 0.0, 0.0], "beast")])]})),
            tool("take_dodge_action", json!({"actor": "neri"})),
            tool("end_combat_turn", json!({})),
            tool("end_combat_turn", json!({})),
            says("The wolf circles, wary. Your move, Neri.")
        ], "expect": []}),
        json!({"kind": "player_action", "confirm": true,
         "source": {"kind": "panel", "surface_id": "srd-coordinate-map", "action_id": "attack-melee-dexterity"},
         "selection": {"map_revision": 1, "actor": "neri", "target": "wolf-1"}, "expect": []}),
        json!({"kind": "player_action_response", "replies": [
            tool("end_combat_turn", json!({})),
            tool("end_combat_turn", json!({})),
            says("Your blade bites, and the wolf gives ground.")
        ], "expect": []}),
    ];
    steps.extend(after);
    for step in &mut steps {
        for reply in step.get_mut("replies").and_then(J::as_array_mut).into_iter().flatten() {
            reply["connection"] = json!(connection);
        }
    }
    json!({
        "id": id, "description": "Turns after a response to a map attack.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
        "participants": [bard],
        "rolls": [{"sides": 20, "value": 15}, {"sides": 20, "value": 5}, {"sides": 20, "value": 15},
                  {"sides": 4, "value": 3}],
        "steps": steps
    })
}

fn says(text: &str) -> J {
    json!({"kind": "narration", "text": text})
}

fn message(text: &str, reply: &str) -> J {
    json!({"kind": "gm_turn", "message": text, "replies": [says(reply)], "expect": []})
}

/// On the turns after a response that made game calls, the GM is still sent each of those calls
/// once, whatever the connection (the scripted provider refuses a request that carries one twice).
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_calls_of_a_response_to_an_action_are_sent_once_afterwards() {
    for connection in [
        "chat_completions",
        "responses",
        "anthropic_messages",
        "codex_app_server",
        "gemini_generate_content",
        "claude_code",
        "ollama",
    ] {
        let after = vec![message("I look at the wolf.", "It bleeds."), message("I wait.", "It growls.")];
        let id = format!("calls-once-{connection}");
        let result = play(a_response_that_makes_calls(&id, connection, after));
        assert!(passed(&result), "{connection}: {}", serde_json::to_string_pretty(&result).unwrap());
    }
}

/// Two wolves shut the straight way, and the bard is down on the short way past them. Another wolf
/// can't stop on her, but it can pass: 16 ft, part of it through her space at double cost, so 29 ft
/// of movement. The way round the far side is 36 ft.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_wolf_takes_the_short_way_round_a_fallen_bard() {
    let (bard, mut bard_state) = rift_member(0, "neri", None);
    bard_state["hp"] = json!(0);
    bard_state["conditions"] = json!(["unconscious", "prone"]);
    let (cleric, cleric_state) = rift_member(2, "oren", None);
    let another = |id: &str| {
        let mut other = wolf();
        other["arguments"]["creature_id"] = json!(id);
        other
    };
    let result = play_then(
        json!({
            "id": "short-way-round", "description": "A wolf goes round a fallen bard.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"neri": bard_state, "oren": cleric_state}}],
            "participants": [bard, cleric],
            "rolls": rolled(20, &[20, 2, 2, 2, 2]),
            "steps": [step("The wolves close in.", vec![
                wolf(),
                another("wolf-2"),
                another("wolf-3"),
                tool("start_group_combat_encounter", json!({
                    "combatants": ["wolf-1", "wolf-2", "wolf-3", "neri", "oren"],
                    "combat_scenes": [field(vec![body("wolf-1", [-15.0, -5.0, 0.0], "beast"),
                                                 body("wolf-2", [-15.0, 0.0, 0.0], "beast"),
                                                 body("wolf-3", [-15.0, 5.0, 0.0], "beast"),
                                                 body("neri", [-20.0, 0.0, 0.0], "humanoid"),
                                                 body("oren", [-20.0, 10.0, 0.0], "humanoid")])]})),
                tool("move_srd_scene_creature", json!({"actor_state": "wolf-1", "destination": [-20, 5, 0]})),
                ends_the_fight()
            ], json!([committed(4)]))]
        }),
        |directory| {
            let lines = trace(directory);
            eprintln!("{}", lines.join("\n"));
            assert!(lines.contains(&r#"BODY "wolf-1" at [-20.0,5.0,0.0]"#.to_owned()), "it got there");
            let (moved, spent) = movement(directory);
            assert!(moved < 17.0 && spent < 29.0, "it went {moved} ft for {spent} ft of movement");
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The saved results of the actions that moved a creature, in order: its move, and what the Game
/// Master finished of it after an Opportunity Attack.
fn moves(directory: &Path) -> Vec<String> {
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let mut saved = connection
        .prepare(
            "SELECT result_json FROM actions WHERE tool_name IN ('move_srd_scene_creature', \
             'complete_srd_coordinate_movement') ORDER BY resulting_revision",
        )
        .unwrap();
    let results = saved.query_map([], |row| row.get(0)).unwrap();
    results.collect::<Result<_, _>>().unwrap()
}

/// The feet the one creature that moved went in all, and the movement that cost.
fn movement(directory: &Path) -> (f64, f64) {
    let results = moves(directory).into_iter().map(|result| serde_json::from_str::<J>(&result).unwrap());
    let contexts: Vec<J> = results.map(|result| result["context"].clone()).collect();
    let feet = |name: &str| {
        let each = contexts.iter().map(|context| context[name].as_f64());
        each.sum::<Option<f64>>().unwrap_or_else(|| panic!("no {name} in {contexts:?}"))
    };
    (feet("_scene_movement_distance"), feet("_scene_movement_cost"))
}

/// "wolf-0", with `speed` feet of movement, and the wolves standing in its way.
struct Crowd {
    from: [f64; 2],
    speed: i64,
    others: Vec<[f64; 2]>,
    walls: Vec<[f64; 4]>,
    /// The mover is Invisible, and each of the others is hostile to it.
    unseen: bool,
    /// The one of the others that sees it and is hostile to it. It attacks once, as the mover leaves
    /// its reach, and misses; the Game Master then finishes the move.
    attacker: Option<usize>,
    /// How far east and west the map goes.
    reach: f64,
    /// Patches of mud lying on each other over the whole field.
    mud: usize,
}

/// So many patches of mud lying on each other over the whole field.
fn mud(patches: usize) -> J {
    let patch = |index| {
        json!({"id": format!("mud-{index}"), "map_id": "field",
               "shape": {"kind": "box", "min": [-60, -60, 0], "max": [60, 60, 1]},
               "metadata": {"plane": "material", "difficult": true, "player": {"label": "Mud", "kind": "terrain"}}})
    };
    (0..patches).map(patch).collect()
}

impl Crowd {
    fn new(others: &[[f64; 2]]) -> Self {
        let others = others.to_vec();
        Self {
            from: [-40.0, 0.0],
            speed: 750,
            others,
            walls: vec![],
            unseen: false,
            attacker: None,
            reach: 60.0,
            mud: 0,
        }
    }

    /// Its turn comes, and it goes to `to`: the scenario's result, and what `saved` read in the
    /// campaign.
    fn goes_to(&self, id: &str, to: [f64; 2], expect: J, saved: impl FnOnce(&Path)) {
        let (bard, bard_state) = rift_member(0, "neri", None);
        let mut names = Vec::new();
        let (mut gather, mut foes, mut bodies) = (Vec::new(), Vec::new(), Vec::new());
        for (index, at) in std::iter::once(&self.from).chain(&self.others).enumerate() {
            let name = format!("wolf-{index}");
            let mut prepared = wolf();
            prepared["arguments"]["creature_id"] = json!(name);
            let mut stands = body(&name, [at[0], at[1], 0.0], "beast");
            if index == 0 {
                prepared["arguments"]["speed"] = json!(self.speed);
                stands["metadata"]["invisible"] = json!(self.unseen);
            } else if self.unseen || self.attacker == Some(index) {
                foes.push(hostile(&name, "wolf-0"));
            }
            gather.push(prepared);
            bodies.push(stands);
            names.push(name);
        }
        let mut scene = field(bodies);
        scene["map"]["bounds"]["min"][0] = json!(-self.reach);
        scene["map"]["bounds"]["max"][0] = json!(self.reach);
        scene["map"]["grid"]["origin"][0] = json!(-self.reach);
        scene["geometry"] = J::Array(
            (0..)
                .zip(&self.walls)
                .map(|(index, [left, near, right, far])| {
                    yard_wall(&format!("wall-{index}"), [*left, *near, 0.0], [*right, *far, 10.0])
                })
                .collect(),
        );
        scene["zones"] = mud(self.mud);
        let mut initiative = vec![20];
        initiative.resize(names.len(), 2);
        let mut steps = vec![step("They gather.", gather, json!([]))];
        if !foes.is_empty() {
            steps.push(step("They mean it harm.", foes, json!([])));
        }
        let mut replies = vec![
            tool("start_group_combat_encounter", json!({"combatants": names, "combat_scenes": [scene]})),
            tool(
                "move_srd_scene_creature",
                json!({"actor_state": "wolf-0", "destination": [to[0], to[1], 0]}),
            ),
        ];
        if let Some(index) = self.attacker {
            replies.extend(the_wolf_snaps(true));
            replies[2]["arguments"]["reactor_state"] = json!(format!("wolf-{index}"));
            initiative.push(1);
        }
        replies.push(ends_the_fight());
        steps.push(step("It weaves through them.", replies, expect));
        let result = play_then(
            json!({"id": id, "description": "A creature crosses a crowd.", "covers": [],
                   "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
                   "participants": [bard], "rolls": rolled(20, &initiative), "steps": steps}),
            saved,
        );
        assert!(
            passed(&result),
            "If a change made a leg of a move dearer, this is where it shows: count the operations of a leg \
             again before you change a number in `RouteAllowance` (expr/eval.rs), and say so on issue #1230, \
             which owns them. {}",
            serde_json::to_string_pretty(&result).unwrap()
        );
    }

    /// It gets there on a route of `legs` legs, none of them free and none paid for twice: the feet
    /// moved, the movement spent and the movement gone from its turn are all the route's length.
    fn crosses_to(&self, id: &str, to: [f64; 2], legs: usize, shown: impl FnOnce(f64, f64)) {
        let actions = if self.attacker.is_some() { 1..5 } else { 1..2 };
        self.goes_to(id, to, actions.map(committed).collect(), |directory| {
            passes_startup_check(directory);
            let (moved, spent) = movement(directory);
            let left = stored(directory, "entities")["wolf-0"]["movement_remaining"].as_f64().unwrap();
            let route = walked(directory);
            let mut at = self.from;
            let feet: Vec<f64> = route
                .iter()
                .map(|next| {
                    let leg = (next[0] - at[0]).hypot(next[1] - at[1]);
                    at = *next;
                    leg
                })
                .collect();
            let length: f64 = feet.iter().sum();
            assert_eq!((at, feet.len()), (to, legs), "{route:?}");
            for (what, paid) in [("moved", moved), ("spent", spent), ("gone", self.speed as f64 - left)] {
                assert!((paid - length).abs() < 1e-6, "{what} {paid} ft on a route of {length} ft");
            }
            shown(moved, left);
        });
    }
}

/// One of the campaign's saved states.
fn stored(directory: &Path, key: &str) -> J {
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    let value: String = connection
        .query_row("SELECT value_json FROM campaign_state WHERE state_key = ?1", [key], |row| row.get(0))
        .unwrap();
    serde_json::from_str(&value).unwrap()
}

/// Every place the one creature that moved went through, in order.
fn walked(directory: &Path) -> Vec<[f64; 2]> {
    let mut places = Vec::new();
    for result in moves(directory) {
        let result: J = serde_json::from_str(&result).unwrap();
        let steps = result["spatial_evidence"].as_array().unwrap().iter();
        let went = steps.filter_map(|step| step["query"]["patch"]["position"].as_array());
        places.extend(went.map(|at| [at[0].as_f64().unwrap(), at[1].as_f64().unwrap()]));
    }
    places
}

/// The way past three wolves has a leg of 0.18 ft. A leg under half a foot costs its own length like
/// any other: of a Speed of 40 ft the wolf moves 32 and has 8 left, as the player is shown it. The
/// whole move was refused: "Parameter 'distance' must be at least 0.5".
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_route_with_a_very_short_leg_is_walked_and_paid_for() {
    let three = [[5.0, 5.0], [0.0, -10.0], [0.0, 0.0]];
    let crowd = Crowd { from: [-15.0, 0.0], speed: 40, ..Crowd::new(&three) };
    crowd.crosses_to("crowd-short-leg", [15.0, 0.0], 4, |moved, left| {
        assert_eq!((moved.round(), left.floor()), (32.0, 8.0));
    });
}

/// Fifteen wolves on open ground, placed so that the way past them has 33 legs: the most found.
const OPEN_GROUND: [[f64; 2]; 15] = [
    [-18.75, -25.0],
    [6.25, -8.75],
    [16.25, 0.0],
    [13.75, -25.0],
    [-7.5, -25.0],
    [33.75, -2.5],
    [-10.0, -22.5],
    [-3.75, -26.25],
    [-3.75, -31.25],
    [-10.0, -7.5],
    [10.0, 32.5],
    [15.0, 8.75],
    [-18.75, -5.0],
    [7.5, -5.0],
    [-5.0, 1.25],
];
/// The same among four walls: 41 legs.
const AMONG_WALLS: [[f64; 2]; 15] = [
    [11.25, 27.5],
    [8.75, 27.5],
    [27.5, -40.0],
    [35.0, -16.25],
    [-20.0, -37.5],
    [3.75, -23.75],
    [-2.5, -2.5],
    [22.5, -3.75],
    [-12.5, 27.5],
    [-17.5, 15.0],
    [1.25, -16.25],
    [12.5, 2.5],
    [25.0, -37.5],
    [-12.5, 32.5],
    [-5.0, 20.0],
];
const WALLS: [[f64; 4]; 4] = [
    [-20.0, -60.0, -19.0, 10.0],
    [-7.0, -2.5, -6.0, 60.0],
    [6.0, -60.0, 7.0, -2.5],
    [19.0, 17.5, 20.0, 60.0],
];

/// The way with the most bends found past fifteen creatures. It was refused: too much work for one
/// action, and a leg under half a foot couldn't be paid for.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_crosses_the_worst_crowd_on_open_ground() {
    Crowd::new(&OPEN_GROUND).crosses_to("crowd-open-ground", [40.0, 0.0], 33, |_, _| ());
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_crosses_the_worst_crowd_among_walls() {
    let crowd = Crowd { walls: WALLS.to_vec(), ..Crowd::new(&AMONG_WALLS) };
    crowd.crosses_to("crowd-among-walls", [40.0, 0.0], 41, |_, _| ());
}

/// Each of them could react if it saw the mover, so every leg asks each of them.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_unseen_creature_crosses_the_worst_crowd_among_its_enemies() {
    let crowd = Crowd { walls: WALLS.to_vec(), unseen: true, ..Crowd::new(&AMONG_WALLS) };
    crowd.crosses_to("crowd-unseen", [40.0, 0.0], 41, |_, _| ());
}

/// One of them sees it, attacks as it leaves its reach half-way through, and misses. The Game Master
/// finishes the move: the rest of the way is worked out again from where the creature stands, it gets
/// there, and it has paid for the way it walked, once.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_attacked_half_way_through_the_worst_crowd_still_gets_there() {
    let crowd = Crowd { walls: WALLS.to_vec(), attacker: Some(7), ..Crowd::new(&AMONG_WALLS) };
    crowd.crosses_to("crowd-attacked", [40.0, 0.0], 42, |_, _| ());
}

/// 750 ft is the furthest a turn goes: a Monk with Haste and Longstrider and every Dash there is.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_furthest_move_of_a_turn_crosses_a_crowd() {
    let crowd = Crowd { from: [-370.0, 0.0], reach: 400.0, ..Crowd::new(&OPEN_GROUND) };
    crowd.crosses_to("crowd-furthest", [375.0, 0.0], 3, |_, _| ());
}

/// Three wolves and a friend stand round the bard, on so many patches of mud, and the player presses
/// each of `places` on the Combat map, with the answer it gives.
fn neri_walks(id: &str, speed: i64, patches: usize, dashes: bool, places: &[([i64; 2], J)]) {
    neri_walks_past(id, speed, patches, dashes, true, places, passes_startup_check);
}

/// [`neri_walks`], past wolves her player has `seen` or not; then `saved` reads the campaign.
fn neri_walks_past(
    id: &str,
    speed: i64,
    patches: usize,
    dashes: bool,
    seen: bool,
    places: &[([i64; 2], J)],
    saved: impl FnOnce(&Path),
) {
    let (bard, mut bard_state) = rift_member(0, "neri", None);
    bard_state["speed"] = json!(speed);
    let (cleric, cleric_state) = rift_member(2, "oren", None);
    let mut bodies =
        vec![body("neri", [-15.0, -5.0, 0.0], "humanoid"), body("oren", [-20.0, 10.0, 0.0], "humanoid")];
    let mut order = vec!["neri".to_owned(), "oren".to_owned()];
    let mut replies = Vec::new();
    for (name, at) in
        [("wolf-1", [-15.0, 0.0, 0.0]), ("wolf-2", [-20.0, 0.0, 0.0]), ("wolf-3", [-10.0, 0.0, 0.0])]
    {
        let mut prepared = wolf();
        prepared["arguments"]["creature_id"] = json!(name);
        replies.push(prepared);
        let mut stands = body(name, at, "beast");
        if !seen {
            stands["metadata"].as_object_mut().unwrap().remove("player");
        }
        bodies.push(stands);
        order.push(name.to_owned());
    }
    let mut scene = field(bodies);
    scene["zones"] = mud(patches);
    replies
        .push(tool("start_group_combat_encounter", json!({"combatants": order, "combat_scenes": [scene]})));
    if dashes {
        replies.push(tool("dash_combat_action", json!({"actor": "neri"})));
    }
    let mut steps = vec![step("I look for a way round them.", replies, json!([]))];
    for (index, (to, answer)) in places.iter().enumerate() {
        steps.push(json!({
            "kind": "action_sequence",
            "steps": [{"step_id": format!("walk-{index}"), "source": walk_button(), "selection": walks_to(*to)}],
            "expect": [answer]}));
    }
    let scenario = json!({
        "id": id, "description": "The player walks round a crowd.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state, "oren": cleric_state}}],
        "participants": [bard, cleric], "rolls": rolled(20, &[20, 2, 2, 2, 2]), "steps": steps
    });
    let result = play_then(scenario, saved);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The way round them is longer than her Speed, and she is told so; after a Dash she walks it. Both
/// were refused with "This action's availability could not be determined".
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_player_walks_round_a_crowd_or_is_told_it_is_too_far() {
    let too_far = json!({"subject": "receipt", "path": ["steps", 0, "error"], "equals":
        "Not enough movement for the way there. Choose a nearer spot."});
    let walks = json!({"subject": "receipt", "path": ["steps", 0, "status"], "equals": "committed"});
    for (place, to) in [("near", [-20, 15]), ("far", [-20, 20])] {
        neri_walks(&format!("round-the-crowd-{place}"), 30, 0, false, &[(to, too_far.clone())]);
        neri_walks(&format!("round-the-crowd-{place}-dash"), 30, 0, true, &[(to, walks.clone())]);
    }
}

/// The Combat map's Walk button, and the bard's walk to a place on it.
fn walk_button() -> J {
    json!({"kind": "panel", "surface_id": "srd-coordinate-map", "action_id": "move-walk"})
}

fn walks_to([x, y]: [i64; 2]) -> J {
    json!({"map_revision": 1, "actor": "neri", "aim_point": [x, y, 0]})
}

/// What the map answers before she walks to `place`, from the campaign saved in `directory`.
fn the_map_says(directory: &Path, place: [i64; 2]) -> J {
    use sylvia_app::authority::{campaign_reads::CampaignReads, direct_actions::player_action_availability};
    use sylvia_store::{AuthorityStore, StoreHandle};

    let database = directory.join("campaign.sqlite3");
    let (store, _thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let id = "scenario-campaign";
    let answer =
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let revision = CampaignReads::new(store.clone()).campaign_head(id).await.unwrap().state.revision;
            let asked = json!([{"source": walk_button(), "selection": walks_to(place)}]);
            player_action_availability(&store, id, revision, &asked, &json!([])).await.unwrap()
        });
    answer["results"][0].clone()
}

/// The same wolves stand in her way, but she hasn't seen them. The map offers the straight walk and says
/// nothing of them; the walk is refused in words that name nobody and nothing in the way, and spends
/// none of her movement, so the map still offers it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_way_blocked_by_unseen_creatures_gives_nobody_away() {
    let place = [-20, 15];
    let refused = json!({"subject": "receipt", "path": ["steps", 0, "error"], "equals":
        "Not enough movement for the way there. Choose a nearer spot."});
    neri_walks_past("past-unseen-wolves", 30, 0, false, false, &[(place, refused)], |directory| {
        passes_startup_check(directory);
        let says = the_map_says(directory, place);
        assert_eq!(says["available"], json!(true), "{says}");
        assert!(!says.to_string().contains("wolf"), "{says}");
    });
}

/// Patches of mud lie on each other over the whole field, so many that a way of eleven or 33 legs
/// takes more than one move may use: 110, as many as five spellcasters can lay in one fight, and 40.
/// The player and the Game Master are told so in plain words, and the turn goes on: the player then
/// walks straight over as many, a way that takes 139 of her 140 ft, so the refusal has spent none of
/// them.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_move_that_cannot_be_worked_out_is_refused_in_plain_words() {
    let told = "The rules can't find a way there. Choose a nearer spot.";
    let refusal = json!({"subject": "receipt", "path": ["steps", 0, "error"], "equals": told});
    let walks = json!({"subject": "receipt", "path": ["steps", 0, "status"], "equals": "committed"});
    neri_walks("beyond-working-out", 140, 110, false, &[([-20, 15], refusal), ([50, -30], walks)]);
    let crowd = Crowd { mud: 40, ..Crowd::new(&OPEN_GROUND) };
    crowd.goes_to("beyond-working-out-crowd", [40.0, 0.0], json!([refused(1, told), committed(2)]), |_| ());
    // The same words where there is no way at all: fifteen of them stand in a ring round the place.
    let ring: [[f64; 2]; 15] = std::array::from_fn(|index| {
        let turn = index as f64 * std::f64::consts::TAU / 15.0;
        [40.0 + 10.5 * turn.cos(), 10.5 * turn.sin()]
    });
    let shut_in = Crowd::new(&ring);
    shut_in.goes_to("no-way-at-all", [40.0, 0.0], json!([refused(1, told), committed(2)]), |_| ());
}

/// A way may only be priced if what is left is enough to walk it. The dearest way there is to walk,
/// close under what its price may take, is walked to its end. Over one more patch it is refused
/// before the first step.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_way_that_can_be_priced_can_be_walked() {
    let told = "The rules can't find a way there. Choose a nearer spot.";
    let crowd = |mud| Crowd { walls: WALLS.to_vec(), unseen: true, mud, ..Crowd::new(&AMONG_WALLS) };
    crowd(10).goes_to("priced-and-walked", [40.0, 0.0], json!([committed(1)]), |directory| {
        assert_eq!(walked(directory).len(), 41);
    });
    crowd(11).goes_to("too-dear-to-price", [40.0, 0.0], json!([refused(1, told), committed(2)]), |_| ());
}

/// `body`, round, `radius` feet from its middle to its edge.
fn round_body(id: &str, at: [f64; 3], creature_type: &str, radius: f64) -> J {
    let mut round = body(id, at, creature_type);
    round["footprint"] = json!({"kind": "circle", "radius": radius});
    round
}

/// A round barrel: scenery, so it stays round. A move sorts the map's bodies by name, and it is the last.
fn barrel(at: [f64; 3]) -> J {
    let mut barrel = round_body("wooden-barrel", at, "object", 1.0);
    barrel["metadata"] = json!({"plane": "material", "is_object": true,
                                "player": {"label": "Barrel", "kind": "object"}});
    barrel
}

fn footprint(entity: usize, equals: J) -> J {
    json!({"subject": "state", "path": [LASTING, "spatial_scene", "entities", entity, "footprint"], "equals": equals})
}

fn square(half: f64) -> J {
    json!({"kind": "box", "half_extents": [half, half]})
}

/// A creature drawn round fights as a square of the same width, so it moves on a map with water, where a
/// round body can't. Where that square would reach into a neighbour or a wall, it's the largest square
/// inside the circle, so nobody overlaps and everybody can move. A round object stays round.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_round_creature_fights_as_a_square_of_the_same_width() {
    let solid = |id: &str, movement: &str, metadata: J, min: [f64; 3], max: [f64; 3]| {
        json!({"id": id, "map_id": "field", "active": true, "movement": movement, "visibility": "clear",
               "occupies_cells": false, "metadata": metadata,
               "volume": {"kind": "box", "min": min, "max": max},
               "destroyed": {"active": false, "movement": "passable", "visibility": "clear"}})
    };
    let water = json!({"plane": "material", "srd_water": {"kind": "water_body", "flow": "standing",
                       "body_category": "unknown", "terrain_flow_direction": [0, 0, 0]}});
    let pool = solid("pool", "passable", water, [30.0, -20.0, -20.0], [50.0, 20.0, 0.0]);
    let plain = json!({"plane": "material"});
    let wall = solid("wall", "blocking", plain, [1.5, 1.5, 0.0], [10.0, 10.0, 10.0]);
    #[expect(
        clippy::approx_constant,
        reason = "the ruleset's factor, just under 1/√2: the square stays inside"
    )]
    let inside = 2.0 * 0.7071;
    let away = [-50.0, 0.0, 0.0];
    // The wolf's place and what else stands there, half of Bram's width and of its own, and where each of them
    // walks. Bram is squared first, and beside him it's the wolf that doesn't fit.
    for (id, wolf_at, geometry, [bram, beast], walk, prowl) in [
        ("round-apart", away, vec![pool.clone()], [2.0, 2.0], [0, -10, 0], [-50, 10, 0]),
        ("round-beside", [3.6, 3.6, 0.0], vec![pool.clone()], [2.0, inside], [0, -2, 0], [4, 4, 0]),
        ("round-by-a-wall", away, vec![pool, wall], [inside, 2.0], [-10, 0, 0], [-50, 10, 0]),
    ] {
        let (fighter, state) = fighter_of_level(1);
        // The campaign knows its map has water.
        let mut lasting = rift_041_state();
        lasting["has_srd_water_body"] = json!(true);
        let mut scene = field(vec![
            round_body("bram", [0.0, 0.0, 0.0], "humanoid", 2.0),
            round_body("wolf-1", wolf_at, "beast", 2.0),
            barrel([0.0, -30.0, 0.0]),
        ]);
        scene["map"]["bounds"]["min"] = json!([-60, -60, -20]);
        scene["map"]["layers"][0]["min_elevation"] = json!(-20);
        scene["geometry"] = J::Array(geometry);
        let start = tool(
            "start_combat_encounter_entities",
            json!({"first_actor": "bram", "second_actor": "wolf-1", "first_surprised": false,
                   "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene]}),
        );
        let goes = |actor: &str, to: [i64; 3]| {
            tool("move_srd_scene_creature", json!({"actor_state": actor, "destination": to}))
        };
        let result = play(json!({
            "id": id, "description": "Creatures drawn round, on a map with a pool.", "covers": [],
            "initial_state": [{"key": "entities", "value": {"bram": state}}, {"key": "state", "value": lasting}],
            "participants": [fighter], "rolls": [d20(15), d20(5)],
            "steps": [
                step("I face the wolf and walk.", vec![wolf(), start, goes("bram", walk)], json!([
                    committed(1), footprint(0, square(bram)), footprint(1, square(beast)),
                    footprint(2, json!({"kind": "circle", "radius": 1.0})), committed(2), stands(0, json!(walk))
                ])),
                step("I wait.", vec![ends_the_turn(), goes("wolf-1", prowl), ends_the_turn()], json!([stands(1, json!(prowl))]))
            ]
        }));
        assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
    }
}

fn stands(entity: usize, at: J) -> J {
    json!({"subject": "state", "path": [LASTING, "spatial_scene", "entities", entity, "position"], "equals": at})
}

/// A fight 0.4.2 saved with round creatures goes on after the update, and they are square from the next
/// turn. Nobody is moved.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_042_fight_with_round_creatures_goes_on() {
    let (fighter, state) = fighter_of_level(1);
    let scene = field(vec![
        round_body("bram", [0.0, 0.0, 0.0], "humanoid", 2.0),
        round_body("wolf-1", [-50.0, 0.0, 0.0], "beast", 2.0),
        barrel([0.0, -30.0, 0.0]),
    ]);
    let round = |radius: f64| json!({"kind": "circle", "radius": radius});
    let [update, resume] = takes_the_update();
    let start = tool(
        "start_combat_encounter_entities",
        json!({"first_actor": "bram", "second_actor": "wolf-1", "first_surprised": false,
               "second_surprised": false, "tie_winner": "first", "combat_scenes": [scene]}),
    );
    let walk = tool("move_srd_scene_creature", json!({"actor_state": "bram", "destination": [0, 10, 0]}));
    let scenario = json!({
        "id": "round-saved-by-0-4-2", "covers": [],
        "description": "A 0.4.2 campaign takes the rules update in a fight between round creatures.",
        "initial_state": [{"key": "entities", "value": {"bram": state}},
                          {"key": "state", "value": rift_state("shipped-0.4.2")}],
        "participants": [fighter], "rolls": [d20(15), d20(5)],
        "steps": [
            step("I face the wolf.", vec![wolf(), start], json!([committed(1), footprint(0, round(2.0)), footprint(1, round(2.0))])),
            update,
            resume,
            step("I wait.", vec![
                ends_the_turn(), tool("take_dodge_action", json!({"actor": "wolf-1"})), ends_the_turn(),
            ], json!([
                committed(0), footprint(0, square(2.0)), footprint(1, square(2.0)), footprint(2, round(1.0)),
                stands(0, json!([0.0, 0.0, 0.0])), stands(1, json!([-50.0, 0.0, 0.0]))
            ])),
            step("I walk on.", vec![walk], json!([
                committed(0),
                stands(0, json!([0, 10, 0]))
            ]))
        ]
    });
    let live = |_: &Path| BundledSources::from_repository_root(&repository());
    let result = play_updating("shipped-0.4.2", scenario, live, passes_startup_check);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

// ---- What the queue answers, and what it then runs ----

/// A panel control with its selection, as the queue holds a step.
fn queue_step(surface: &str, action: &str, selection: J) -> J {
    json!({"source": {"kind": "panel", "surface_id": surface, "action_id": action}, "selection": selection})
}

fn on_the_sheet(action: &str, actor: &str) -> J {
    queue_step("dnd-character", action, json!({"actor": actor}))
}

fn on_the_map(action: &str, mut selection: J) -> J {
    selection["map_revision"] = json!(1);
    queue_step("srd-coordinate-map", action, selection)
}

fn walk(actor: &str, x: f64, y: f64) -> J {
    on_the_map("move-walk", json!({"actor": actor, "aim_point": [x, y, 0.0]}))
}

/// A scenario's saved campaign. Questions change nothing, so they share one open copy; each run of a
/// queue has a copy of its own.
struct SavedFight {
    directory: PathBuf,
    runtime: tokio::runtime::Runtime,
    copies: std::cell::Cell<usize>,
    asked: std::cell::OnceCell<OpenFight>,
}

/// An open copy of the saved campaign, deleted when it is dropped.
struct OpenFight {
    store: Option<sylvia_store::StoreHandle>,
    thread: Option<sylvia_store::StoreThread>,
    path: PathBuf,
    revision: i64,
}

impl OpenFight {
    fn store(&self) -> &sylvia_store::StoreHandle {
        self.store.as_ref().expect("the copy is open")
    }
}

impl Drop for OpenFight {
    fn drop(&mut self) {
        drop(self.store.take());
        if let Some(thread) = self.thread.take() {
            thread.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

impl SavedFight {
    fn of(directory: &Path) -> Self {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (copies, asked) = (std::cell::Cell::new(0), std::cell::OnceCell::new());
        Self { directory: directory.to_owned(), runtime, copies, asked }
    }

    /// A fresh copy of the campaign, its saved records first changed by `edit`.
    fn copy(&self, edit: impl FnOnce(&rusqlite::Connection)) -> OpenFight {
        let path = self.directory.join(format!("copy-{}.sqlite3", self.copies.get()));
        self.copies.set(self.copies.get() + 1);
        std::fs::copy(self.directory.join("campaign.sqlite3"), &path).unwrap();
        let opened = path.clone();
        let (store, thread) = sylvia_store::StoreHandle::spawn(move || {
            sylvia_store::AuthorityStore::open_for_application_owner(&opened, None)
        })
        .unwrap();
        // After the open, which checks the records against their own history.
        edit(&rusqlite::Connection::open(&path).unwrap());
        let head = self.runtime.block_on(sylvia_app::authority::snapshots::snapshot(&store, FIGHT)).unwrap();
        OpenFight { store: Some(store), thread: Some(thread), path, revision: head.state.revision }
    }

    /// Why each of `queue`'s steps can't be queued behind those before it, or `None` where it can.
    fn said(&self, queue: &[J]) -> Vec<Option<String>> {
        (0..queue.len()).map(|index| self.said_of_the_last(&queue[..=index])).collect()
    }

    /// The same for `queue`'s last step alone.
    fn said_of_the_last(&self, queue: &[J]) -> Option<String> {
        self.said_on(self.asked.get_or_init(|| self.copy(|_| {})), queue)
    }

    fn said_on(&self, fight: &OpenFight, queue: &[J]) -> Option<String> {
        use sylvia_app::authority::direct_actions::player_action_availability;
        let (step, ahead) = queue.split_last().unwrap();
        let (step, ahead) = (json!([step]), json!(ahead));
        let asked = player_action_availability(fight.store(), FIGHT, fight.revision, &step, &ahead);
        let answer = self.runtime.block_on(asked).unwrap();
        let result = &answer["results"][0];
        let reason = result["reason"].as_str().map(str::to_owned);
        assert_eq!(result["available"] == true, reason.is_none(), "{result:#}");
        reason
    }

    /// The same queue run whole: how each step ended (its status, then its error).
    fn ran(&self, queue: &[J]) -> Vec<(String, String)> {
        use sylvia_app::action_sequences::{
            compose_action_sequence, execute_action_sequence, ComposeRequest, ExecuteRequest,
        };
        let steps: Vec<J> = queue
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let mut step = step.clone();
                step["step_id"] = json!(format!("step-{index}"));
                step
            })
            .collect();
        let fight = self.copy(|_| {});
        let queue = self.runtime.block_on(async {
            let store = fight.store();
            let owner =
                sylvia_app::authority::sequence_owner::AuthoritySequences::new(store, "scenario-owner");
            let compose = ComposeRequest {
                campaign_id: FIGHT.into(),
                session_id: "scenario-session".into(),
                sequence_id: "queue".into(),
                expected_revision: J::from(fight.revision),
                steps: J::Array(steps),
                expected_version: J::from(0),
            };
            let composed = compose_action_sequence(&owner, &compose, false).await.unwrap();
            let execute = ExecuteRequest {
                campaign_id: FIGHT.into(),
                session_id: "scenario-session".into(),
                sequence_id: "queue".into(),
                expected_version: composed["version"].clone(),
                confirmation: composed["confirmation"].as_str().map(str::to_owned),
            };
            json!(execute_action_sequence(&owner, &execute, false).await.unwrap())
        });
        let text = |value: &J| value.as_str().unwrap_or_default().to_owned();
        let steps = queue["steps"].as_array().unwrap();
        steps.iter().map(|step| (text(&step["status"]), text(&step["error"]))).collect()
    }

    /// The queue can be built, and one Execute runs all of it.
    fn queues_and_runs(&self, queue: &[J]) {
        assert_eq!(self.said(queue), vec![None; queue.len()], "{queue:#?}");
        let ran = self.ran(queue);
        assert!(ran.iter().all(|(status, _)| status == "committed"), "{ran:?} for {queue:#?}");
    }
}

/// The scenario runner's one campaign.
const FIGHT: &str = "scenario-campaign";

/// `who`'s turn in a fight with a wolf at `wolf` (feet) and `more` bodies on the map, after `first`
/// has run from the queue; `then` asks the saved fight. Another shard may play it.
fn in_a_saved_fight(
    id: &str,
    who: (J, J),
    wolf_at: [f64; 3],
    more: Vec<J>,
    first: Vec<J>,
    rolls: Vec<J>,
    then: impl FnOnce(&SavedFight),
) {
    let (character, state) = who;
    let name = character["id"].as_str().unwrap().to_owned();
    let mut bodies = vec![body(&name, [0.0, 0.0, 0.0], "humanoid"), body("wolf-1", wolf_at, "beast")];
    bodies.extend(more);
    let mut steps = vec![json!({"kind": "gm_turn", "message": "A wolf charges.", "replies": [
        sturdy_wolf(),
        tool("start_combat_encounter_entities", json!({
            "first_actor": name, "second_actor": "wolf-1", "first_surprised": false,
            "second_surprised": false, "tie_winner": "first", "combat_scenes": [field(bodies)]})),
        {"kind": "narration", "text": "The wolf comes on fast."}
    ], "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}]})];
    if !first.is_empty() {
        let first: Vec<J> = first
            .into_iter()
            .enumerate()
            .map(|(index, mut step)| {
                step["step_id"] = json!(format!("first-{index}"));
                step
            })
            .collect();
        steps.push(json!({"kind": "action_sequence", "steps": first, "expect": [
            {"subject": "receipt", "path": ["status"], "equals": "completed"}]}));
    }
    let mut all_rolls = vec![json!({"sides": 20, "value": 15}), json!({"sides": 20, "value": 5})];
    all_rolls.extend(rolls);
    let result = play_then(
        json!({"id": id, "description": "What the queue answers and then runs.", "covers": [],
               "initial_state": [{"key": "entities", "value": {(name): state}}],
               "participants": [character], "rolls": all_rolls, "steps": steps}),
        |directory| {
            passes_startup_check(directory);
            then(&SavedFight::of(directory));
        },
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

fn bram() -> (J, J) {
    ready_member("last-cart-through", 0, "bram", None)
}

/// "Use this set" is off for a set that holds no weapon, and says why. Behind a queued Equip that
/// puts one in it, it can be queued, and both run.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_set_that_holds_no_weapon_cannot_be_used() {
    let empty = "This set has no main-hand weapon. Choose one and press Equip first.";
    let uses = |set: &str| queue_step("dnd-inventory", &format!("activate-{set}"), json!({"actor": "bram"}));
    let (fighter, mut state) = bram();
    state["inventory"].as_array_mut().unwrap().push(json!("dart"));
    state["inventory_quantities"]["dart"] = json!(1);
    state["weapon_sets"]["ranged"] = json!({"main_hand": null, "off_hand": null});
    let far = [30.0, 0.0, 0.0];
    in_a_saved_fight("empty-set", (fighter, state), far, vec![], vec![], vec![], |fight| {
        let equips = queue_step(
            "dnd-inventory",
            "prepare-ranged",
            json!({"actor": "bram", "declared_action": [
                {"set_name": "ranged", "main_hand": "dart", "off_hand": ""}]}),
        );
        assert_eq!(fight.said(&[uses("ranged")]), [Some(empty.to_owned())]);
        assert_eq!(fight.said(&[uses("melee")]), [None]);
        let both = [equips, uses("ranged")];
        assert_eq!(fight.said(&both), [None, None]);
        let ran = fight.ran(&both);
        assert_eq!((ran[0].0.as_str(), ran[1].0.as_str()), ("committed", "committed"), "{ran:?}");
    });
    // Saved sets that don't name this one at all.
    let (fighter, mut state) = bram();
    state["weapon_sets"].as_object_mut().unwrap().remove("ranged");
    in_a_saved_fight("no-ranged-set", (fighter, state), far, vec![], vec![], vec![], |fight| {
        assert_eq!(fight.said(&[uses("ranged")]), [Some(empty.to_owned())]);
        assert_eq!(fight.said(&[uses("melee")]), [None]);
    });
}

/// What a queued step gives counts for the steps behind it: a Dash's movement for the next move, a
/// Cunning Dash's the same, and an Action Surge's action for whatever takes one.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn what_a_queued_step_gives_counts_for_the_steps_behind_it() {
    let far = [30.0, 0.0, 0.0];
    in_a_saved_fight("queue-dash", bram(), far, vec![], vec![], vec![], |fight| {
        let dash = on_the_map("dash", json!({"actor": "bram"}));
        fight.queues_and_runs(&[walk("bram", 0.0, 25.0), dash.clone(), walk("bram", 0.0, 50.0)]);
        // The Dash is what opens it, and it opens no more than it gives.
        let short = Some("The creature does not have enough movement remaining.".to_owned());
        assert_eq!(fight.said(&[walk("bram", 0.0, 25.0), walk("bram", 0.0, 50.0)]), [None, short.clone()]);
        fight.queues_and_runs(&[walk("bram", 0.0, 25.0), dash.clone(), walk("bram", 0.0, 55.0)]);
        let too_far = [walk("bram", 0.0, 25.0), dash.clone(), walk("bram", 40.0, 45.0)];
        assert_eq!(fight.said(&too_far), [None, None, short]);
        // Going back costs movement too.
        let back = fight.said(&[walk("bram", 0.0, 25.0), walk("bram", 0.0, 0.0)]);
        assert_eq!(
            back[1].as_deref(),
            Some("The creature does not have enough movement remaining after the steps already queued.")
        );
        let surge = on_the_sheet("action-surge", "bram");
        let dodge = on_the_map("dodge", json!({"actor": "bram"}));
        let spent = fight.said(&[dash.clone(), dodge.clone()]);
        assert!(spent[1]
            .as_deref()
            .is_some_and(|reason| reason.ends_with("after the steps already queued.")));
        fight.queues_and_runs(&[dash, surge, dodge]);
    });
    in_a_saved_fight("queue-cunning-dash", pip(), far, vec![], vec![], vec![], |fight| {
        fight.queues_and_runs(&[
            walk("pip", 0.0, 25.0),
            on_the_sheet("cunning-dash", "pip"),
            walk("pip", 0.0, 50.0),
        ]);
    });
}

/// With the turn's attack made, an attack can wait behind a queued Action Surge, and one Execute
/// runs both.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_attack_waits_behind_a_queued_action_surge() {
    let attack = on_the_map("attack-melee-strength", json!({"actor": "bram", "target": "wolf-1"}));
    let rolls = vec![json!({"sides": 20, "value": 2})];
    let beside = [5.0, 0.0, 0.0];
    let first = vec![attack.clone()];
    in_a_saved_fight("queue-surge-attack", bram(), beside, vec![], first, rolls, |fight| {
        let spent = fight.said_of_the_last(std::slice::from_ref(&attack));
        assert!(spent.as_deref().is_some_and(|reason| reason.contains(" left")), "{spent:?}");
        fight.queues_and_runs(&[on_the_sheet("action-surge", "bram"), attack.clone()]);
    });
}

/// Every queue of up to three of a fighter's steps that don't roll: what the options say can wait
/// there then runs, and what they refuse is refused when it runs. Left out, because nobody can know
/// what they leave before they run: steps that roll (attacks, Second Wind, a spell with dice), steps
/// that ask for a choice, and steps that hand the decision to someone else (a move past a creature
/// that may react, the turn's end); and a change of weapon set, which only its cost is counted for.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn the_options_and_the_run_agree_on_every_queue_that_does_not_roll() {
    in_a_saved_fight("queue-agrees", bram(), [30.0, 0.0, 0.0], vec![], vec![], vec![], |fight| {
        let steps = [
            ("walk 25", walk("bram", 0.0, 25.0)),
            ("walk 50", walk("bram", 0.0, 50.0)),
            ("walk back", walk("bram", 0.0, 0.0)),
            ("dash", on_the_map("dash", json!({"actor": "bram"}))),
            ("surge", on_the_sheet("action-surge", "bram")),
            ("dodge", on_the_map("dodge", json!({"actor": "bram"}))),
        ];
        let (mut queues, mut refused) = (vec![Vec::new()], 0);
        let (mut run, mut disagree) = (0, Vec::new());
        for length in 1..=3 {
            let mut longer = Vec::new();
            for queue in &queues {
                for index in 0..steps.len() {
                    let next: Vec<usize> = [queue.as_slice(), &[index]].concat();
                    let named: Vec<&str> = next.iter().map(|&step| steps[step].0).collect();
                    let queue: Vec<J> = next.iter().map(|&step| steps[step].1.clone()).collect();
                    let said = fight.said_of_the_last(&queue);
                    refused += usize::from(said.is_some());
                    // A queue that grows is run when it is whole; its first steps run with it.
                    if said.is_some() || length == 3 {
                        run += 1;
                        let ran = fight.ran(&queue);
                        let last = &ran[length - 1];
                        if ran[..length - 1].iter().any(|(status, _)| status != "committed")
                            || (last.0 == "committed") != said.is_none()
                        {
                            disagree.push(format!("{named:?}: said {said:?}, ran {ran:?}"));
                        }
                    }
                    if said.is_none() {
                        longer.push(next);
                    }
                }
            }
            queues = longer;
        }
        println!("{run} queues run, {refused} refused by the options");
        assert!(run > 50 && refused > 10, "{run} run, {refused} refused");
        assert!(disagree.is_empty(), "{} disagree:\n{}", disagree.len(), disagree.join("\n"));
    });
}

/// `key`'s saved value (`state`, `entities` or `combat`), changed in a copy of the campaign.
fn change_saved(connection: &rusqlite::Connection, key: &str, change: impl FnOnce(&mut J)) {
    let read = "SELECT value_json FROM campaign_state WHERE state_key = ?1";
    use sylvia_base::json::{dumps, Dump};
    let saved: Vec<u8> =
        connection.query_row(read, [key], |row| Ok(row.get_ref(0)?.as_bytes().unwrap().to_vec())).unwrap();
    let mut value: J = serde_json::from_slice(&saved).unwrap();
    change(&mut value);
    let changed = connection
        .execute(
            "UPDATE campaign_state SET value_json = ?1 WHERE state_key = ?2",
            rusqlite::params![dumps(&value, Dump::CANONICAL), key],
        )
        .unwrap();
    assert_eq!(changed, 1);
}

/// Nothing the player doesn't know shows in what a queue refuses or allows: not a creature hidden on
/// the way, not a trap there, and not whether the wolf he can see still has its Reaction. Each
/// queue is asked with the thing there and without it, and answers the same.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_queue_never_tells_what_the_player_does_not_know() {
    let beside = [5.0, 0.0, 0.0];
    in_a_saved_fight("queue-tells-nothing", bram(), beside, vec![], vec![], vec![], |fight| {
        let (dash, surge, dodge) = (
            on_the_map("dash", json!({"actor": "bram"})),
            on_the_sheet("action-surge", "bram"),
            on_the_map("dodge", json!({"actor": "bram"})),
        );
        let away = walk("bram", 0.0, 25.0);
        let attack = on_the_map("attack-melee-strength", json!({"actor": "bram", "target": "wolf-1"}));
        let queues = [
            vec![away.clone(), walk("bram", 0.0, 50.0)],
            vec![away.clone(), walk("bram", 0.0, 0.0)],
            vec![away.clone(), dash.clone(), walk("bram", 0.0, 50.0), walk("bram", 0.0, 40.0)],
            vec![away.clone(), dash.clone(), walk("bram", 0.0, -20.0)],
            vec![away.clone(), dash, surge, dodge.clone()],
            vec![away, dodge, attack],
        ];
        let hidden = |id: &str, at: [f64; 3]| {
            let mut hidden = body(id, at, "beast");
            hidden["metadata"].as_object_mut().unwrap().remove("player");
            hidden
        };
        let a_lurker = fight.copy(|connection| {
            change_saved(connection, "entities", |entities| {
                entities["lurker"] = entities["wolf-1"].clone();
            });
            change_saved(connection, "state", |state| {
                let bodies = state["spatial_scene"]["entities"].as_array_mut().unwrap();
                bodies.push(hidden("lurker", [5.0, 15.0, 0.0]));
                bodies.push(hidden("lurker-in-the-way", [0.0, 35.0, 0.0]));
            });
        });
        let a_trap = fight.copy(|connection| {
            change_saved(connection, "state", |state| {
                let trap = json!({"id": "trap", "map_id": "field", "metadata": {"hazard": true},
                                  "shape": {"kind": "box", "min": [-5, 10, 0], "max": [5, 20, 5]}});
                state["spatial_scene"]["zones"].as_array_mut().unwrap().push(trap);
                let pit = json!({"id": "pit", "map_id": "field", "metadata": {}, "active": true,
                                 "movement": "blocking", "visibility": "opaque",
                                 "volume": {"kind": "box", "min": [-20, 28, 0], "max": [20, 30, 5]},
                                 "destroyed": {"active": false, "movement": "passable",
                                               "visibility": "clear"}});
                state["spatial_scene"]["geometry"].as_array_mut().unwrap().push(pit);
            });
        });
        let no_reaction = fight.copy(|connection| {
            change_saved(connection, "entities", |entities| {
                assert_eq!(entities["wolf-1"]["reaction_available"], true);
                entities["wolf-1"]["reaction_available"] = json!(false);
            });
        });
        let unknown = [("a hidden creature", a_lurker), ("a trap", a_trap), ("its Reaction", no_reaction)];
        for queue in &queues {
            for length in 1..=queue.len() {
                let known = fight.said_of_the_last(&queue[..length]);
                for (what, there) in &unknown {
                    assert_eq!(fight.said_on(there, &queue[..length]), known, "{what}: {queue:#?}");
                }
            }
        }
        // The wolf does react: the first move of each of these stops for it when it runs.
        assert_eq!(fight.said(&queues[1])[0], None);
        let ran = fight.ran(&queues[1]);
        assert_eq!((ran[0].0.as_str(), ran[1].0.as_str()), ("committed", "pending"));
    });
}

/// A spell cast by the GM's call for Neri, with every component at hand.
fn neri_casts(spell: &str, slot: &str, extra: J) -> J {
    let mut arguments = json!({"spell": spell, "caster": "neri", "caster_state": "neri", "slot_resource": slot,
        "verbal_component_available": true, "somatic_component_available": true,
        "material_component_available": true, "material_item_ids": ["lute"]});
    arguments.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    tool("cast_spell", arguments)
}

/// Neri faces one creature of `kind` 10 ft away, on her turn; `replies` are the GM's calls after
/// the fight starts, the first of them call 2. `throws` are the d20s after both Initiative rolls.
fn turn_ends(id: &str, bard: (J, J), kind: &str, hp: i64, replies: Vec<J>, throws: Vec<J>, expect: J) {
    let mut creature = wolf();
    creature["arguments"]["creature_type"] = json!(kind);
    creature["arguments"]["hit_points"] = json!(hp);
    let (member, state) = bard;
    let mut calls = vec![
        creature,
        tool(
            "start_combat_encounter_entities",
            json!({"first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                   "second_surprised": false, "tie_winner": "first",
                   "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                body("wolf-1", [10.0, 0.0, 0.0], kind)])]}),
        ),
    ];
    calls.extend(replies);
    calls.push(json!({"kind": "narration", "text": "The moment passes."}));
    let mut rolls = rolled(20, &[15, 5]);
    rolls.extend(throws);
    let result = play(json!({
        "id": id, "description": "A creature's turn ends with an effect on it.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"neri": state}}],
        "participants": [member], "rolls": rolls,
        "steps": [{"kind": "gm_turn", "message": "I cast my spell.", "replies": calls, "expect": expect}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Row `row` of the `part` of the card that call `index` showed.
fn card_part(index: usize, part: &str, row: usize, label: &str, value: J) -> J {
    let equals = json!({"label": label, "value": value, "emphasis": false});
    json!({"subject": "tool_results", "path": [index, "result", "result", "result_card", part, row],
           "equals": equals})
}

/// The End of turn card of call `index`: how many throws it counts, and each one listed once, as
/// (caption, die, modifier), with Wolf and `spell` beside them.
fn throws_shown(index: usize, throws: &[(&str, &str, i64, i64)]) -> Vec<J> {
    let rows: Vec<J> = throws
        .iter()
        .map(|(spell, words, roll, modifier)| {
            json!({"label": format!("Wolf · {spell}"), "value": words, "emphasis": false,
                   "equation": {"die_sides": 20, "roll": roll, "modifier": modifier, "total": roll + modifier}})
        })
        .collect();
    let card = |key: &str, equals: J| {
        json!({"subject": "tool_results", "path": [index, "result", "result", "result_card", key],
               "equals": equals})
    };
    vec![
        card("title", json!("End of turn")),
        card_part(index, "summary", 0, "Saving throws", json!(throws.len())),
        card("details", json!(rows)),
        card("equations", json!(rows)),
    ]
}

/// The effects the card of call `index` says ended.
fn ended(index: usize, row: usize, effects: &str) -> J {
    card_part(index, "summary", row, "Ended", json!(effects))
}

/// The wolf shakes off Sleep at the end of its turn: one throw, listed once, and the closed card
/// names the spell that ended.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_that_shakes_off_sleep_shows_one_throw() {
    let mut expect =
        throws_shown(4, &[("Sleep", "Wisdom saving throw · DC 13 · success. Sleep ends.", 14, 1)]);
    expect.push(ended(4, 1, "Sleep (saving throw succeeded)"));
    expect.push(card_part(4, "summary", 2, "Creature", json!("Wolf")));
    expect.push(card_part(4, "summary", 3, "Conditions after", json!("None")));
    turn_ends(
        "turn-end-sleep-ends",
        rift_member(0, "neri", None),
        "beast",
        11,
        vec![
            neri_casts("sleep", "spell_slot_1", json!({"environment_origin": [15, 0, 0]})),
            ends_the_turn(),
            ends_the_turn(),
        ],
        rolled(20, &[3, 14]),
        J::Array(expect),
    );
}

/// The wolf fails Sleep's second throw: it falls asleep, and nothing has ended.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_creature_that_fails_sleep_again_falls_asleep() {
    let mut expect =
        throws_shown(4, &[("Sleep", "Wisdom saving throw · DC 13 · failure. Falls asleep.", 4, 1)]);
    expect.push(card_part(4, "summary", 1, "Creature", json!("Wolf")));
    turn_ends(
        "turn-end-sleep-holds",
        rift_member(0, "neri", None),
        "beast",
        11,
        vec![
            neri_casts("sleep", "spell_slot_1", json!({"environment_origin": [15, 0, 0]})),
            ends_the_turn(),
            ends_the_turn(),
        ],
        rolled(20, &[3, 4]),
        J::Array(expect),
    );
}

/// Hold Person holds through one turn's end and ends at the next one.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn hold_person_shows_each_throw_until_it_ends() {
    let mut expect = throws_shown(
        4,
        &[("Hold Person", "Wisdom saving throw · DC 13 · failure. Hold Person continues.", 4, 1)],
    );
    expect.extend(throws_shown(
        6,
        &[("Hold Person", "Wisdom saving throw · DC 13 · success. Hold Person ends.", 14, 1)],
    ));
    expect.push(ended(6, 1, "Hold Person (saving throw succeeded)"));
    let held = NeriCast::new("hold_person", "cast-group", "spell_slot_2", json!({}));
    turn_ends(
        "turn-end-hold-person",
        held.caster(None),
        "humanoid",
        11,
        vec![
            neri_casts(
                "hold_person",
                "spell_slot_2",
                json!({"targets": ["wolf-1"], "targets_max_distance": 10, "caster_can_see_all_targets": true,
                       "all_targets_have_clear_path": true, "material_item_ids": ["component_pouch"]}),
            ),
            ends_the_turn(),
            ends_the_turn(),
            ends_the_turn(),
            ends_the_turn(),
        ],
        rolled(20, &[3, 4, 14]),
        J::Array(expect),
    );
}

/// Two effects end on one turn: two throws, each listed once, and the closed card names both.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn two_effects_at_one_turn_end_show_two_throws() {
    let mut expect = throws_shown(
        7,
        &[
            (
                "Blindness/Deafness",
                "Constitution saving throw · DC 13 · success. Blindness/Deafness ends.",
                15,
                1,
            ),
            ("Sleep", "Wisdom saving throw · DC 13 · success. Sleep ends.", 14, 1),
        ],
    );
    expect.push(ended(7, 1, "Blindness/Deafness (saving throw succeeded), Sleep (saving throw succeeded)"));
    let blinds = NeriCast::new("blindness_deafness", "cast-group", "spell_slot_2", json!({}));
    turn_ends(
        "turn-end-two-effects",
        blinds.caster(None),
        "beast",
        11,
        vec![
            neri_casts(
                "blindness_deafness",
                "spell_slot_2",
                json!({"targets": ["wolf-1"], "blinded_targets": ["wolf-1"], "deafened_targets": [],
                       "targets_max_distance": 10, "caster_can_see_all_targets": true,
                       "all_targets_have_clear_path": true, "material_item_ids": []}),
            ),
            ends_the_turn(),
            ends_the_turn(),
            neri_casts("sleep", "spell_slot_1", json!({"environment_origin": [15, 0, 0]})),
            ends_the_turn(),
            ends_the_turn(),
        ],
        rolled(20, &[3, 4, 3, 15, 14]),
        J::Array(expect),
    );
}

/// Insect Plague's throw at a turn's end stands on the card once, with its damage under it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn insect_plague_shows_its_turn_end_throw_once() {
    let plague = NeriCast::new("insect_plague", "cast-point", "spell_slot_5", json!({}));
    let mut dice = rolled(20, &[15]);
    dice.extend(rolled(10, &[1, 1, 1, 1]));
    dice.extend(rolled(20, &[4]));
    dice.extend(rolled(10, &[2, 2, 2, 2]));
    turn_ends(
        "turn-end-insect-plague",
        plague.caster(None),
        "beast",
        60,
        vec![
            neri_casts(
                "insect_plague",
                "spell_slot_5",
                json!({"environment_origin": [25, 0, 0], "material_item_ids": ["component_pouch"]}),
            ),
            ends_the_turn(),
            ends_the_turn(),
        ],
        dice,
        json!([
            card_part(4, "summary", 0, "Saving throws", json!(1)),
            {"subject": "tool_results", "path": [4, "result", "result", "result_card", "details", 0, "label"],
             "equals": "Wolf · Insect Plague"},
            {"subject": "tool_results", "path": [4, "result", "result", "result_card", "details", 1, "value"],
             "equals": "Insect Plague · raw piercing damage dice · applied 8 after save and defenses"},
            {"subject": "tool_results", "path": [4, "result", "result", "result_card", "details", 1, "equation", "total"],
             "equals": 8},
        ]),
    );
}

/// A Stunned creature fails a Dexterity throw without rolling. No spell in SRD Lite repeats one at a turn's
/// end, so the effect is a saved one: the row says that it failed, and never that it succeeded.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn a_throw_failed_without_a_roll_says_so_at_the_turns_end() {
    let (member, mut state) = rift_member(0, "neri", None);
    let held = json!({"conditions": ["stunned"], "timed_condition_source_ids": ["tc01"],
                      "timed_condition_unowned_stunned": false});
    state.as_object_mut().unwrap().extend(held.as_object().unwrap().clone());
    let hold = json!({"installed": true, "spell_id": "power_word_stun", "target_state_id": "neri",
                      "condition": "stunned", "save_ability": "dexterity", "save_dc": 13,
                      "repeat_save_timing": "end_of_target_turn", "control_profile": "none",
                      "started_tick": 0, "sequence": 1});
    let start = json!({"first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                       "second_surprised": false, "tie_winner": "first",
                       "combat_scenes": [field(vec![body("neri", [0.0, 0.0, 0.0], "humanoid"),
                                                    body("wolf-1", [10.0, 0.0, 0.0], "beast")])]});
    let result = play(json!({
        "id": "turn-end-automatic-failure", "covers": [],
        "description": "A Stunned bard's turn ends with a Dexterity throw to repeat.",
        "initial_state": [
            {"key": "entities", "value": {"neri": state}},
            {"key": "state", "value": {"lasting_tick": 0, "lasting_serial": 1,
                "timed_condition_sources": {"tc01": hold}, "timed_condition_active_target_ids": ["neri"]}}
        ],
        "participants": [member], "rolls": rolled(20, &[15, 5]),
        "steps": [{"kind": "gm_turn", "message": "I reel.", "replies": [
            wolf(), tool("start_combat_encounter_entities", start), ends_the_turn(), ends_the_turn(),
            {"kind": "narration", "text": "The moment passes."}],
            "expect": [card_part(2, "details", 0, "Neri Vale · Power Word Stun",
                                 json!("Automatic failure. No roll. Power Word Stun continues."))]}]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// The wolf hid before Sleep reached it: the player is shown no card when it shakes the spell off,
/// and the GM is told what ended and that the player doesn't know.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn an_unseen_creatures_turn_end_shows_the_player_nothing() {
    turn_ends(
        "turn-end-unseen",
        rift_member(0, "neri", None),
        "beast",
        11,
        vec![
            ends_the_turn(),
            wolf_takes(
                "hide_srd_action",
                json!({"heavily_obscured": true, "cover": "none", "outside_enemy_line_of_sight": true,
                       "enemy_within_5_feet": false, "circumstantial_modifier": 0, "advantage": false,
                       "disadvantage": false}),
            ),
            ends_the_turn(),
            neri_casts("sleep", "spell_slot_1", json!({"environment_origin": [15, 0, 0]})),
            ends_the_turn(),
            ends_the_turn(),
        ],
        rolled(20, &[18, 3, 14]),
        json!([
            {"subject": "tool_results", "path": [7, "result", "result", "result_card"], "equals": null},
            {"subject": "tool_results", "path": [7, "result", "result", "narrative_directives", 0, "style"],
             "equals": "system"},
        ]),
    );
}
