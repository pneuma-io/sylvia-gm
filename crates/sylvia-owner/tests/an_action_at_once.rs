//! An action its Ruleset marks `runs_at_once` happens as the player presses it, and the next request to
//! the Game Master says what happened. The owner alone decides that, once when the action is chosen and
//! again when it is asked to run it. Played through the production session loop with a scripted Game
//! Master (`run_scenario`, the owner's `scenario_owner`) on a small made-up Ruleset: a sailor who trims
//! the sails, which in a storm waits for the Game Master.

use serde_json::{json, Value as J};
use std::path::PathBuf;
use sylvia_agent::builder::ruleset_tests::run_scenario;
use sylvia_app::package_library::validate_admitted_package_runtimes;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_domain::package_archive::admit_package_archive;
use sylvia_owner::ruleset_test_worker::scenario_owner;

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

const CALM: &str = "combat.storm != true";

fn public(name: &str) -> J {
    json!({
        "name": name, "family": name, "description": "Something a sailor does.", "configure": {},
        "capability": "example.sail.deck", "state_predicates": [], "turn_statuses": ["open"],
        "writers": ["dm"], "reference_availability": "included",
        "gameplay_resolution": "engine_family", "deterministic_part": null, "gm_part": null
    })
}

fn button(name: &str) -> J {
    json!({"id": name, "label": name, "intent": name, "params": {}, "bindings": {"sailor": "actor"},
           "granted_when": "true"})
}

fn card(title: &str) -> J {
    json!({"version": 1, "footprint": "compact", "title": title,
           "summary": [{"label": "Sailor", "value": {"path": "context.sailor.name"}}]})
}

/// The sailor's Ruleset, with `mark` as the sails' `runs_at_once`.
fn source(mark: &J) -> J {
    let sailor = json!([{"name": "sailor", "type": "entity_id", "source": "choice", "resolve": "entity", "kind": "sailor"}]);
    let family = |metadata: J, effects: J| {
        json!({"metadata": metadata, "parameters": sailor, "pre_conditions": [], "effects": effects,
               "narrative": {}})
    };
    let mut trims = json!({"visible_to_player": true, "result_card": card("Sails trimmed")});
    if !mark.is_null() {
        trims["runs_at_once"] = mark.clone();
    }
    let shown = |title: &str| json!({"visible_to_player": true, "result_card": card(title)});
    json!({
        "format": 1, "id": "example.sail", "version": "1.0.0", "label": "Sail", "publisher": "Tests",
        "state_kinds": {"sailor": {"type": "object", "properties": {
            "name": {"type": "string"}, "sails": {"type": "integer"}, "wind": {"type": "integer"}}}},
        "mechanic_families": {
            "trim_sails": family(trims, json!([{"set": {"field": "sailor.sails", "value": "sailor.sails + 1"}}])),
            "ring_bell": family(shown("Bell rung"), json!([{"set": {"field": "sailor.sails", "value": "sailor.sails"}}])),
            "read_wind": family(shown("Wind read"), json!([
                {"dice": {"expression": "d6"}, "store_as": "_wind"},
                {"set": {"field": "sailor.wind", "value": "_wind.total"}}])),
            "storm_breaks": {"parameters": [], "pre_conditions": [],
                "effects": [{"set": {"field": "combat.storm", "value": "true"}}], "narrative": {}}
        },
        "public_actions": [public("trim_sails"), public("ring_bell"), public("read_wind"), public("storm_breaks")],
        "private_mechanics": [], "definitions": {},
        "participant_artifacts": [{"kind": "sailor", "schema_id": "example.sail.sailor.v1",
            "entity_kind": "sailor",
            "schema": {"$id": "example.sail.sailor.v1", "type": "object", "required": ["name", "control"],
                "properties": {"name": {"type": "string", "minLength": 1, "maxLength": 32},
                               "control": {"type": "string", "enum": ["player"]}},
                "additionalProperties": false},
            "entity_state_schema": {"type": "object", "properties": {}, "additionalProperties": true},
            "initial_state_calculations": []}],
        "state_schemas": [
            {"key": "state", "schema": {"type": "object"}, "references": [], "visibility": "engine"},
            {"key": "entities", "schema": {"type": "object"}, "references": [], "visibility": "engine"},
            {"key": "combat", "schema": {"type": "object"}, "references": [], "visibility": "engine"}],
        "model_decision_boundary": {
            "active_actor": {"namespace": "example.sail", "key": "combat.on_watch"},
            "actor_entities": {"namespace": "example.sail", "key": "entities"},
            "participant_control": {"field": "control", "player_values": ["player"]},
            "default_owner": "gm"},
        "ui_surfaces": [{"id": "deck", "capability": "example.sail.deck", "renderer": "unit_list",
            "source": {"kind": "object", "fields": {
                "participants": {"kind": "participants", "kinds": ["sailor"]},
                "entities": {"kind": "state", "namespace": "example.sail", "key": "entities"}}},
            "actions": [button("trim_sails"), button("ring_bell"), button("read_wind")]}],
        "procedures": {}, "operating_guide": "A sailor on watch sails by the rules."
    })
}

