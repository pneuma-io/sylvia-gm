//! An action the rules could not carry out, played through the production session loop with a scripted
//! Game Master (`run_scenario`, the owner's `scenario_owner`) on a small made-up Ruleset: the story
//! knows the player's own press from the Game Master's step.

use serde_json::{json, Value as J};
use std::path::PathBuf;
use sylvia_agent::builder::ruleset_tests::run_scenario;
use sylvia_app::authority::player_projection::player_projection;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_domain::authority::PlayerProjectionKind;
use sylvia_owner::ruleset_test_worker::scenario_owner;
use sylvia_store::{AuthorityStore, StoreHandle};

/// A scratch folder, removed afterwards.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("sylvia-{name}-{}", std::process::id()));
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

fn action(name: &str, family: &str) -> J {
    json!({
        "name": name, "family": family, "description": "Work the winch.", "configure": {},
        "capability": "example.winch.crew", "state_predicates": [], "turn_statuses": ["open"],
        "writers": ["dm"], "reference_availability": "included",
        "gameplay_resolution": "engine_family", "deterministic_part": null, "gm_part": null
    })
}

/// A winch with a mistake in its rules: they take one from a load that is written in words.
fn archive() -> Vec<u8> {
    let who = json!([{"name": "hand", "type": "entity_id", "source": "choice", "resolve": "entity", "kind": "hand"}]);
    let source = json!({
        "format": 1, "id": "example.winch", "version": "1.0.0", "label": "Winch", "publisher": "Tests",
        "mechanic_families": {
            "haul": {"parameters": who, "pre_conditions": [],
                "effects": [{"decrement": {"field": "state.load", "amount": 1}}],
                "narrative": {"success": "The load rises."}},
            "rest": {"parameters": who, "pre_conditions": [],
                "effects": [{"set": {"field": "state.load", "value": "1"}}],
                "narrative": {"success": "The load sinks."}}
        },
        "public_actions": [action("haul_the_load", "haul"), action("let_it_down", "rest")],
        "private_mechanics": [], "definitions": {},
        "participant_artifacts": [{
            "kind": "hand", "schema_id": "example.winch.hand.v1", "entity_kind": "hand",
            "schema": {"$id": "example.winch.hand.v1", "type": "object", "required": ["name", "control"],
                "properties": {"name": {"type": "string", "minLength": 1, "maxLength": 32},
                               "control": {"type": "string", "enum": ["player"]}},
                "additionalProperties": false},
            "entity_state_schema": {"type": "object", "properties": {}, "additionalProperties": true},
            "initial_state_calculations": []
        }],
        "state_schemas": [
            {"key": "state", "schema": {"type": "object"}, "references": [], "visibility": "engine"},
            {"key": "entities", "schema": {"type": "object"}, "references": [], "visibility": "engine"}],
        "ui_surfaces": [{
            "id": "crew", "capability": "example.winch.crew", "renderer": "unit_list",
            "source": {"kind": "object", "fields": {
                "participants": {"kind": "participants", "kinds": ["hand"]},
                "entities": {"kind": "state", "namespace": "example.winch", "key": "entities"}}},
            "actions": [
                {"id": "haul", "label": "Haul", "intent": "haul_the_load", "params": {}, "bindings": {"hand": "actor"}}]
        }],
        "procedures": {}, "operating_guide": "The winch moves the load."
    });
    let compiled = compile_ruleset_source(&serde_json::to_vec(&source).unwrap())
        .unwrap_or_else(|error| panic!("the made-up Ruleset compiles: {error:?}"));
    materialize_package_archive(&[compiled.draft]).unwrap().archive
}

/// The Game Master's own step fails and the turn goes on; then the player presses for the same action
/// and it fails again. The campaign is as it was, and only the second is the player's to hear about.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_story_knows_the_players_failed_action_from_the_game_masters_step() {
    let scratch = Scratch::new("failed-step");
    let load = json!({"subject": "state", "path": ["example.winch.state", "load"], "equals": "a full cart"});
    let scenario = json!({
        "id": "failed-step", "description": "A step the rules can't carry out.", "covers": [],
        "participants": [{"id": "ann", "kind": "hand", "schema_id": "example.winch.hand.v1",
                          "data": {"name": "Ann", "control": "player"}}],
        "rolls": [],
        "initial_state": [{"key": "state", "value": {"load": "a full cart"}},
                          {"key": "entities", "value": {"ann": {}}}],
        "steps": [
            {"kind": "gm_turn", "message": "What does the winch do?",
             "replies": [
                {"kind": "tool", "tool": "haul_the_load", "arguments": {"hand": "ann"}},
                {"kind": "narration", "text": "The winch groans and holds."}],
             "expect": [
                {"subject": "tool_results", "path": [0, "result", "result", "code"], "equals": "tool_execution_failed"}, load]},
            {"kind": "player_action", "source": {"kind": "panel", "surface_id": "crew", "action_id": "haul"},
             "selection": {"actor": "ann"}, "confirm": true,
             "expect": [{"subject": "receipt", "path": ["status"], "equals": "failed"}, load]}
        ]
    });
    let result =
        J::Object(run_scenario(&archive(), scenario.as_object().unwrap(), &scratch.0, &scenario_owner).await);
    assert_eq!(result["status"], "passed", "{result:#}");

    let database = scratch.0.join("campaign.sqlite3");
    let (store, thread) = tokio::task::spawn_blocking(move || {
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None))
    })
    .await
    .unwrap()
    .unwrap();
    let story = player_projection(&store, "scenario-campaign").await.unwrap();
    let failed: Vec<bool> = story
        .iter()
        .filter(|item| item.kind == PlayerProjectionKind::ToolCard)
        .map(|item| {
            assert_eq!(item.safe_payload["status"], "failed", "{item:?}");
            item.safe_payload.get("player_action") == Some(&true.into())
        })
        .collect();
    assert_eq!(failed, [false, true], "{story:?}");
    drop(store);
    let _ = tokio::task::spawn_blocking(move || thread.join()).await;
}
