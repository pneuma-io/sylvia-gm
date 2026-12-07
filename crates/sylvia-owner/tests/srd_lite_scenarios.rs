//! SRD Lite played through the production session loop: scripted GM turns (tool calls and
//! narration) on a campaign with a ready party, the bundled SRD Lite installed exactly as it
//! ships, through the Builder's scenario runner (`run_scenario`, the owner's `scenario_owner`).
//!
//! Each scenario reproduces a play problem a release fight found, and states what the engine
//! must do instead (#291's instances: #325 and the rest). The party is the shipped Rift
//! Awakening party, built as a ready campaign builds it (`verify_initial_character_state` over
//! the Character File's state).

use serde_json::{json, Value as J};
use std::path::{Path, PathBuf};
use sylvia_agent::builder::ruleset_tests::run_scenario;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::initial_character_state::verify_initial_character_state;
use sylvia_base::JsonMap;
use sylvia_owner::ruleset_test_worker::scenario_owner;

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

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
    }
    if let Ok(entities) = connection.query_row(
        "SELECT value_json FROM campaign_state WHERE state_key = 'entities'",
        [],
        |row| row.get::<_, String>(0),
    ) {
        let entities: J = serde_json::from_str(&entities).unwrap_or(J::Null);
        for (id, entity) in entities.as_object().into_iter().flatten() {
            lines.push(format!(
                "ENTITY {id} saves={} type={}",
                entity["saving_throw_modifiers"], entity["creature_type"]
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
            "COMBAT phase={} actor={} kind={} can_act={} prepared={} action_available={}",
            combat["phase"],
            combat["active_actor"],
            combat["active_actor_kind"],
            combat["active_actor_can_act"],
            combat["active_actor_prepared_spells"],
            combat["action_available"]
        ));
    }
    let mut messages = connection
        .prepare("SELECT kind, content_json FROM agent_session_messages ORDER BY session_id, sequence")
        .unwrap();
    for row in messages.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).unwrap()
    {
        let (kind, content) = row.unwrap();
        lines.push(clip(format!("MESSAGE {kind} {content}")));
    }
    lines
}

/// Scenarios run one at a time: the scripted dice are installed process-wide.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Run one scenario on the bundled SRD Lite; the runner's whole result.
fn play(scenario: J) -> JsonMap {
    play_then(scenario, |_| {})
}

/// [`play`], then `saved` reads the scenario's campaign database before it is deleted.
fn play_then(scenario: J, saved: impl FnOnce(&Path)) -> JsonMap {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&repository()));
    let archive = bundled.bundled_srd_archive().unwrap();
    let scenario = scenario.as_object().unwrap().clone();
    let name = scenario["id"].as_str().unwrap().to_owned();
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
    result
}

/// The startup integrity check of the scenario's saved campaign, as the owner runs it on open.
fn passes_startup_check(directory: &Path) {
    let connection = rusqlite::Connection::open(directory.join("campaign.sqlite3")).unwrap();
    sylvia_store::stored::verify_stored_authority(&connection).expect("the saved campaign opens");
}

const ENTITIES: &str = "sylvia.srd-lite.bg3.entities";

fn passed(result: &JsonMap) -> bool {
    result.get("status") == Some(&json!("passed"))
}

/// The harness itself on the shipped SRD Lite: a ready-party fight starts, the engine begins the
/// bard's turn, and her declared Dodge resolves it.
#[test]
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
                tool("take_dodge_action", json!({"actor": "neri", "actor_state": "neri"})),
                {"kind": "narration", "text": "Neri keeps her guard up."}
            ],
            "expect": [{"subject": "receipt", "path": ["status"], "equals": "committed"}]
        }]
    });
    let result = play(scenario);
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// #325: Sleep (a creature-area spell) at a point beside a wolf, with the ready party's bard on
/// the map. The party's characters have no saved `creature_type`, and every attempt in the
/// 0.4.1 release fights was refused with "Cone creature proxy needs its actual typed mechanics
/// actor". The cast must begin, and its window complete.
#[test]
#[ignore = "#325: fixed in the SRD Lite 0.3.30 integration branch, which removes this"]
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

/// #686: the same Sleep, with the bard as the player character. Starting the fight leaves her
/// declared intent pending, so the GM is offered only the tools that resolve it; casting must be
/// among them.
#[test]
#[ignore = "#686: fixed in the SRD Lite 0.3.30 integration branch, which removes this"]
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

/// A GM turn that opens the companion bard's Vicious Mockery window (`action-1`) at the wolf and
/// is stopped there (`stopped`: true, or "0.4.1" for owners before #779), then `after`.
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

/// #779: Stop Session after the GM's turn committed a cast leaves no Retry for the stopped turn,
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

/// #779: a campaign an older owner stopped after a committed cast still offers Retry for its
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