/// The made-up Ruleset with `mark` on its sails, checked as the Builder and an install check one.
fn archive(mark: &J) -> Result<Vec<u8>, String> {
    let compiled = compile_ruleset_source(&serde_json::to_vec(&source(mark)).unwrap())
        .map_err(|error| format!("{error:?}"))?;
    let archive =
        materialize_package_archive(&[compiled.draft]).map_err(|error| format!("{error:?}"))?.archive;
    let admitted = admit_package_archive(&archive).map_err(|error| format!("{error:?}"))?;
    validate_admitted_package_runtimes(&admitted).map_err(|error| format!("{error:?}"))?;
    Ok(archive)
}

/// The scripted dice belong to the whole process, so one scenario plays at a time.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Play `steps` with Ann on watch, in a storm or in calm weather.
async fn play(name: &str, storm: bool, steps: J) {
    let result = played(name, storm, steps).await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

async fn played(name: &str, storm: bool, steps: J) -> J {
    let _one = ONE_AT_A_TIME.lock().await;
    let scratch = Scratch::new(name);
    let scenario = json!({
        "id": name, "description": name, "covers": [], "rolls": [],
        "participants": [{"id": "ann", "kind": "sailor", "schema_id": "example.sail.sailor.v1",
                          "data": {"name": "Ann", "control": "player"}}],
        "initial_state": [
            {"key": "state", "value": {}},
            {"key": "combat", "value": {"on_watch": "ann", "storm": storm}},
            {"key": "entities", "value": {"ann": {"name": "Ann", "sails": 0, "wind": 0}}}],
        "steps": steps
    });
    let archive = archive(&json!(CALM)).unwrap_or_else(|error| panic!("the made-up Ruleset: {error}"));
    J::Object(run_scenario(&archive, scenario.as_object().unwrap(), &scratch.0, &scenario_owner).await)
}

fn chosen(id: &str, action: &str) -> J {
    json!({"step_id": id, "source": {"kind": "panel", "surface_id": "deck", "action_id": action},
           "selection": {"actor": "ann"}})
}

/// The player chooses `steps`, and the queue holds them.
fn choose(steps: J, expect: J) -> J {
    json!({"kind": "action_sequence", "compose_only": true, "steps": steps, "expect": expect})
}

/// The page asks for `step_id` to run at once.
fn at_once(step_id: &str, expect: J) -> J {
    json!({"kind": "run_at_once", "step_id": step_id, "expect": expect})
}

fn queue(path: J, value: J) -> J {
    json!({"subject": "receipt", "path": path, "equals": value})
}

fn sails(trimmed: i64) -> J {
    json!({"subject": "state", "path": ["example.sail.entities", "ann", "sails"], "equals": trimmed})
}

/// The queue still waits and nothing happened.
fn waits() -> J {
    json!([
        queue(json!(["status"]), json!("ready")),
        queue(json!(["steps", 0, "status"]), json!("pending")),
        sails(0)
    ])
}

/// Chosen in calm weather, the sails are trimmed at the press, with the card the queue gives, and nothing
/// waits. The Game Master isn't asked; its next request says what the player did.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marked_action_happens_at_the_press_and_the_next_request_says_so() {
    play(
        "at-once",
        false,
        json!([
            choose(json!([chosen("trim", "trim_sails")]),
                   json!([queue(json!(["steps", 0, "runs_at_once"]), json!(true)), sails(0)])),
            at_once("trim", json!([queue(json!(["status"]), json!("completed")),
                                   queue(json!(["steps", 0, "status"]), json!("committed")), sails(1)])),
            {"kind": "gm_turn", "message": "I look ahead.", "expect": [sails(1)], "replies": [
                {"kind": "narration", "text": "The sea is quiet.",
                 "expect_request": {"contains": ["trim_sails", "Sails trimmed"], "shown": ["card: trim_sails"]}}]}
        ]),
    )
    .await;
}

