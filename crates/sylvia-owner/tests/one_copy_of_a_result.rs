//! What an action did is told to the Game Master in one form, whoever asked for it: its own call, the
//! player's button, a queue of them, a Retry after the action was saved, and a message sent in place of
//! an unfinished reply. Played through the production session loop with a scripted Game Master
//! (`run_scenario`, the owner's `scenario_owner`), and read from the requests it was sent.

use serde_json::{json, Value as J};
use std::collections::BTreeSet;
use std::path::PathBuf;
use sylvia_agent::builder::ruleset_tests::run_scenario;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_owner::ruleset_test_worker::scenario_owner;

/// A bell on a ferry, which anyone may ring.
const SOURCE: &str = "format: 1
id: example.ferry-bell
version: 1.0.0
label: Ferry bell
publisher: Tests
mechanic_families:
  bell:
    parameters: []
    pre_conditions: []
    effects:
    - increment: {field: state.rings, amount: 1}
    narrative: {success: The bell rings.}
public_actions:
- {name: ring_bell, family: bell, description: Ring the bell., configure: {}, capability: example.ferry-bell.play,
   state_predicates: [], turn_statuses: [open], writers: [dm], reference_availability: included,
   gameplay_resolution: engine_family, deterministic_part: null, gm_part: null}
private_mechanics: []
definitions: {}
participant_artifacts: []
state_schemas:
- {key: state, schema: {type: object}, references: []}
ui_surfaces:
- id: deck
  capability: example.ferry-bell.play
  renderer: unit_list
  source: {kind: literal, value: {}}
  actions:
  - id: ring-bell
    label: Ring the bell
    intent: ring_bell
    params: {}
    granted_when: 'true'
operating_guide: null
";

/// A scratch folder, removed afterwards.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Plays the steps, and gives every message the Game Master was sent.
async fn sent(name: &str, steps: J) -> Vec<String> {
    let compiled = compile_ruleset_source(SOURCE.as_bytes()).expect("the bell's ruleset compiles");
    let archive = materialize_package_archive(&[compiled.draft]).expect("it archives").archive;
    let folder = std::env::temp_dir().join(format!("sylvia-one-copy-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let scratch = Scratch(folder);
    let scenario = json!({
        "id": name, "description": name, "covers": [], "participants": [], "rolls": [],
        "initial_state": [{"key": "state", "value": {"rings": 0}}], "steps": steps
    });
    let result =
        J::Object(run_scenario(&archive, scenario.as_object().unwrap(), &scratch.0, &scenario_owner).await);
    let failures: Vec<&J> =
        result["steps"].as_array().into_iter().flatten().map(|step| &step["failures"]).collect();
    assert_eq!(result["status"], "passed", "{name}: {failures:?} {result}");
    let saved = rusqlite::Connection::open(scratch.0.join("campaign.sqlite3")).unwrap();
    let mut journal = saved
        .prepare(
            "SELECT content_json FROM agent_session_messages \
             WHERE json_extract(content_json, '$.kind') = 'gm_wire_journal' ORDER BY sequence",
        )
        .unwrap();
    let records = journal.query_map([], |row| row.get::<_, String>(0)).unwrap();
    let records = records.map(|record| serde_json::from_str::<J>(&record.unwrap()).unwrap());
    records
        .flat_map(|record| record["entries"].as_array().unwrap().clone())
        .filter_map(|entry| entry["m"]["content"].as_str().map(str::to_owned))
        .collect()
}

/// The bell's result in the first message that has `label`, at `path` in its data.
fn result_in(messages: &[String], label: &str, path: &str) -> J {
    let found = messages.iter().find_map(|message| {
        let data = &message[message.find(label)? + label.len()..];
        let start = data.find(['[', '{'])?;
        let data = serde_json::Deserializer::from_str(&data[start..]).into_iter::<J>().next()?.ok()?;
        data.pointer(path).cloned()
    });
    found.unwrap_or_else(|| panic!("no result under {label}{path} in {messages:#?}"))
}

fn says(text: &str) -> J {
    json!({"kind": "narration", "text": text})
}

fn rings() -> J {
    json!({"kind": "tool", "tool": "ring_bell", "arguments": {}})
}

fn button() -> J {
    json!({"kind": "panel", "surface_id": "deck", "action_id": "ring-bell"})
}

fn answered() -> J {
    json!({"kind": "player_action_response", "replies": [says("The note rolls over the water.")], "expect": []})
}

/// A reply that stops after its ring is saved.
fn fails() -> J {
    json!({"kind": "gm_turn", "message": "I ring the bell.", "fails": true, "expect": [],
           "replies": [rings(), {"kind": "fail"}]})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_action_is_told_to_the_game_master_in_one_form() {
    let called = json!([{"kind": "gm_turn", "message": "I ring the bell.", "expect": [],
                         "replies": [rings(), says("It rings.")]}]);
    let pressed =
        json!([{"kind": "player_action", "source": button(), "selection": {}, "expect": []}, answered()]);
    let queued = json!([
        {"kind": "action_sequence", "expect": [],
         "steps": [{"step_id": "ring", "source": button(), "selection": {}}]},
        answered()
    ]);
    let retried =
        json!([fails(), {"kind": "gm_turn", "retry": true, "expect": [], "replies": [says("It has rung.")]}]);
    let redirected = json!([fails(), {"kind": "gm_turn", "message": "I walk on.", "redirect": true,
                                      "discard": true, "expect": [], "replies": [says("The quay is behind you.")]}]);

    let called = sent("called", called).await;
    let pressed = sent("pressed", pressed).await;
    let queued = sent("queued", queued).await;
    let retried = sent("retried", retried).await;
    let redirected = sent("redirected", redirected).await;

    let own_call = result_in(&called, "", "/result");
    let fields = |result: &J| result.as_object().unwrap().keys().cloned().collect::<BTreeSet<_>>();
    assert!(own_call["status"] == "committed" && !fields(&own_call).contains("context"), "{own_call:#}");
    let pressed_result = "SYLVIA_PLAYER_CONTROL_RESULTS";
    for (what, result) in [
        ("a button", result_in(&pressed, pressed_result, "/0/result")),
        ("a queue", result_in(&queued, pressed_result, "/0/result")),
        ("a Retry", result_in(&retried, "SYLVIA_GM_COMMITTED_ACTION_RECEIPT", "/result")),
        ("a message in its place", result_in(&redirected, "SAVED_ACTION_RESULTS", "/0/tool_result/result")),
    ] {
        assert_eq!(fields(&result), fields(&own_call), "{what}: {result:#}");
    }
}
