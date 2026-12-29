//! What a player, the Game Master and a ruleset's author see when a rule's value can't be worked
//! out, or a rule never ends, on a ruleset made up for these tests: a ferry whose keeper logs
//! crossings, swears in the crew and walks the deck. The campaign is real (installed, created, saved in SQLite).

use serde_json::{json, Value as J};
use std::path::{Path, PathBuf};
use sylvia_agent::builder::ruleset_tests::{prepare_campaign, run_scenario};
use sylvia_app::authority::actions::set_aside::set_mechanics_choice_aside;
use sylvia_app::authority::actions::{
    execute_action, resolve_mechanics_choice, ActionError, ActionExecution,
};
use sylvia_app::authority::campaign_creation::create_campaign;
use sylvia_app::authority::snapshots;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_domain::authority::{
    ActionCommand, CampaignSnapshot, ResolveMechanicsChoiceCommand, SetMechanicsChoiceAsideCommand,
    WriterRole,
};
use sylvia_domain::DomainError;
use sylvia_owner::ruleset_test_worker::scenario_owner;
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

const CAMPAIGN: &str = "ferry";
const PACKAGE: &str = "example.ferry";
const OWNER: &str = "ferry-owner";

/// `log_crossing` and `swear_in` meet the same mistake: no toll is posted for the port of Heron.
/// Only `swear_in` says that it must be right or not happen, and `pledge_crossing`, which asks the player
/// first. `walk_deck` has another: in the `part` of
/// the walk it is told, it goes over a list that grows with every step.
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
  pledge:
    parameters:
    - {name: port, type: string, source: choice}
    pre_conditions: []
    failed_values: refuse
    effects:
    - request_choice:
        choice_id: pledge
        prompt: Pledge the crossing?
        options: [{id: pledge, label: Pledge it}, {id: keep, label: Not yet}]
      store_as: _answer
    - condition: _answer == 'pledge'
      on_true:
      - set: {field: state.toll, value: 'definitions.tolls[port]'}
      on_false: []
    narrative: {}
  walk:
    parameters:
    - {name: part, type: string, source: choice}
    pre_conditions: []
    effects:
    - set: {field: _steps, value: [1]}
    - spatial_query:
        scene: state.deck
        operation: circle_route
        query: {map_id: deck, moving_entity_id: hand, destination: [20, 0, 0], moving_radius: 1, circles: [],
                metadata_filter: {key: plane, value: material, missing_matches: true}, max_tests: 64}
      store_as: _way
    - set: {field: _points, value: _way.points}
    - condition: part == 'once asked'
      on_true:
      - request_choice:
          choice_id: rest
          prompt: Rest at the rail on the way back?
          options: [{id: rest, label: Rest}, {id: go_on, label: Go on}]
          decline: go_on
        store_as: _rest
    - condition: part == 'on the way'
      on_true:
      - for_each:
          collection: _points
          as: _point
          along_route: true
          do:
          - for_each: {collection: _steps, as: _step, do: [{list_push: {list: _steps, value: _step}}]}
    - spatial_mutation:
        scene: state.deck
        map_id: deck
        expected_revision: 1
        target: {kind: entity, id: hand}
        patch: {position: [20, 0, 0]}
      store_as: _moved
    - condition: part == 'after it' or part == 'once asked'
      on_true:
      - for_each: {collection: _steps, as: _step, do: [{list_push: {list: _steps, value: _step}}]}
    - for_each:
        collection: _steps
        as: _step
        do:
        - list_push: {list: _steps, value: _step + 1}
        - set: {field: _spot, value: ['20 - _step * 0.01', 0, 0]}
        - spatial_query:
            scene: state.deck
            operation: circle_route
            query: {map_id: deck, moving_entity_id: hand, destination: '{_spot}', moving_radius: 1, circles: [],
                    metadata_filter: {key: plane, value: material, missing_matches: true}, max_tests: 64}
          store_as: _way
    narrative: {}
