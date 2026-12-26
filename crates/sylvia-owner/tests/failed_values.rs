//! What a player, the Game Master and a ruleset's author see when a rule's value can't be worked
//! out, on a ruleset made up for these tests: a ferry whose keeper logs crossings and swears in
//! the crew. The campaign is real (installed, created, saved in SQLite).

use serde_json::{json, Value as J};
use std::path::{Path, PathBuf};
use sylvia_agent::builder::ruleset_tests::{prepare_campaign, run_scenario};
use sylvia_app::authority::actions::{execute_action, ActionError, ActionExecution};
use sylvia_app::authority::campaign_creation::create_campaign;
use sylvia_app::authority::snapshots;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_domain::authority::{ActionCommand, CampaignSnapshot, WriterRole};
use sylvia_domain::DomainError;
use sylvia_owner::ruleset_test_worker::scenario_owner;
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

const CAMPAIGN: &str = "ferry";
const PACKAGE: &str = "example.ferry";
const OWNER: &str = "ferry-owner";

/// `log_crossing` and `swear_in` meet the same mistake: no toll is posted for the port of Heron.
/// Only `swear_in` says that it must be right or not happen.
const SOURCE: &str = "format: 1
id: example.ferry
version: 1.0.0
label: Ferry
publisher: Example author
mechanic_families:
  crossing:
    parameters:
    - {name: port, type: string, source: choice}
    pre_conditions: []
    effects:
    - set: {field: state.port, value: port}
    - set: {field: state.toll, value: 'definitions.tolls[port]'}
    narrative: {}
  oath:
    parameters:
    - {name: port, type: string, source: choice}
    pre_conditions: []
    failed_values: refuse
    effects:
    - set: {field: state.port, value: port}
    - set: {field: state.toll, value: 'definitions.tolls[port]'}
    narrative: {}
  fare:
    parameters:
    - {name: port, type: string, source: choice}
    pre_conditions: []
    effects:
    - condition: definitions.tolls[port] != null
      on_true:
      - set: {field: state.toll, value: 'definitions.tolls[port]'}
      on_false:
      - set: {field: state.toll, value: 0}
    narrative: {}
