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
                "ENTITY {id} saves={} type={} hp={} reaction={}",
                entity["saving_throw_modifiers"],
                entity["creature_type"],
                entity["hp"],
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
    result
}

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
/// generic `tool_execution_failed` ("Mapping key 'wisdom' is unavailable"), a #291 accept-then-fail.
#[test]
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

/// #276: walls (and a zone) without `occupies_cells` and `metadata` start the fight. Before
/// 0.3.30 the scene failed deep inside `spatial_query` ("Spatial object uses a closed schema at
/// $.geometry[0]") and the GM got the generic `tool_execution_failed`. The package now fills
/// `occupies_cells` (the engine's own default, true) and `metadata` ({}) before the scene is
/// admitted.
#[test]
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
                tool("take_dodge_action", json!({"actor": "neri", "actor_state": "neri"})),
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

/// #276: a wall without its volume is refused before initiative (the scripted dice allow no
/// roll), and the refusal names the field instead of the generic `tool_execution_failed`: the
/// typed `combat_scenes` schema lets the host's input check name the path.
#[test]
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

/// #326: a failed Dissonant Whispers save spends the target's Reaction, and it moves as far from
/// the caster as its Speed allows (SRD 5.2.1). Before 0.3.30 the wolf took the damage and stayed
/// beside the bard. Now the failed save owes a retreat: the GM starts it, moves the wolf with the
/// ordinary scene movement (so Opportunity Attacks apply), and finishes it; the bard's turn then
/// resumes (here, to end the fight).
#[test]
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

/// #326: the owed retreat comes first. Ending the bard's turn before it is refused, and the
/// retreat can't stop short while the wolf has Speed left and a route away; each refusal says
/// what is missing.
#[test]
fn the_owed_retreat_comes_before_the_turn_goes_on() {
    let result = whispers_fight(
        "whispers-retreat-first",
        wolf(),
        10.0,
        failed_save([2, 3, 4]),
        vec![
            tool("end_combat_turn", json!({})),
            retreat("begin_srd_reaction_retreat"),
            wolf_moves_to(30.0),
            retreat("finish_srd_reaction_retreat"),
            wolf_moves_to(50.0),
            retreat("finish_srd_reaction_retreat"),
            ends_the_fight(),
        ],
        json!([
            {"subject": "receipt", "path": ["status"], "equals": "committed"},
            {"subject": "tool_results", "path": [4, "result", "reason"],
             "equals": "Finish the forced Dissonant Whispers retreat (begin_srd_reaction_retreat, then \
                        finish_srd_reaction_retreat) before ending the turn."},
            {"subject": "tool_results", "path": [7, "result", "reason"],
             "equals": "The retreating creature must move its full Speed away from the caster, and it has \
                        movement left. If the safest route away ends sooner, pass route_ended true."},
            {"subject": "tool_results", "path": [9, "result", "status"], "equals": "action_committed"},
            {"subject": "state", "path": [LASTING, "reaction_retreat"], "equals": null},
            {"subject": "tool_results", "path": [10, "result", "status"], "equals": "action_committed"}
        ]),
    );
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// #326: the retreating wolf leaves the bard's reach and provokes her Opportunity Attack, which
/// drops it. The retreat then ends where it fell, and the bard's turn resumes. Before 0.3.30 a
/// character never had the Opportunity Attack Reaction (#695).
#[test]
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
            tool("complete_srd_coordinate_movement", json!({"continue_movement": false})),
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

/// #326: ending the fight while a retreat is owed releases it.
#[test]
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

/// #326: a wolf that already spent its Reaction (on an Opportunity Attack as the bard stepped
/// back) owes no retreat after failing its save; the damage still applies.
#[test]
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

/// #326: a target with Speed 0 can't move, so no retreat is owed and its Reaction is kept; the
/// damage still applies.
#[test]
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