public_actions:
- {name: walk_deck, family: walk, description: Walk the deck., configure: {},
   capability: example.ferry.log, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
- {name: log_crossing, family: crossing, description: Log a crossing., configure: {},
   capability: example.ferry.log, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
- {name: pledge_crossing, family: pledge, description: Pledge a crossing., configure: {},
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

/// A campaign of the ferry that starts with `state`.
async fn ferry(directory: &Path, state: J) -> (StoreHandle, StoreThread) {
    let path = directory.join("ferry.sqlite3");
    let (store, thread) = tokio::task::spawn_blocking(move || {
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None))
    })
    .await
    .unwrap()
    .unwrap();
    let scenario = json!({
        "participants": [],
        "initial_state": [{"key": "state", "value": state}],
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

/// The Game Master's call of `tool`.
async fn call(store: &StoreHandle, tool: &str, parameters: J) -> Result<ActionExecution, ActionError> {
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
        parameters: parameters.as_object().cloned().unwrap(),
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
    let (store, thread) = ferry(&folder.0, json!({"port": "Gull", "toll": 3})).await;
    let Ok(ActionExecution::Receipt(receipt)) = call(&store, "log_crossing", json!({"port": "Heron"})).await
    else {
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
    let (store, thread) = ferry(&folder.0, json!({"port": "Gull", "toll": 3})).await;
    let before = snapshot(&store).await;
    let Err(ActionError::Domain(DomainError::Rejected { mechanics, .. })) =
        call(&store, "swear_in", json!({"port": "Heron"})).await
    else {
        panic!("the oath is refused")
    };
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

/// The player says yes, and the rules can't work the rest out. They are told that nothing changed, the question
/// stays open, and the private record names the rule and the value. A no needs neither.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_the_rules_cannot_carry_out_leaves_a_record_of_the_rule() {
    let folder = Scratch::new("pledged");
    let (store, thread) = ferry(&folder.0, json!({"port": "Gull", "toll": 3})).await;
    let Ok(ActionExecution::AwaitingChoice(_)) =
        call(&store, "pledge_crossing", json!({"port": "Heron"})).await
    else {
        panic!("the player is asked")
    };
    let answer = async |option: &str| {
        let pending = store.call(|store| store.pending_mechanics_action(CAMPAIGN)).await.unwrap().unwrap();
        let command = ResolveMechanicsChoiceCommand {
            campaign_id: CAMPAIGN.into(),
            action_id: pending.action_id.clone(),
            resolution_id: format!("answer-{option}"),
            owner_id: OWNER.into(),
            expected_revision: pending.basis_revision,
            choice_id: pending.choice.choice_id.clone(),
            option_id: option.into(),
            session_id: None,
            choice_sequence: 0,
        };
        resolve_mechanics_choice(&store, OWNER, &command).await
    };
    let Err(refused) = answer("pledge").await else { panic!("the pledge is refused") };
    assert_eq!(
        refused.into_coded().message,
        "Sylvia could not carry it out, so nothing changed and the choice is still open"
    );
    assert_eq!(log(&snapshot(&store).await), json!({"port": "Gull", "toll": 3}));
    let named = |kept: &[J]| {
        let [record] = kept else { panic!("one record, not {kept:?}") };
        assert_eq!(
            (&record["rule"], &record["value"], &record["refused"]),
            (&json!("pledge_crossing"), &json!("definitions.tolls[port]"), &json!(true))
        );
    };
    named(&store.narration().mechanics_diagnostics());
    assert!(matches!(answer("keep").await, Ok(ActionExecution::Receipt(_))));
    named(&store.narration().mechanics_diagnostics());
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

/// The deck the hand walks.
fn deck() -> J {
    let hand = json!({"id": "hand", "map_id": "deck", "position": [0, 0, 0], "facing": [1, 0], "height": 5.5,
                      "footprint": {"kind": "circle", "radius": 1}, "active": true, "movement": "blocking",
                      "visibility": "opaque", "metadata": {}});
    let map = json!({"id": "deck", "revision": 1, "bounds": {"min": [-30, -30, 0], "max": [30, 30, 10]},
                     "grid": {"cell_size": 5, "unit": "ft", "origin": [-30, -30]},
                     "layers": [{"id": "boards", "min_elevation": 0, "max_elevation": 10}]});
    json!({"format": 1, "map": map, "geometry": [], "entities": [hand], "zones": [], "terrain": []})
}

/// Whichever part of a walk never ends, the call is refused in the words for a spot too far away and
/// nothing changes. Full Audit keeps which limit it was and where, which says that the rule is at fault.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rule_that_never_ends_is_refused_in_plain_words_and_leaves_a_record() {
    let folder = Scratch::new("walks");
    let (store, thread) = ferry(&folder.0, json!({"deck": deck()})).await;
    let before = snapshot(&store).await;
    // Each walk's part, the limit it goes past and where, and what it had used of its own and of the way's.
    let walks = [
        ("on the way", "operations", "on_the_way", Some((20_000, 3_000))),
        ("after it", "operations", "after_the_move", Some((20_000, 0))),
        ("the map", "map_records", "after_the_move", None),
    ];
    for (index, (part, limit, at, used)) in walks.into_iter().enumerate() {
        let Err(ActionError::Domain(DomainError::Rejected { mechanics, .. })) =
            call(&store, "walk_deck", json!({"part": part})).await
        else {
            panic!("{part}: the walk is refused")
        };
        assert_eq!(
            mechanics.expect("a refusal's details").refusal_reasons,
            ["The rules can't find a way there. Choose a nearer spot."],
            "{part}"
        );
        let mut kept = store.narration().mechanics_diagnostics();
        assert_eq!(kept.len(), index + 1, "{part}: {kept:?}");
        let mut record = kept.pop().unwrap();
        let mut taken =
            |field: &str| record.as_object_mut().unwrap().remove(field).unwrap().as_u64().unwrap();
        let taken = (taken("operations"), taken("route_operations"));
        assert!(used.map_or(taken.0 < 20_000, |used| taken == used), "{part}: {taken:?}");
        assert_eq!(
            record,
            json!({"kind": "ran_out_on_the_way", "package_id": PACKAGE, "tool_name": "walk_deck",
                   "limit": limit, "at": at, "legs": 1, "zones": 0})
        );
    }
    let after = snapshot(&store).await;
    assert_eq!((after.state.revision, log(&after)), (before.state.revision, log(&before)));
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

/// The player says no to the offer on the way, and the rest of the walk never ends. The walk is dropped
/// with the plain reason, and Full Audit keeps the same record as for any other walk that ran out.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_offer_whose_no_never_ends_leaves_a_record_too() {
    let folder = Scratch::new("asked");
    let (store, thread) = ferry(&folder.0, json!({"deck": deck()})).await;
    let before = snapshot(&store).await;
    let Ok(ActionExecution::AwaitingChoice(_)) =
        call(&store, "walk_deck", json!({"part": "once asked"})).await
    else {
        panic!("the walk asks first")
    };
    let no = SetMechanicsChoiceAsideCommand {
        campaign_id: CAMPAIGN.into(),
        action_id: "call-walk_deck".into(),
        request_id: "no-rest".into(),
        owner_id: OWNER.into(),
        choice_id: "rest".into(),
        choice_sequence: 0,
        session_id: None,
    };
    let Ok(ActionExecution::Receipt(receipt)) = set_mechanics_choice_aside(&store, OWNER, &no).await else {
        panic!("the walk is dropped")
    };
    assert_eq!(
        receipt.result["set_aside"]["decline_refused"],
        "The rules can't find a way there. Choose a nearer spot",
        "the card ends the sentence"
    );
    let kept = store.narration().mechanics_diagnostics();
    let [record] = &kept[..] else { panic!("one record, not {kept:?}") };
    assert_eq!(
        (&record["kind"], &record["tool_name"], &record["limit"], &record["at"]),
        (&json!("ran_out_on_the_way"), &json!("walk_deck"), &json!("operations"), &json!("after_the_move"))
    );
    assert_eq!(log(&snapshot(&store).await), log(&before));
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