/// In a storm the same action waits, whatever the page asks for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marked_action_waits_while_its_condition_is_false() {
    play(
        "at-once-storm",
        true,
        json!([
            choose(
                json!([chosen("trim", "trim_sails")]),
                json!([queue(json!(["steps", 0, "runs_at_once"]), json!(false))])
            ),
            at_once("trim", waits())
        ]),
    )
    .await;
}

/// The condition is worked out again when the page asks: a storm that broke after the choice makes the
/// action wait, though its step still says that it runs at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_condition_is_worked_out_again_when_the_page_asks() {
    play(
        "at-once-changed",
        false,
        json!([
            choose(json!([chosen("trim", "trim_sails")]), json!([])),
            {"kind": "gm_turn", "message": "I wait.", "expect": [], "replies": [
                {"kind": "tool", "tool": "storm_breaks", "arguments": {}},
                {"kind": "narration", "text": "The storm breaks."}]},
            at_once("trim", json!([queue(json!(["steps", 0, "runs_at_once"]), json!(true)),
                                   queue(json!(["steps", 0, "status"]), json!("pending")), sails(0)]))
        ]),
    )
    .await;
}

/// An action without the line, one that rolls dice among them, gets no mark and waits, whatever the page
/// asks for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_action_without_the_line_waits_as_before() {
    for action in ["ring_bell", "read_wind"] {
        let name = format!("at-once-{action}");
        play(&name, false, json!([choose(json!([chosen("it", action)]), json!([])), at_once("it", waits())]))
            .await;
        let mark = queue(json!(["steps", 0, "runs_at_once"]), J::Null);
        let result =
            played(&name, false, json!([choose(json!([chosen("it", action)]), json!([mark]))])).await;
        assert_eq!(result["steps"][0]["failures"][0]["missing"], true, "{result:#}");
    }
}

/// The page can only name the one step the queue holds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_marked_action_waits_beside_another_and_under_another_name() {
    play(
        "at-once-named",
        false,
        json!([choose(json!([chosen("trim", "trim_sails")]), json!([])), at_once("another", waits())]),
    )
    .await;
    play(
        "at-once-beside",
        false,
        json!([
            choose(json!([chosen("bell", "ring_bell"), chosen("trim", "trim_sails")]), json!([])),
            at_once("trim", waits())
        ]),
    )
    .await;
}

/// A condition the rules can't read is refused when the Ruleset is checked, with the action's name.
#[test]
fn a_condition_that_cannot_be_read_is_refused_with_the_actions_name() {
    archive(&J::Null).expect("an action needs no mark");
    archive(&json!("combat.storm != true and sailor.sails < 3")).expect("the fight and the action's inputs");
    for (mark, says) in [
        (json!("combat.storm !="), "isn't a condition"),
        (json!("storm != true"), "reads 'storm'"),
        (json!(true), "must be a condition"),
    ] {
        let refused = archive(&mark).expect_err("refused");
        assert!(refused.contains("trim_sails") && refused.contains(says), "{mark}: {refused}");
    }
}