public_actions:
- {name: ask_fare, family: fare, description: Ask the fare to a port., configure: {},
   capability: example.ferry.log, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
- {name: log_crossing, family: crossing, description: Log a crossing., configure: {},
   capability: example.ferry.log, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
- {name: swear_in, family: oath, description: Swear in a hand., configure: {},
   capability: example.ferry.log, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
private_mechanics: []
definitions:
  tolls: {Gull: 3}
participant_artifacts: []
state_schemas:
- {key: state, schema: {type: object}, references: [], visibility: engine}
- {key: entities, schema: {type: object}, references: [], visibility: engine}
- {key: combat, schema: {type: object}, references: [], visibility: engine}
ui_surfaces: []
operating_guide: null
";

fn archive() -> Vec<u8> {
    let compiled = compile_ruleset_source(SOURCE.as_bytes()).expect("the ferry's ruleset compiles");
    materialize_package_archive(&[compiled.draft]).expect("the ferry's ruleset archives").archive
}

/// A scratch folder, removed afterwards.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("sylvia-failed-values-{name}-{}", std::process::id()));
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

async fn ferry(directory: &Path) -> (StoreHandle, StoreThread) {
    let path = directory.join("ferry.sqlite3");
    let (store, thread) = tokio::task::spawn_blocking(move || {
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None))
    })
    .await
    .unwrap()
    .unwrap();
    let scenario = json!({
        "participants": [],
        "initial_state": [{"key": "state", "value": {"port": "Gull", "toll": 3}}],
    });
    let mut create =
        prepare_campaign(&store, &archive(), scenario.as_object().unwrap()).await.expect("prepared");
    create.campaign_id = Some(CAMPAIGN.into());
    create_campaign(&store, &create).await.expect("created");
    (store, thread)
}

async fn snapshot(store: &StoreHandle) -> CampaignSnapshot {
    snapshots::snapshot(store, CAMPAIGN).await.unwrap()
}

/// The Game Master's call of `tool` for the port of Heron.
async fn call(store: &StoreHandle, tool: &str) -> Result<ActionExecution, ActionError> {
    let command = ActionCommand {
        campaign_id: CAMPAIGN.into(),
        action_id: format!("call-{tool}"),
        idempotency_key: format!("key-{tool}"),
        owner_id: OWNER.into(),
        writer: WriterRole::Dm,
        expected_revision: snapshot(store).await.state.revision,
        turn_id: "scenario-turn-0".into(),
        package_id: PACKAGE.into(),
        tool_name: tool.into(),
        parameters: json!({"port": "Heron"}).as_object().cloned().unwrap(),
        initiating_session_id: None,
    };
    execute_action(store, OWNER, &command).await
}

/// The ferry's saved log.
fn log(snapshot: &CampaignSnapshot) -> J {
    snapshot.state.state.get(&format!("{PACKAGE}.state")).cloned().unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_action_goes_ahead_and_says_that_part_of_it_did_nothing() {
    let folder = Scratch::new("ahead");
    let (store, thread) = ferry(&folder.0).await;
    let Ok(ActionExecution::Receipt(receipt)) = call(&store, "log_crossing").await else {
        panic!("the crossing is logged")
    };
    assert_eq!(
        receipt.result["part_not_worked_out"],
        "Part of this rule couldn't be worked out, so that part did nothing. The action went ahead. Narrate \
         only what the result shows."
    );
    let after = snapshot(&store).await;
    assert_eq!(log(&after), json!({"port": "Heron", "toll": null}));
    let records: Vec<J> = after.consequences.into_iter().map(|record| J::Object(record.payload)).collect();
    let [record] = &records[..] else { panic!("one record, not {records:?}") };
    assert_eq!(record["kind"], "value_not_worked_out");
    assert_eq!(
        (&record["rule"], &record["value"]),
        (&json!("log_crossing"), &json!("definitions.tolls[port]"))
    );
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_action_that_must_be_right_is_refused_whole() {
    let folder = Scratch::new("refused");
    let (store, thread) = ferry(&folder.0).await;
    let before = snapshot(&store).await;
    let Err(ActionError::Domain(DomainError::Rejected { code, mechanics, .. })) =
        call(&store, "swear_in").await
    else {
        panic!("the oath is refused")
    };
    // A fault of the rule, not a refusal of the rules.
    assert_eq!(code, "tool_execution_failed");
    assert_eq!(
        mechanics.expect("a refusal's details").refusal_reasons,
        ["This rule couldn't be worked out, so nothing has changed."]
    );
    let after = snapshot(&store).await;
    assert_eq!(after.state.revision, before.state.revision);
    assert_eq!(log(&after), json!({"port": "Gull", "toll": 3}));
    let kept = store.narration().mechanics_diagnostics();
    let [record] = &kept[..] else { panic!("one record, not {kept:?}") };
    assert_eq!((&record["rule"], &record["value"]), (&json!("swear_in"), &json!("definitions.tolls[port]")));
    assert_eq!(record["refused"], true);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

/// A rule that asks whether a toll is posted (`definitions.tolls[port] != null`) gets its answer for
/// a port with none: the fare is free, and nothing went wrong.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rule_may_ask_whether_a_row_is_there() {
    let folder = Scratch::new("fare");
    let (store, thread) = ferry(&folder.0).await;
    let Ok(ActionExecution::Receipt(receipt)) = call(&store, "ask_fare").await else {
        panic!("the fare is given")
    };
    assert!(!receipt.result.contains_key("part_not_worked_out"), "{:?}", receipt.result);
    let after = snapshot(&store).await;
    assert_eq!(log(&after), json!({"port": "Gull", "toll": 0}));
    assert!(after.consequences.is_empty(), "{:?}", after.consequences);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

/// JSON as the store saves it, and reads back in no other form.
fn saved_text(value: &J) -> String {
    String::from_utf8(sylvia_domain::package_library::canonical_json_bytes(value)).unwrap()
}

/// Writes the ferry's record of its start, with one crew member and the note kept with them.
fn keep_a_start_with(folder: &Path, note: &J) {
    let party = json!({"selected_party": [
        {"participant_id": "deckhand", "character_file": {"creation_not_worked_out": note}},
        {"participant_id": "cook", "character_file": {}},
    ]});
    let receipt = json!({"builder_session": {"session_id": "builder"}});
    let saved = rusqlite::Connection::open(folder.join("ferry.sqlite3")).unwrap();
    saved
        .execute(
            "INSERT INTO campaign_operations SELECT 'start', 'confirm_new_campaign', campaign_id, ?1, '', '{}', \
             (SELECT turn_id FROM turns WHERE turns.campaign_id = campaigns.campaign_id LIMIT 1), \
             current_lock_id, 0, 0 FROM campaigns WHERE campaign_id = ?2",
            [saved_text(&receipt).as_str(), CAMPAIGN],
        )
        .unwrap();
    saved
        .execute(
            "INSERT INTO campaign_constructions (campaign_id, confirmation_operation_id, authority_turn_id, \
             authority_lock_id, confirmation_revision, lane, canonical_input_json, begin_operation_id, \
             begin_revision) SELECT campaign_id, operation_id, basis_turn_id, basis_lock_id, 0, 'quick_start', \
             ?1, operation_id, 1 FROM campaign_operations WHERE operation_id = 'start'",
            [saved_text(&party)],
        )
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refusal_names_who_was_made_with_a_value_missing() {
    let folder = Scratch::new("made-with-a-gap");
    let (store, thread) = ferry(&folder.0).await;
    let note = json!({
        "values": [{"value": "definitions.harbours[participant.port]", "reason": "no such row"}],
        "requirements": ["_berth == null or _berth > 0"],
        "rules": {"package_id": PACKAGE, "version": "1.0.0", "content_sha256": null},
    });
    keep_a_start_with(&folder.0, &note);
    let error = call(&store, "swear_in").await.expect_err("the oath is refused");
    let kept = store.narration().mechanics_diagnostics();
    assert_eq!(
        kept.last().expect("a record"),
        &json!({
            "kind": "creation_not_worked_out",
            "tool_name": "swear_in",
            "characters": [{"participant_id": "deckhand", "note": note}],
        })
    );
    // The player and the Game Master are told of the refusal only.
    assert!(!format!("{error:?}").contains("harbours"), "{error:?}");
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

/// A Ruleset test that meets either one fails and names the value, whatever the test expects.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_ruleset_test_that_meets_one_fails_and_names_it() {
    let archive = archive();
    for (tool, status) in [("log_crossing", "action_committed"), ("swear_in", "rejected")] {
        let folder = Scratch::new(tool);
        let scenario = json!({
            "id": "heron", "description": "The ferry crosses to Heron.", "covers": [tool],
            "initial_state": [{"key": "state", "value": {}}], "participants": [], "rolls": [],
            "steps": [{
                "kind": "gm_turn", "message": "Cross to Heron.",
                "replies": [
                    {"kind": "tool", "tool": tool, "arguments": {"port": "Heron"}},
                    {"kind": "narration", "text": "The ferry crosses."},
                ],
                "expect": [{"subject": "tool_results", "path": [0, "result", "status"], "equals": status}],
            }],
        });
        let result = run_scenario(&archive, scenario.as_object().unwrap(), &folder.0, &scenario_owner).await;
        assert_eq!(result["status"], "failed", "{tool}: {result:?}");
        assert_eq!(result["steps"][0]["status"], "passed", "{tool}: {result:?}");
        let failures = result["failures"].as_array().expect("the failures");
        let [failure] = &failures[..] else { panic!("one failure, not {failures:?}") };
        assert_eq!(
            (&failure["code"], &failure["rule"], &failure["value"]),
            (&json!("value_not_worked_out"), &json!(tool), &json!("definitions.tolls[port]"))
        );
    }
}
