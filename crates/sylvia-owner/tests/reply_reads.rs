//! A Game Master's reply never loads a campaign's whole history, which grows all through a long
//! campaign: before its first request, between its requests and after its last one, each step
//! reads the part it uses. Its chat, which grows as long, it loads once, for its first request. The
//! records of the requests sent before, which are most of a long chat, it doesn't read again: the
//! journal they start is kept from one reply to the next.
//!
//! The replies run through the production session loop with scripted answers (`run_scenario`, the
//! owner's `scenario_owner`) on a small made-up Ruleset with one button. `read_meter` names every
//! call that loaded a whole history. The scenario runner makes some of its own, so each reply is
//! counted against the same scenario without it.

use serde_json::{json, Value as J};
use std::path::PathBuf;
use sylvia_agent::builder::ruleset_tests::run_scenario;
use sylvia_agent::context_ledger::JOURNAL_KIND;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_owner::ruleset_test_worker::scenario_owner;
use sylvia_store::read_meter;

/// The most whole histories one reply may load.
const MOST: usize = 0;

/// The most whole chats one reply may load: the one its first request is built from.
const MOST_CHATS: usize = 1;

/// The most times one reply after a chat's first may read the records of the requests before it.
const MOST_RECORDS: usize = 0;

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

/// What some steps loaded on the way.
struct Loads {
    /// Every call that loaded a whole history.
    histories: Vec<String>,
    /// How many times a whole chat was loaded.
    chats: usize,
    /// How many times the records of earlier requests were read.
    records: usize,
}

/// Plays the steps.
async fn loads(name: &str, steps: &[J]) -> Loads {
    let compiled = compile_ruleset_source(SOURCE.as_bytes()).expect("the bell's ruleset compiles");
    let archive = materialize_package_archive(&[compiled.draft]).expect("it archives").archive;
    let folder = std::env::temp_dir().join(format!("sylvia-reply-reads-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let scratch = Scratch(folder);
    let scenario = json!({
        "id": name, "description": name, "covers": [], "participants": [], "rolls": [],
        "initial_state": [{"key": "state", "value": {"rings": 0}}], "steps": steps
    });
    read_meter::start();
    let result = run_scenario(&archive, scenario.as_object().unwrap(), &scratch.0, &scenario_owner).await;
    let _ = read_meter::finish();
    let records = |read: &&String| read.contains(JOURNAL_KIND);
    let loads = Loads {
        histories: read_meter::whole_histories(),
        chats: read_meter::whole_chats().len(),
        records: read_meter::evidence_reads().iter().filter(records).count(),
    };
    let result = J::Object(result);
    assert_eq!(result["status"], "passed", "{name}: {result:#}");
    loads
}

/// What the reply in the last step loaded, over the steps before it.
async fn loaded_by_the_last(name: &str, steps: &[J]) -> Loads {
    let before = loads(name, &steps[..steps.len() - 1]).await;
    let mut last = loads(name, steps).await;
    for place in before.histories {
        let own = last.histories.iter().position(|load| *load == place);
        last.histories
            .remove(own.unwrap_or_else(|| panic!("{name}: {place} is in only one of the two runs")));
    }
    assert!(last.records > 0, "{name}: a chat's first request starts from its saved records");
    last.chats -= before.chats;
    last.records -= before.records;
    last
}

fn says(text: &str) -> J {
    json!({"kind": "narration", "text": text})
}

fn rings(count: i64) -> J {
    json!([{"subject": "state", "path": ["example.ferry-bell.state", "rings"], "equals": count}])
}

fn message(text: &str) -> J {
    json!({"kind": "gm_turn", "message": text, "replies": [says("The river is quiet.")], "expect": rings(0)})
}

fn press(count: i64) -> J {
    json!({"kind": "player_action",
           "source": {"kind": "panel", "surface_id": "deck", "action_id": "ring-bell"},
           "selection": {}, "expect": rings(count)})
}

fn answered(count: i64) -> J {
    json!({"kind": "player_action_response", "replies": [says("The note rolls over the water.")],
           "expect": rings(count)})
}

fn fails() -> J {
    json!({"kind": "gm_turn", "message": "I ring the bell.", "fails": true, "expect": rings(1),
           "replies": [{"kind": "tool", "tool": "ring_bell", "arguments": {}}, {"kind": "fail"}]})
}

/// One test, because the meter counts for the whole process.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_never_loads_the_whole_history_and_loads_its_chat_once() {
    let retried = json!({"kind": "gm_turn", "retry": true, "expect": rings(1),
                         "replies": [says("The bell has rung.")]});
    // "Discard and send": new words that leave the failed reply behind.
    let typed_on = json!({"kind": "gm_turn", "message": "I walk on.", "redirect": true, "discard": true,
                          "expect": rings(1), "replies": [says("The quay lies behind you.")]});
    let rang = json!({"kind": "gm_turn", "message": "I ring it.", "expect": rings(1), "replies": [
        {"kind": "tool", "tool": "ring_bell", "arguments": {}}, says("It rings.")]});
    let noted = json!({"kind": "gm_turn", "message": "I look for a boat.", "expect": rings(0), "replies": [
        {"kind": "tool", "tool": "update_campaign_file", "arguments": {
            "state_change": "changed", "state_change_summary": "The player has seen the boat.",
            "scenes": [{"summary": "A quay with a boat."}],
            "revised_player_facing_response": [says("A boat lies at the quay.")]}}]});
    let replies = [
        ("typed", vec![message("I wait."), message("I look around.")]),
        ("rung-by-the-gm", vec![message("I wait."), rang]),
        ("noted-in-the-campaign-file", vec![message("I wait."), noted]),
        ("pressed", vec![message("I wait."), press(1), answered(1)]),
        ("pressed-again", vec![press(1), answered(1), press(2), answered(2)]),
        ("pressed-after-a-failure", vec![fails(), press(2), answered(2)]),
        ("typed-after-a-failure", vec![fails(), typed_on]),
        ("retried", vec![fails(), retried]),
    ];
    let mut over = Vec::new();
    for (name, steps) in replies {
        let Loads { histories, chats, records } = loaded_by_the_last(name, &steps).await;
        println!("{name}: {} {histories:?}, chats {chats}, records {records}", histories.len());
        // The runner loads the chat itself to press Retry, as the owner's command does.
        if chats > MOST_CHATS + usize::from(name == "retried") {
            over.push(format!("{name} loaded the whole chat {chats} times"));
        }
        if histories.len() > MOST {
            over.push(format!("{name} loaded {} whole histories: {}", histories.len(), histories.join(", ")));
        }
        if records > MOST_RECORDS {
            over.push(format!("{name} read the records of earlier requests {records} times"));
        }
    }
    assert!(
        over.is_empty(),
        "a reply may load {MOST} whole histories and {MOST_CHATS} whole chat, and read earlier requests' \
         records {MOST_RECORDS} times:\n{}",
        over.join("\n")
    );
}
