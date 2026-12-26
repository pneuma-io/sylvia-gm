//! What the player is told of a step that failed, and of an opening the model service refused, played
//! through the production session loop with a scripted Game Master (`run_scenario`, the owner's
//! `scenario_owner`) on a small made-up Ruleset: the story knows the player's own press from the Game
//! Master's step, and an opening is never told to be reworded.

use serde_json::{json, Value as J};
use std::path::PathBuf;
use sylvia_agent::builder::ruleset_tests::run_scenario;
use sylvia_app::authority::player_projection::player_projection;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_domain::authority::PlayerProjectionKind;
use sylvia_owner::ruleset_test_worker::scenario_owner;
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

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

/// The scripted dice belong to the whole process, so one scenario plays at a time.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The played campaign, opened again as the window opens it.
async fn reopened(scratch: &Scratch) -> (StoreHandle, StoreThread) {
    let database = scratch.0.join("campaign.sqlite3");
    tokio::task::spawn_blocking(move || {
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None))
    })
    .await
    .unwrap()
    .unwrap()
}

/// The Game Master's own step fails and the turn goes on; then the player presses for the same action
/// and it fails again. The campaign is as it was, and only the second is the player's to hear about.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_story_knows_the_players_failed_action_from_the_game_masters_step() {
    let _one = ONE_AT_A_TIME.lock().await;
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

    let (store, thread) = reopened(&scratch).await;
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

/// The model service refuses a campaign's opening, then the player's Retry, for every kind of reason. The
/// message line and the story both say the same each time. They don't say that work is saved, because the
/// page says of an opening that the campaign is; and a content check never asks the player to reword
/// anything, because they wrote nothing. Doing what it says tells the opening: the chat gets another model,
/// and the next Retry arrives. The same refusals of a message keep their words and say that work is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_opening_says_what_can_be_done_and_not_that_work_is_kept() {
    let _one = ONE_AT_A_TIME.lock().await;
    const CONTENT: &str = "misalignment_policy_violation";
    const TOLD: &str = "A full cart waits under the winch.";
    let refusals = [
        (
            CONTENT,
            "The service\u{2019}s content check stopped this request. Choose another model for this chat with \
             the model button beside Send and press Manual Retry, or start a different campaign.",
            "The service refused this request: its content check stopped it. Reword your message, or choose \
             another model for this chat.",
        ),
        same(
            "credit_balance_exhausted",
            "The service refused this request: this connection\u{2019}s credits are used up, or its spending \
             limit is reached. Add credits or raise the limit on your account page with the service, or choose \
             another model for this chat.",
        ),
        same(
            "permission_error",
            "The service refused this request: this connection\u{2019}s sign-in or key isn\u{2019}t allowed to \
             use this model or one of its features. Choose another model for this chat, or allow this one on \
             your account page with the service.",
        ),
        same(
            "unsupported_country_region_territory",
            "The service refused this request: it isn\u{2019}t available where you are. Choose another model \
             for this chat.",
        ),
        same(
            "a_reason_nobody_listed",
            "The service refused this request: it gave no reason that Sylvia knows. Retry, or choose another \
             model for this chat. If every request is refused, check this connection in Settings.",
        ),
        same(
            "invalid_api_key",
            "The service refused this connection\u{2019}s key. Enter a new key in Settings, then retry.",
        ),
    ];
    for (code, opening_told, message_told) in refusals {
        let refused = |mut step: J, told: &str| {
            let more = json!({
                "fails": true,
                "replies": [{"kind": "refuse", "body": {"error": {"code": code, "message": "x"}}}],
                "expect": [{"subject": "receipt", "path": ["said"], "equals": told},
                           {"subject": "receipt", "path": ["retry_offered"], "equals": true}]
            });
            step.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            step
        };
        let retry = || json!({"kind": "gm_turn", "retry": true});
        let begin = json!({"kind": "gm_turn", "opening": true});
        let mut opening = vec![refused(begin, opening_told), refused(retry(), opening_told)];
        if code == CONTENT {
            opening.push(json!({"kind": "gm_turn", "retry": true, "model": "another-service/another-model",
                "replies": [{"kind": "narration", "text": TOLD}],
                "expect": [{"subject": "receipt", "path": ["retried"], "equals": true}]}));
        }
        let message_told = format!("{message_told} Saved work is kept.");
        let spoken = json!({"kind": "gm_turn", "message": "What does the winch do?"});
        let spoken = vec![refused(spoken, &message_told), refused(retry(), &message_told)];
        for (name, steps, told) in
            [("opening", opening, opening_told), ("message", spoken, message_told.as_str())]
        {
            let scratch = Scratch::new(&format!("refused-{name}-{code}"));
            let arrived = steps.len() == 3;
            let scenario = json!({
                "id": "refused", "description": "The model service refuses.", "covers": [],
                "participants": [{"id": "ann", "kind": "hand", "schema_id": "example.winch.hand.v1",
                                  "data": {"name": "Ann", "control": "player"}}],
                "rolls": [],
                "initial_state": [{"key": "state", "value": {"load": "a full cart"}},
                                  {"key": "entities", "value": {"ann": {}}}],
                "steps": steps
            });
            let result = J::Object(
                run_scenario(&archive(), scenario.as_object().unwrap(), &scratch.0, &scenario_owner).await,
            );
            assert_eq!(result["status"], "passed", "{name} {code}: {result:#}");

            let (store, thread) = reopened(&scratch).await;
            let chat = store.session_context("scenario-session").await.unwrap();
            let saved: Vec<J> = chat
                .messages
                .iter()
                .map(|message| J::Object(message.content().clone()))
                .filter(|content| content["kind"] == "session_attempt_terminal")
                .map(|content| {
                    let kind = if code == "invalid_api_key" { "sign_in" } else { "request_refused" };
                    content[kind]["says"].clone()
                })
                .collect();
            assert_eq!(saved, [json!(told), json!(told)], "{name} {code}");
            // The opening the other model told is the story, and nothing is left to retry.
            let story = player_projection(&store, "scenario-campaign").await.unwrap();
            assert_eq!(story.iter().any(|item| item.text.as_deref() == Some(TOLD)), arrived, "{story:?}");
            assert_eq!(
                story.iter().any(|item| item.kind == PlayerProjectionKind::Retry),
                !arrived,
                "{story:?}"
            );
            assert_eq!(chat.session.fields().model_id == "another-service/another-model", arrived, "{code}");
            drop(store);
            let _ = tokio::task::spawn_blocking(move || thread.join()).await;
        }
    }
}

/// A refusal told in the same words of an opening and of a message.
fn same(code: &'static str, told: &'static str) -> (&'static str, &'static str, &'static str) {
    (code, told, told)
}
