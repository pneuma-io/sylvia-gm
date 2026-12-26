//! The owner's options projection (`sylvia_app::authority::options`) on a ruleset made up for
//! these tests: a longboat crew who pull oars, raise signal flags and ring the bell. Its turn
//! resource is the oar stroke, which is neither an action nor a bonus action. The campaign is
//! real (installed, created, saved in SQLite); nothing here names another ruleset.

use serde_json::{json, Value as J};
use std::path::Path;
use std::sync::Arc;
use sylvia_agent::builder::ruleset_tests::{prepare_campaign, run_scenario};
use sylvia_app::action_sequences::{
    compose_action_sequence, ComposeRequest, PlayerActionAnswer, PlayerActionRequest,
};
use sylvia_app::authority::actions::{execute_action, ActionExecution};
use sylvia_app::authority::campaign_creation::create_campaign;
use sylvia_app::authority::campaign_panels::campaign_panels;
use sylvia_app::authority::direct_actions::{player_action, player_action_availability};
use sylvia_app::authority::options::player_options;
use sylvia_app::authority::sequence_owner::AuthoritySequences;
use sylvia_app::authority::{snapshots, turns};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources, BUNDLED_RIICHI_PACKAGES};
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_base::JsonMap;
use sylvia_domain::authority::{ActionCommand, ActionStatus, WriterRole};
use sylvia_owner::ruleset_test_worker::scenario_owner;
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

const CAMPAIGN: &str = "longboat";
const PACKAGE: &str = "example.rowing";
const TURN: &str = "scenario-turn-0";
const OWNER: &str = "crew-owner";

/// The crew's ruleset as Builder writes it.
const SOURCE: &str = "format: 1
id: example.rowing
version: 1.0.0
label: Rowing Crew
publisher: Example author
state_kinds:
  rower:
    type: object
    properties:
      strokes: {type: integer}
      max_strokes: {type: integer}
      rank: {type: integer}
      nerve: {type: integer}
      songs: {type: array, items: {type: string}}
resources:
  strokes:
    label: Oar stroke
    kind: rower
    field: strokes
    refresh: {at: turn_start, to: actor_state.max_strokes}
action_guarantees:
  format: 1
  boundaries:
    turn_start:
    - {tool: take_the_oar, holder: rower}
    turn_end: [ship_the_oar]
mechanic_families:
  pull:
    parameters:
    - {name: rower, type: entity_id, source: choice, resolve: entity, kind: rower}
    pre_conditions: []
    spends:
    - {resource: strokes, amount: 1, holder: rower}
    effects:
    - log: {message: The oar is pulled.}
    narrative: {}
  signal:
    parameters:
    - {name: rower, type: entity_id, source: choice, resolve: entity, kind: rower}
    - {name: flag, type: string, source: choice}
    pre_conditions:
    - condition: rower.nerve >= 1
      error: The rower is too shaken to signal.
      reason: Too shaken to signal.
    - condition: flag != 'black'
      error: Nobody raises the black flag. Check input 'flag'.
      reason: Nobody raises the black flag.
    effects:
    - log: {message: A flag is raised.}
    narrative: {}
  call:
    parameters:
    - {name: rower, type: entity_id, source: choice, resolve: entity, kind: rower}
    pre_conditions: []
    effects:
    - log: {message: The captain calls the stroke.}
    narrative: {}
  oar:
    parameters:
    - {name: rower, type: entity_id, source: choice, resolve: entity, kind: rower}
    pre_conditions: []
    effects:
    - log: {message: A rower takes the oar.}
    narrative: {}
  ship:
    parameters:
    - {name: rower, type: entity_id, source: choice, resolve: entity, kind: rower}
    pre_conditions: []
    effects:
    - log: {message: The oar is shipped.}
    narrative: {}
  hail:
    parameters:
    - {name: rower, type: entity_id, source: choice, resolve: entity, kind: rower}
    - {name: voice, type: entity_id, source: choice, resolve: entity, kind: rower}
    pre_conditions:
    - condition: voice.nerve >= 1
      error: The voice fails. Check input 'voice'.
      reason: Your voice fails.
    effects:
    - log: {message: A rower hails the shore.}
    narrative: {}
  password:
    parameters:
    - {name: rower, type: entity_id, source: choice, resolve: entity, kind: rower}
    - {name: word, type: string, source: choice}
    - {name: echo, type: string, source: choice}
    pre_conditions:
    - condition: echo != 'black'
      error: Nobody repeats that word. Check input 'echo'.
      reason: Nobody repeats that word.
    effects:
    - log: {message: The word is passed.}
    narrative: {}
  bell:
    parameters: []
    pre_conditions: []
    effects:
    - log: {message: The bell rings.}
    narrative: {}
public_actions:
- {name: pull_oar, family: pull, description: Pull the oar., configure: {}, capability: example.rowing.crew,
   state_predicates: [], turn_statuses: [open], writers: [dm], reference_availability: included,
   gameplay_resolution: engine_family, deterministic_part: null, gm_part: null}
- {name: raise_signal, family: signal, description: Raise a signal flag., configure: {},
   capability: example.rowing.crew, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
- {name: call_the_stroke, family: call, description: Call the stroke., configure: {},
   capability: example.rowing.crew, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
- {name: take_the_oar, family: oar, description: Begin a rower's turn., configure: {},
   capability: example.rowing.crew, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
- {name: ship_the_oar, family: ship, description: End a rower's turn., configure: {},
   capability: example.rowing.crew, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
- {name: hail_the_shore, family: hail, description: Hail the shore., configure: {},
   capability: example.rowing.crew, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
- {name: pass_the_word, family: password, description: Pass the word along., configure: {},
   capability: example.rowing.crew, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
- {name: ring_bell, family: bell, description: Ring the bell., configure: {}, capability: example.rowing.crew,
   state_predicates: [], turn_statuses: [open], writers: [dm], reference_availability: included,
   gameplay_resolution: engine_family, deterministic_part: null, gm_part: null}
private_mechanics: []
definitions:
  flags: [blue, black]
  drills:
  - {label: Rowing, weight: 2, rank: 1, note: Keeps the stroke.}
  - {label: Steering, weight: 3, rank: 2}
  - {weight: 1, rank: 1, note: A drill with no name.}
participant_artifacts:
- kind: rower
  schema_id: example.rowing.rower.v1
  entity_kind: rower
  schema:
    $id: example.rowing.rower.v1
    type: object
    required: [name, control]
    properties:
      name: {type: string, minLength: 1, maxLength: 32}
      control: {type: string, enum: [player]}
    additionalProperties: false
  entity_state_schema: {type: object, properties: {}, additionalProperties: true}
  initial_state_calculations: []
state_schemas:
- {key: state, schema: {type: object}, references: [], visibility: engine}
- {key: entities, schema: {type: object}, references: [], visibility: engine}
- {key: combat, schema: {type: object}, references: [], visibility: engine}
model_decision_boundary:
  active_actor: {namespace: example.rowing, key: combat.rowing_now}
  actor_entities: {namespace: example.rowing, key: entities}
  participant_control: {field: control, player_values: [player]}
  default_owner: gm
ui_surfaces:
- id: crew
  capability: example.rowing.crew
  renderer: unit_list
  source:
    kind: object
    fields:
      participants: {kind: participants, kinds: [rower]}
      entities: {kind: state, namespace: example.rowing, key: entities}
      character_lines:
        kind: literal
        value:
          drills:
            label: Drills
            from: definitions.drills
            text: value.label
            number: actor_state.rank * value.weight
            note: value.note
            marked: actor_state.rank >= value.rank
          songs:
            label: Songs
            from: actor_state.songs
            text: value
  actions:
  - id: pull-oar
    label: Pull
    intent: pull_oar
    params: {}
    bindings: {rower: actor}
    granted_when: 'true'
  - id: raise-signal
    label: Signal
    intent: raise_signal
    params: {}
    bindings: {rower: actor}
    granted_when: 'true'
    choices:
      flag: {from: definitions.flags, label: value}
  - id: call-the-stroke
    label: Call the stroke
    intent: call_the_stroke
    params: {}
    bindings: {rower: actor}
    granted_when: actor_state.rank >= 2
  - id: hail-the-shore
    label: Hail the shore
    intent: hail_the_shore
    params: {}
    bindings: {rower: actor}
    granted_when: 'true'
  - id: pass-the-word
    label: Pass the word
    intent: pass_the_word
    params: {}
    bindings: {rower: actor}
    granted_when: 'true'
    choices:
      word: {from: definitions.flags, label: value}
  - id: ship-the-oar
    label: Ship the oar
    intent: ship_the_oar
    params: {}
    bindings: {rower: actor}
    granted_when: 'true'
  - id: ask-for-rest
    label: Ask for a rest
    say: I ask the captain for a rest.
    granted_when: actor.data.name == 'Bo'
  - id: ring-bell
    label: Ring the bell
    intent: ring_bell
    params: {}
    granted_when: 'true'
operating_guide: null
";

async fn open(path: &Path) -> (StoreHandle, StoreThread) {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None))
    })
    .await
    .unwrap()
    .unwrap()
}

async fn close(store: StoreHandle, thread: StoreThread) {
    drop(store);
    let _ = tokio::task::spawn_blocking(move || thread.join()).await;
}

fn rower(id: &str, name: &str) -> J {
    json!({"id": id, "kind": "rower", "schema_id": "example.rowing.rower.v1",
           "data": {"name": name, "control": "player"}})
}

/// Declare `tool`'s `input` as a copy of `source`, as a package record does. A ruleset source has no
/// words for it.
fn declare_copy(record: &mut JsonMap, tool: &str, input: &str, source: &str) {
    let tools = record.get_mut("tools").and_then(J::as_array_mut).expect("the record lists its tools");
    let tool = tools.iter_mut().find(|listed| listed["name"] == tool).expect("the tool is listed");
    tool["input_schema"]["properties"][input]["x-sylvia-gm-derived"] =
        json!({"kind": "copy", "source": source});
}

/// Declare `raise_signal`'s `reach`, when the rules have it, as a distance Sylvia measures.
fn declare_measured_reach(record: &mut JsonMap) {
    let tools = record.get_mut("tools").and_then(J::as_array_mut).expect("the record lists its tools");
    let signal = tools.iter_mut().find(|listed| listed["name"] == "raise_signal").expect("listed");
    if let Some(reach) = signal["input_schema"]["properties"].get_mut("reach") {
        reach["x-sylvia-gm-fact"] = json!({"fact": "distance", "from": "rower", "to": "rower"});
    }
}

/// The crew's campaign: Ann, a mate (rank 2, steady), and Bo, a hand (rank 1, shaken).
async fn crew(directory: &Path) -> (StoreHandle, StoreThread) {
    crew_on(directory, SOURCE).await
}

fn archive(source: &str) -> Vec<u8> {
    let mut compiled = compile_ruleset_source(source.as_bytes()).expect("the crew's ruleset compiles");
    declare_copy(&mut compiled.draft.record, "hail_the_shore", "voice", "rower");
    declare_copy(&mut compiled.draft.record, "pass_the_word", "echo", "word");
    declare_measured_reach(&mut compiled.draft.record);
    materialize_package_archive(&[compiled.draft]).expect("the crew's ruleset archives").archive
}

/// The crew's campaign on the rules in `source`.
async fn crew_on(directory: &Path, source: &str) -> (StoreHandle, StoreThread) {
    crew_in(directory, source, &json!([{"key": "entities", "value": crew_records()}])).await
}

/// Ann and Bo as their campaign saves them.
fn crew_records() -> J {
    json!({
        "ann": {"strokes": 1, "max_strokes": 2, "rank": 2, "nerve": 1, "songs": ["The Long Haul"]},
        "bo": {"strokes": 0, "max_strokes": 2, "rank": 1, "nerve": 0},
    })
}

/// [`crew_on`] with the state its campaign starts in.
async fn crew_in(directory: &Path, source: &str, state: &J) -> (StoreHandle, StoreThread) {
    let archive = archive(source);
    let scenario = json!({
        "participants": [rower("ann", "Ann"), rower("bo", "Bo")],
        "initial_state": state,
    });
    let (store, thread) = open(&directory.join("crew.sqlite3")).await;
    let mut create =
        prepare_campaign(&store, &archive, scenario.as_object().unwrap()).await.expect("prepared");
    create.campaign_id = Some(CAMPAIGN.into());
    create_campaign(&store, &create).await.expect("created");
    (store, thread)
}

/// The Game Master's call of `tool`, committed.
async fn call(store: &StoreHandle, sequence: &mut usize, tool: &str, parameters: J) {
    *sequence += 1;
    let revision = snapshots::snapshot(store, CAMPAIGN).await.unwrap().state.revision;
    let command = ActionCommand {
        campaign_id: CAMPAIGN.into(),
        action_id: format!("call-{sequence}"),
        idempotency_key: format!("key-{sequence}"),
        owner_id: OWNER.into(),
        writer: WriterRole::Dm,
        expected_revision: revision,
        turn_id: TURN.into(),
        package_id: PACKAGE.into(),
        tool_name: tool.into(),
        parameters: parameters.as_object().cloned().unwrap_or_default(),
        initiating_session_id: None,
    };
    match execute_action(store, OWNER, &command).await {
        Ok(ActionExecution::Receipt(receipt)) => {
            assert_eq!(receipt.status, ActionStatus::Committed, "{tool}")
        }
        other => panic!("{tool}: {other:?}"),
    }
}

fn character<'a>(options: &'a J, id: &str) -> &'a [J] {
    options["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|character| character["id"] == id)
        .and_then(|character| character["options"].as_array())
        .map_or(&[], Vec::as_slice)
}

fn option<'a>(options: &'a [J], action: &str) -> Option<&'a J> {
    options.iter().find(|option| option["action"] == action)
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

/// A test's own folder, deleted when it ends.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Scratch {
    let path = std::env::temp_dir().join(format!("sylvia-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    Scratch(path)
}

#[test]
fn a_control_a_character_doesnt_have_isnt_listed_for_it() {
    runtime().block_on(async {
        let directory = scratch("options-granted");
        let (store, thread) = crew(directory.path()).await;
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        assert!(option(character(&options, "ann"), "call-the-stroke").is_some(), "{options:#}");
        assert!(option(character(&options, "bo"), "call-the-stroke").is_none(), "{options:#}");
        // A control that binds no character is listed once.
        let shared = options["shared"].as_array().unwrap();
        assert_eq!(shared.iter().filter(|option| option["action"] == "ring-bell").count(), 1);
        close(store, thread).await;
    });
}

#[test]
fn a_control_that_only_asks_the_game_master_says_so_and_is_never_refused() {
    runtime().block_on(async {
        let directory = scratch("options-asks");
        let (store, thread) = crew(directory.path()).await;
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        // Only a hand has it, though it runs no tool.
        assert!(option(character(&options, "ann"), "ask-for-rest").is_none(), "{options:#}");
        let rest = option(character(&options, "bo"), "ask-for-rest").unwrap();
        assert_eq!((rest["asks_gm"].clone(), rest["available"].clone()), (json!(true), json!(true)));
        assert_eq!((rest["reason"].clone(), rest["cost"].clone()), (J::Null, J::Null));
        // A control that runs a tool doesn't ask, whether it can be used or not.
        assert_eq!(option(character(&options, "bo"), "raise-signal").unwrap()["asks_gm"], false);
        close(store, thread).await;
    });
}

#[test]
fn an_option_says_whether_it_can_be_done_now_why_not_and_what_it_costs() {
    runtime().block_on(async {
        let directory = scratch("options-cost");
        let (store, thread) = crew(directory.path()).await;
        let mut sequence = 0;
        // Turns run once a rower takes the oar: from then on strokes are counted.
        call(&store, &mut sequence, "take_the_oar", json!({"rower": "ann"})).await;
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        let ann = option(character(&options, "ann"), "pull-oar").unwrap();
        assert_eq!(ann["available"], true, "{ann:#}");
        // What the turn gives and what is left, in the Ruleset's own words.
        let turn: Vec<&J> =
            options["characters"].as_array().unwrap().iter().map(|item| &item["turn"]).collect();
        let strokes =
            |left: i64| json!([{"resource": "strokes", "label": "Oar stroke", "left": left, "full": 2}]);
        assert_eq!(turn, vec![&strokes(2), &strokes(0)]);
        assert_eq!(ann["cost"]["text"], "1 Oar stroke");
        // Its rules say what a stroke costs, and say nothing of the signal's cost.
        assert_eq!(ann["cost_declared"], true);
        assert_eq!(option(character(&options, "bo"), "raise-signal").unwrap()["cost_declared"], false);
        assert_eq!(ann["cost"]["spends"][0]["alternatives"][0]["resource"], "strokes");
        let bo = option(character(&options, "bo"), "pull-oar").unwrap();
        assert_eq!(bo["available"], false, "{bo:#}");
        assert_eq!(bo["reason"], "No Oar stroke left");
        let shaken = option(character(&options, "bo"), "raise-signal").unwrap();
        assert_eq!(
            (shaken["available"].clone(), shaken["reason"].clone()),
            (json!(false), json!("Too shaken to signal."))
        );
        close(store, thread).await;
    });
}

const MEASURED_GUARANTEES: &str = "action_guarantees:
  format: 1
  facts: {tool: measure_the_reach, supports: [distance]}
";
const MEASURING_FAMILY: &str = "mechanic_families:
  measure:
    parameters: []
    pre_conditions: []
    effects:
    - log: {message: The reach is measured.}
    narrative: {}
";
const MEASURING_TOOL: &str = "private_mechanics:
- {name: measure_the_reach, family: measure, description: Measure the reach., configure: {}}
";

/// The crew's rules with a measured `reach` in `raise_signal`, whose measuring tool answers nothing.
/// `states` are the state conditions the action needs to be offered at all.
fn signals_with_reach(states: &str) -> String {
    let flag = "    - {name: flag, type: string, source: choice}\n";
    let action =
        "Raise a signal flag., configure: {},\n   capability: example.rowing.crew, state_predicates: [";
    assert!(SOURCE.contains(flag) && SOURCE.contains(action));
    SOURCE
        .replace("action_guarantees:\n  format: 1\n", MEASURED_GUARANTEES)
        .replace("mechanic_families:\n", MEASURING_FAMILY)
        .replace("private_mechanics: []\n", MEASURING_TOOL)
        .replace(flag, &format!("{flag}    - {{name: reach, type: number, source: choice}}\n"))
        .replace(action, &format!("{action}{states}"))
}

/// Each flag Ann can raise, with why it can't be picked.
fn flags(options: &J) -> Vec<(J, J)> {
    let signal = option(character(options, "ann"), "raise-signal").unwrap();
    let values = signal["choices"]["flag"]["values"].as_array().unwrap();
    values.iter().map(|value| (value["label"].clone(), value["reason"].clone())).collect()
}

/// An action its rules withdraw for now (its state conditions don't hold) still says why in the
/// Ruleset's words while the player's pick, and a distance measured from it, are open.
#[test]
fn a_withdrawn_action_with_a_measured_input_keeps_the_rulesets_reason() {
    runtime().block_on(async {
        let directory = scratch("options-withdrawn");
        let source = signals_with_reach("{namespace: example.rowing, key: combat.flags_out, equals: true}");
        let (store, thread) = crew_on(directory.path(), &source).await;
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        let reason = |who: &str| option(character(&options, who), "raise-signal").unwrap()["reason"].clone();
        assert_eq!(reason("bo"), "Too shaken to signal.");
        assert_eq!(reason("ann"), "This action isn't available right now");
        assert_eq!(flags(&options)[1], (json!("black"), json!("Nobody raises the black flag.")));
        close(store, thread).await;
    });
}

/// A pick whose distance can't be measured is off alone, in the Ruleset's words when its rules
/// refuse the pick anyway. The character's other controls keep their answers.
#[test]
fn a_pick_that_cannot_be_measured_is_off_alone() {
    runtime().block_on(async {
        let directory = scratch("options-unmeasured");
        let (store, thread) = crew_on(directory.path(), &signals_with_reach("")).await;
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        assert_eq!(
            flags(&options),
            vec![
                (json!("blue"), json!("Sylvia can't measure this on the map")),
                (json!("black"), json!("Nobody raises the black flag.")),
            ]
        );
        let call = option(character(&options, "ann"), "call-the-stroke").unwrap();
        assert_eq!(call["available"], true, "{call:#}");
        close(store, thread).await;
    });
}

/// A tool that takes its creature from the turn has none to take before anyone has a turn. What the
/// Ruleset says about the fight itself is still the reason, in the words that are for the player.
#[test]
fn an_action_of_the_turn_says_the_rulesets_reason_when_nobody_has_a_turn() {
    runtime().block_on(async {
        let directory = scratch("options-no-turn");
        let flag = "    - {name: flag, type: string, source: choice}\n    pre_conditions:\n";
        assert!(SOURCE.contains(flag));
        let source = SOURCE.replace(
            flag,
            "    - {name: flag, type: string, source: choice}
    - {name: caller, type: entity_id, source: state, from_state: combat.rowing_now, resolve: entity,
       kind: rower}
    pre_conditions:
    - condition: caller.nerve >= 1
      error: The caller is too shaken.
    - condition: combat.under_way == true
      error: No package race is under way.
    - condition: combat.under_way == true
      error: Signals wait for the race. Check input 'caller'.
",
        );
        let (store, thread) = crew_on(directory.path(), &source).await;
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        let signal = option(character(&options, "ann"), "raise-signal").unwrap();
        assert_eq!(
            (&signal["available"], &signal["reason"]),
            (&json!(false), &json!("Signals wait for the race."))
        );
        close(store, thread).await;
    });
}

/// The panel's data holds each character's own lines, worked out from the ruleset's expressions. A
/// number, a note or a whole line that can't be worked out is left out, not shown as zero.
#[test]
fn a_panel_shows_each_characters_lines_worked_out() {
    runtime().block_on(async {
        let directory = scratch("options-lines");
        let (store, thread) = crew(directory.path()).await;
        let panels = json!(campaign_panels(&store, CAMPAIGN, None).await.unwrap());
        let crew = panels["surfaces"].as_array().unwrap().iter().find(|surface| surface["id"] == "crew");
        let drills = |rowing: i64, steering: i64, steers: bool| {
            json!({"label": "Drills", "rows": [
                {"text": "Rowing", "number": rowing, "note": "Keeps the stroke.", "marked": true},
                {"text": "Steering", "number": steering, "marked": steers},
            ]})
        };
        let songs = json!({"label": "Songs",
                           "rows": [{"text": "The Long Haul", "marked": false}]});
        assert_eq!(
            crew.unwrap()["data"]["character_lines"],
            json!({"ann": {"drills": drills(4, 6, true), "songs": songs}, "bo": {"drills": drills(2, 3, false)}})
        );
        close(store, thread).await;
    });
}

#[test]
fn each_value_of_a_choice_is_decided_on_its_own() {
    runtime().block_on(async {
        let directory = scratch("options-choices");
        let (store, thread) = crew(directory.path()).await;
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        let signal = option(character(&options, "ann"), "raise-signal").unwrap();
        // The flag is still to pick, so the option itself is offered.
        assert_eq!((signal["available"].clone(), signal["open"].clone()), (json!(true), json!(["flag"])));
        let values = signal["choices"]["flag"]["values"].as_array().unwrap();
        let shown: Vec<(J, J, J)> = values
            .iter()
            .map(|value| (value["label"].clone(), value["available"].clone(), value["reason"].clone()))
            .collect();
        assert_eq!(
            shown,
            vec![
                (json!("blue"), json!(true), J::Null),
                (json!("black"), json!(false), json!("Nobody raises the black flag.")),
            ]
        );
        close(store, thread).await;
    });
}

/// A control binds what the player chooses; an input its tool declares as a copy of another is
/// filled from that one, and stays open while that one is still to pick.
#[test]
fn a_copied_input_follows_the_input_it_copies() {
    runtime().block_on(async {
        let directory = scratch("options-copies");
        let (store, thread) = crew(directory.path()).await;
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        let hail = |who: &str| option(character(&options, who), "hail-the-shore").unwrap().clone();
        assert_eq!((hail("ann")["available"].clone(), hail("ann")["open"].clone()), (json!(true), json!([])));
        assert_eq!(
            (hail("bo")["available"].clone(), hail("bo")["reason"].clone()),
            (json!(false), json!("Your voice fails."))
        );
        let word = option(character(&options, "ann"), "pass-the-word").unwrap();
        assert_eq!(word["available"], true, "{word:#}");
        let reasons: Vec<J> = word["choices"]["word"]["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value["reason"].clone())
            .collect();
        assert_eq!(reasons, vec![J::Null, json!("Nobody repeats that word.")]);
        close(store, thread).await;
    });
}

#[test]
fn an_option_and_the_availability_check_give_one_answer() {
    runtime().block_on(async {
        let directory = scratch("options-one");
        let (store, thread) = crew(directory.path()).await;
        let mut sequence = 0;
        call(&store, &mut sequence, "take_the_oar", json!({"rower": "ann"})).await;
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        let revision = options["revision"].as_i64().unwrap();
        for who in ["ann", "bo"] {
            // One that only gives the player words runs nothing, so there is nothing to check.
            let whole = |option: &&J| option["open"] == json!([]) && option["asks_gm"] == false;
            for listed in character(&options, who).iter().filter(whole) {
                let request = json!([step_on(&listed["surface"], &listed["action"], who)]);
                let checked = player_action_availability(&store, CAMPAIGN, revision, &request, &json!([]))
                    .await
                    .unwrap();
                let result = &checked["results"][0];
                let cost = result.get("cost").cloned().unwrap_or(J::Null);
                assert_eq!(
                    (result["available"].clone(), result["reason"].clone(), cost),
                    (listed["available"].clone(), listed["reason"].clone(), listed["cost"].clone()),
                    "{who} {}",
                    listed["action"]
                );
            }
        }
        close(store, thread).await;
    });
}

#[test]
fn a_campaign_not_in_play_offers_nothing_and_says_why() {
    runtime().block_on(async {
        let directory = scratch("options-busy");
        let (store, thread) = crew(directory.path()).await;
        let mut sequence = 0;
        call(&store, &mut sequence, "take_the_oar", json!({"rower": "ann"})).await;
        let _turn = sylvia_app::authority::turns::complete_turn(&store, CAMPAIGN, TURN).await;
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        for listed in character(&options, "ann") {
            assert_eq!(listed["available"], false, "{listed:#}");
            assert_eq!(listed["reason"], "Gameplay is unavailable in this session");
        }
        close(store, thread).await;
    });
}

/// A queued step, as the page and the availability check name it.
fn step(action: &str, rower: &str) -> J {
    step_on(&json!("crew"), &json!(action), rower)
}

fn step_on(panel: &J, action: &J, rower: &str) -> J {
    json!({"source": {"kind": "panel", "surface_id": panel, "action_id": action}, "selection": {"actor": rower}})
}

#[test]
fn an_option_counts_what_the_steps_already_queued_will_spend() {
    runtime().block_on(async {
        let directory = scratch("options-queued");
        let (store, thread) = crew(directory.path()).await;
        let mut sequence = 0;
        call(&store, &mut sequence, "take_the_oar", json!({"rower": "ann"})).await;
        let answers = async |queued: J, rower: &str, action: &str| {
            let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &queued).await.unwrap());
            let shown = option(character(&options, rower), action).unwrap().clone();
            // The check on the pick says the same.
            let revision = snapshots::snapshot(&store, CAMPAIGN).await.unwrap().state.revision;
            let request = json!([step(action, rower)]);
            let checked =
                player_action_availability(&store, CAMPAIGN, revision, &request, &queued).await.unwrap();
            assert_eq!(checked["results"][0]["reason"], shown["reason"], "{action}");
            (shown["available"].clone(), shown["reason"].clone())
        };
        let pull = || step("pull-oar", "ann");
        let spent = json!("No Oar stroke left after the steps already queued.");
        // Ann holds two strokes this turn.
        assert_eq!(answers(json!([]), "ann", "pull-oar").await, (json!(true), J::Null));
        assert_eq!(answers(json!([pull()]), "ann", "pull-oar").await, (json!(true), J::Null));
        assert_eq!(answers(json!([pull(), pull()]), "ann", "pull-oar").await, (json!(false), spent));
        // Something else she can do costs no stroke; what Bo can do isn't hers to spend.
        assert_eq!(answers(json!([pull(), pull()]), "ann", "hail-the-shore").await, (json!(true), J::Null));
        let bo = answers(json!([]), "bo", "pull-oar").await;
        assert_eq!(answers(json!([pull(), pull()]), "bo", "pull-oar").await, bo);
        // A step that doesn't resolve now takes nothing.
        assert_eq!(answers(json!([step("gone", "ann"), pull()]), "ann", "pull-oar").await.0, true);
        // Nothing follows the turn's queued end.
        let ended = (json!(false), json!("Ship the oar is already queued."));
        assert_eq!(answers(json!([step("ship-the-oar", "ann")]), "ann", "pull-oar").await, ended);
        // Asking changed nothing.
        assert_eq!(answers(json!([]), "ann", "pull-oar").await, (json!(true), J::Null));
        close(store, thread).await;
    });
}

const GIVING_FAMILIES: &str = "mechanic_families:
  tune:
    parameters:
    - {name: rower, type: entity_id, source: choice, resolve: entity, kind: rower}
    pre_conditions: []
    effects:
    - set: {field: rower.nerve, value: rower.nerve + 1}
    narrative: {}
  dare:
    parameters:
    - {name: rower, type: entity_id, source: choice, resolve: entity, kind: rower}
    pre_conditions: []
    effects:
    - dice: {expression: d6}
      store_as: _dared
    - set: {field: rower.nerve, value: _dared}
    narrative: {}
";

/// The crew's rules with two ways to find nerve: a tune, which always gives some, and a dare, which
/// rolls for it.
fn with_ways_to_find_nerve() -> String {
    let action = |name: &str, family: &str| {
        format!(
            "- {{name: {name}, family: {family}, description: Find some nerve., configure: {{}},\n   \
             capability: example.rowing.crew, state_predicates: [], turn_statuses: [open], writers: [dm],\n   \
             reference_availability: included, gameplay_resolution: engine_family,\n   \
             deterministic_part: null, gm_part: null}}\n"
        )
    };
    let control = |id: &str, intent: &str| {
        format!(
            "  - id: {id}\n    label: {id}\n    intent: {intent}\n    params: {{}}\n    \
             bindings: {{rower: actor}}\n    granted_when: 'true'\n"
        )
    };
    let (actions, controls) = ("public_actions:\n", "  - id: ring-bell\n");
    assert!(SOURCE.contains(actions) && SOURCE.contains(controls));
    let tools = action("hum_a_tune", "tune") + &action("take_a_dare", "dare");
    let buttons = control("hum-a-tune", "hum_a_tune") + &control("take-a-dare", "take_a_dare");
    SOURCE
        .replace("mechanic_families:\n", GIVING_FAMILIES)
        .replace(actions, &format!("{actions}{tools}"))
        .replace(controls, &format!("{buttons}{controls}"))
}

/// A queued step runs on a copy for the steps behind it, so what it gives counts as what it spends
/// does. One that rolls can't be known before it runs, and the options say the queue isn't counted.
#[test]
fn what_a_queued_step_gives_opens_the_controls_behind_it() {
    runtime().block_on(async {
        let directory = scratch("options-given");
        let (store, thread) = crew_on(directory.path(), &with_ways_to_find_nerve()).await;
        let asked = async |queued: J| {
            json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &queued).await.unwrap())
        };
        let signal = |options: &J, rower: &str| {
            let shown = option(character(options, rower), "raise-signal").unwrap();
            (shown["available"].clone(), shown["reason"].clone())
        };
        let shaken = (json!(false), json!("Too shaken to signal."));
        // Bo is too shaken to signal, and the tune he hums first steadies him.
        let options = asked(json!([])).await;
        assert_eq!((signal(&options, "bo"), &options["queue_counted"]), (shaken.clone(), &json!(true)));
        let options = asked(json!([step("hum-a-tune", "bo")])).await;
        assert_eq!(
            (signal(&options, "bo"), &options["queue_counted"]),
            ((json!(true), J::Null), &json!(true))
        );
        // Ann's tune is hers.
        assert_eq!(signal(&asked(json!([step("hum-a-tune", "ann")])).await, "bo"), shaken);
        // A dare is rolled for: nobody knows yet.
        let options = asked(json!([step("take-a-dare", "bo")])).await;
        assert_eq!((signal(&options, "bo"), &options["queue_counted"]), (shaken.clone(), &json!(false)));
        // Asking changed nothing, and the run agrees with the answer.
        assert_eq!(signal(&asked(json!([])).await, "bo"), shaken);
        let mut sequence = 0;
        call(&store, &mut sequence, "hum_a_tune", json!({"rower": "bo"})).await;
        call(&store, &mut sequence, "raise_signal", json!({"rower": "bo", "flag": "blue"})).await;
        close(store, thread).await;
    });
}

/// The crew's rules where the oar's button is named for how steady the rower is, and a tune is what
/// the panel's equipment calls a switch. At nerve 2 the rule gives an id, which is nobody's name.
fn with_a_named_oar() -> String {
    let source = with_ways_to_find_nerve();
    let pull = "    - {resource: strokes, amount: 1, holder: rower}\n    effects:\n    \
                - log: {message: The oar is pulled.}\n    narrative: {}\n";
    let private = "private_mechanics: []\n";
    let lines = "      character_lines:\n";
    for found in [pull, private, lines] {
        assert_eq!(source.matches(found).count(), 1, "{found}");
    }
    let family = "    metadata: {player_controls: {named_by: name_the_pull}}
  oar_name:
    parameters:
    - {name: rower, type: entity_id, source: choice, resolve: entity, kind: rower}
    pre_conditions:
    - condition: rower.nerve <= 3
      error: A rower this bold can't be named for.
    effects:
    - set:
        field: _control_name
        value: \"if(rower.nerve == 0, null, if(rower.nerve == 1, 'Pull steadily',
          if(rower.nerve == 2, 'pull_steadily', 'Pull hard')))\"
    narrative: {}
";
    let rule = "private_mechanics:
- {name: name_the_pull, family: oar_name, description: Name the pull., configure: {}}
";
    let equipment = "      equipment:
        kind: literal
        value: {sets: [{id: ready, prepare_action: hum-a-tune}]}
";
    source
        .replace(pull, &format!("{pull}{family}"))
        .replace(private, rule)
        .replace(lines, &format!("{equipment}{lines}"))
}

/// A Ruleset can say what a button is called for one character at one moment. The button, the queued
/// step and the confirmation say the same name, and behind a queued switch it is the name the switch
/// leaves. Where the rule gives no name a player could read, the button keeps the one it declares.
#[test]
fn a_control_is_called_what_the_ruleset_calls_it_at_this_moment() {
    runtime().block_on(async {
        // An app that can't name a control is told so, and not left with one it can't use.
        let compiled = compile_ruleset_source(with_a_named_oar().as_bytes()).unwrap();
        assert!(compiled.required_engine_features.iter().any(|name| name == "player_control_names.v1"));
        let directory = scratch("options-named");
        let (store, thread) = crew_on(directory.path(), &with_a_named_oar()).await;
        let mut sequence = 0;
        call(&store, &mut sequence, "take_the_oar", json!({"rower": "ann"})).await;
        let named = async |queued: J, rower: &str| {
            let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &queued).await.unwrap());
            option(character(&options, rower), "pull-oar").unwrap()["label"].clone()
        };
        let tune = |rower: &str| step("hum-a-tune", rower);
        // Ann is steady and Bo is shaken, for whom the rule has no name.
        assert_eq!(named(json!([]), "ann").await, "Pull steadily");
        assert_eq!(named(json!([]), "bo").await, "Pull");
        // Behind the switches each has queued, and nobody else's.
        assert_eq!(named(json!([tune("bo")]), "bo").await, "Pull steadily");
        assert_eq!(named(json!([tune("bo")]), "ann").await, "Pull steadily");
        assert_eq!(named(json!([tune("ann"), tune("ann")]), "ann").await, "Pull hard");
        // An id is no name, and neither is a refusal.
        assert_eq!(named(json!([tune("ann")]), "ann").await, "Pull");
        assert_eq!(named(json!([tune("ann"), tune("ann"), tune("ann")]), "ann").await, "Pull");
        // A control no rule names keeps its label.
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        assert_eq!(option(character(&options, "ann"), "raise-signal").unwrap()["label"], "Signal");

        let session = "crew-session";
        turns::create_agent_session(
            &store,
            CAMPAIGN,
            WriterRole::Dm,
            "crew",
            "crew/scripted",
            Some(session),
            None,
            None,
        )
        .await
        .unwrap();
        let revision = snapshots::snapshot(&store, CAMPAIGN).await.unwrap().state.revision;
        // The confirmation's title.
        let pull = step("pull-oar", "ann");
        let asked = PlayerActionRequest {
            campaign_id: CAMPAIGN.into(),
            source: pull["source"].clone(),
            operation_id: "pull".into(),
            expected_revision: revision,
            selection: pull["selection"].clone(),
            session_id: Some(session.into()),
            confirmation: None,
            preview_only: true,
        };
        match player_action(&store, OWNER, &asked).await.unwrap() {
            PlayerActionAnswer::Preview(preview) => assert_eq!(preview["label"], "Pull steadily"),
            other => panic!("{other:?}"),
        }
        // The queue's rows, each named for what the steps before it leave.
        let steps: Vec<J> = [pull.clone(), tune("ann"), tune("ann"), pull]
            .into_iter()
            .enumerate()
            .map(|(index, mut step)| {
                step["step_id"] = json!(format!("step-{index}"));
                step
            })
            .collect();
        let queue = compose_action_sequence(
            &AuthoritySequences::new(&store, OWNER),
            &ComposeRequest {
                campaign_id: CAMPAIGN.into(),
                session_id: session.into(),
                sequence_id: "queue".into(),
                expected_revision: json!(revision),
                steps: J::Array(steps),
                expected_version: json!(0),
            },
            false,
        )
        .await
        .unwrap();
        let rows: Vec<&J> = queue["steps"].as_array().unwrap().iter().map(|step| &step["label"]).collect();
        assert_eq!(rows, ["Pull steadily", "hum-a-tune", "hum-a-tune", "Pull hard"]);
        close(store, thread).await;
    });
}

/// The crew's rules where the oar's button has the name `value` works out. The pull also takes a
/// rower beside, the same rower as plain text, and a pace.
fn with_a_name_from(value: &str) -> String {
    let rower = "    - {name: rower, type: entity_id, source: choice, resolve: entity, kind: rower}\n";
    let more =
        "    - {name: mate, type: entity_id, source: choice, resolve: entity, kind: rower, required: false}
    - {name: beside, type: string, source: choice, required: false}
    - {name: pace, type: string, source: choice, required: false}
";
    let pull = format!("  pull:\n    parameters:\n{rower}");
    let logged = "    - log: {message: The oar is pulled.}\n    narrative: {}\n";
    let private = "private_mechanics: []\n";
    let control = "    intent: pull_oar\n    params: {}\n";
    for found in [pull.as_str(), logged, private, control] {
        assert_eq!(SOURCE.matches(found).count(), 1, "{found}");
    }
    let family = format!(
        "    metadata: {{player_controls: {{named_by: name_the_pull}}}}\n  oar_name:\n    parameters:\n\
         {rower}{more}    pre_conditions: []\n    effects:\n    - set:\n        field: _control_name\n        \
         value: \"{value}\"\n    narrative: {{}}\n"
    );
    let rule = "private_mechanics:
- {name: name_the_pull, family: oar_name, description: Name the pull., configure: {}}
";
    SOURCE
        .replace(&pull, &format!("{pull}{more}"))
        .replace(logged, &format!("{logged}{family}"))
        .replace(private, rule)
        .replace(control, "    intent: pull_oar\n    params: {mate: bo, beside: bo, pace: slow}\n")
}

/// A button's name can't say whom it is about. What it may be read from is a closed list: the acting
/// character's own records, the action's inputs that aren't another creature, and what is true or
/// false of the fight. A rule that reads anything else gets nothing, and the button keeps its label.
#[test]
fn a_controls_name_is_read_from_nothing_about_another_creature() {
    runtime().block_on(async {
        for (value, shown) in [
            ("if(rower.nerve == 1, 'Pull steadily', null)", "Pull steadily"),
            ("if(pace == 'slow', 'Pull slowly', null)", "Pull slowly"),
            ("if(combat.under_way == true, 'Pull in time', null)", "Pull in time"),
            // Another creature's record, its id as plain text, whose turn it is, and the scene.
            ("if(mate.nerve == 0, 'Pull for the shaken', null)", "Pull"),
            ("if(mate != null, 'Pull with a mate', null)", "Pull"),
            ("if(beside != null, 'Pull beside a mate', null)", "Pull"),
            ("if(combat.rowing_now != null, 'Pull in turn', null)", "Pull"),
            ("if(state.captain != null, 'Pull for the captain', null)", "Pull"),
            // Another creature's name, though the character's own record holds it.
            ("'Pull ' + rower.songs[0]", "Pull"),
        ] {
            let directory = scratch("options-name-sources");
            let mut records = crew_records();
            records["ann"]["songs"] = json!(["With Bo"]);
            let state = json!([
                {"key": "entities", "value": records},
                {"key": "state", "value": {"captain": "Cass"}},
                {"key": "combat", "value": {"rowing_now": "bo", "under_way": true}},
            ]);
            let (store, thread) = crew_in(directory.path(), &with_a_name_from(value), &state).await;
            let options =
                json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
            assert_eq!(option(character(&options, "ann"), "pull-oar").unwrap()["label"], shown, "{value}");
            close(store, thread).await;
        }
    });
}

/// The name on a button is the player's alone. The Game Master is sent the press's result, whose
/// tool and message are the Ruleset's, and nowhere in the request, its tools included, the name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_controls_name_is_sent_to_no_model() {
    let directory = scratch("options-name-unsent");
    let mut pull = step("pull-oar", "ann");
    pull["step_id"] = json!("pull");
    let scenario = json!({
        "id": "named-button", "description": "A named button is pressed.", "covers": [], "rolls": [],
        "participants": [rower("ann", "Ann"), rower("bo", "Bo")],
        "initial_state": [{"key": "entities", "value": crew_records()}],
        "steps": [
            {"kind": "action_sequence", "steps": [pull], "expect": [
                {"subject": "receipt", "path": ["steps", 0, "label"], "equals": "Pull steadily"},
                {"subject": "receipt", "path": ["steps", 0, "status"], "equals": "committed"}]},
            {"kind": "gm_turn", "message": "I look to the shore.", "expect": [], "replies": [
                {"kind": "narration", "text": "The shore is near.", "expect_request": {
                    "contains": ["The oar is pulled."],
                    "omits_everywhere": ["Pull steadily", "pull steadily"]}}]},
        ]
    });
    let archive = archive(&with_a_named_oar());
    let result = J::Object(
        run_scenario(&archive, scenario.as_object().unwrap(), directory.path(), &scenario_owner).await,
    );
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// An app that ships no Ruleset it can read.
fn nothing_bundled() -> Arc<BundledPackages> {
    bundling(Path::new("no-such-archive"))
}

/// An app whose one Ruleset archive is `archive`, in place of the one it ships there.
fn bundling(archive: &Path) -> Arc<BundledPackages> {
    let mut sources = BundledSources::from_repository_root(Path::new("no-such-folder"));
    sources.riichi_archive = archive.to_owned();
    Arc::new(BundledPackages::new(sources))
}

/// The crew's rules at `version`, with a control's `granted_when` replaced, or left out.
fn rules(version: &str, grants: &[(&str, Option<&str>)]) -> String {
    let mut source = SOURCE.replacen("version: 1.0.0", &format!("version: {version}"), 1);
    for (control, granted_when) in grants {
        let at = source.find(&format!("  - id: {control}\n")).expect("the control is declared");
        let start = at + source[at..].find("    granted_when: ").expect("it says who has it");
        let end = start + source[start..].find('\n').unwrap() + 1;
        let line = granted_when.map(|value| format!("    granted_when: {value}\n")).unwrap_or_default();
        source.replace_range(start..end, &line);
    }
    source
}

async fn install(store: &StoreHandle, version: &str, grants: &[(&str, Option<&str>)]) {
    install_source(store, version, &rules(version, grants)).await;
}

async fn install_source(store: &StoreHandle, version: &str, source: &str) {
    let (archive, id) = (archive(source), format!("install-{version}"));
    let _operation = store.operation().unwrap();
    store
        .call(move |store| sylvia_app::package_library::install_package_archive(&*store, &archive, &id))
        .await
        .unwrap();
}

#[test]
fn older_rules_learn_who_has_a_control_from_a_newer_version_and_never_guess() {
    runtime().block_on(async {
        let directory = scratch("options-newer");
        let silent = ["call-the-stroke", "ask-for-rest", "raise-signal", "pass-the-word"];
        let (store, thread) =
            crew_on(directory.path(), &rules("1.2.0", &silent.map(|control| (control, None)))).await;
        let granted = async |rower: &str, action: &str| {
            let options =
                json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
            option(character(&options, rower), action).map(|option| option["granted"].clone())
        };
        let (yes, not_known) = (Some(json!(true)), Some(J::Null));
        // Nothing newer is installed, and an older version is never asked.
        install(&store, "1.1.0", &[("call-the-stroke", Some("'false'"))]).await;
        for rower in ["ann", "bo"] {
            assert_eq!(granted(rower, "call-the-stroke").await, not_known);
            assert_eq!(granted(rower, "ask-for-rest").await, not_known);
        }
        // Of two newer versions the newest answers: 1.10 comes after 1.9.
        let nobody = [("call-the-stroke", Some("'false'")), ("ask-for-rest", Some("'false'"))];
        let unrecorded = [
            ("raise-signal", Some("actor.data.no_such_field >= 1")),
            ("pass-the-word", Some("actor.data.no_such_field != null and actor.data.no_such_field >= 1")),
            ("pull-oar", Some("'false'")),
        ];
        install(&store, "1.10.0", &unrecorded).await;
        install(&store, "1.9.0", &nobody).await;
        assert_eq!(granted("ann", "call-the-stroke").await, yes);
        assert_eq!(granted("bo", "call-the-stroke").await, None);
        assert_eq!(granted("ann", "ask-for-rest").await, None);
        assert_eq!(granted("bo", "ask-for-rest").await, yes);
        // A field the campaign's rules don't declare and its character doesn't record hides nothing,
        // however the newer rules ask for it.
        assert_eq!(granted("ann", "raise-signal").await, not_known);
        assert_eq!(granted("ann", "pass-the-word").await, not_known);
        // The campaign's own word wins.
        assert_eq!(granted("ann", "pull-oar").await, yes);
        // A newer version never says what a control costs here, so the panel's hint still counts.
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        assert_eq!(option(character(&options, "ann"), "call-the-stroke").unwrap()["cost_declared"], false);
        close(store, thread).await;
    });
}

#[test]
fn a_newer_version_that_is_only_bundled_answers_without_being_installed() {
    runtime().block_on(async {
        let shipped = BUNDLED_RIICHI_PACKAGES[0].0;
        let named = |source: String| source.replacen(&format!("id: {PACKAGE}"), &format!("id: {shipped}"), 1);
        let silent = [("call-the-stroke", None), ("ask-for-rest", None), ("raise-signal", None)];
        let nobody = [("call-the-stroke", Some("'false'")), ("ask-for-rest", Some("'false'"))];
        let broken = [("raise-signal", Some("actor.data.no_such_field >= 1"))];
        let directory = scratch("options-bundled");
        let (store, thread) = crew_on(directory.path(), &named(rules("1.2.0", &silent))).await;
        let write = |version: &str, grants: &[(&str, Option<&str>)]| {
            let path = directory.path().join(format!("{version}.sylvia-gm-package"));
            std::fs::write(&path, archive(&named(rules(version, grants)))).unwrap();
            bundling(&path)
        };
        let granted = async |bundled: &Arc<BundledPackages>, rower: &str, action: &str| {
            let options = json!(player_options(&store, bundled, CAMPAIGN, &json!([])).await.unwrap());
            option(character(&options, rower), action).map(|option| option["granted"].clone())
        };
        let (yes, not_known) = (Some(json!(true)), Some(J::Null));
        let newer = write("1.10.0", &broken);
        assert_eq!(granted(&newer, "ann", "call-the-stroke").await, yes);
        assert_eq!(granted(&newer, "bo", "call-the-stroke").await, None);
        assert_eq!(granted(&newer, "bo", "ask-for-rest").await, yes);
        assert_eq!(granted(&newer, "ann", "raise-signal").await, not_known);
        // Reading it left the player's data as it was.
        let operation = store.operation().unwrap();
        let versions = store.call(move |store| store.published_versions(shipped)).await.unwrap();
        drop(operation);
        assert_eq!(versions.into_iter().map(|(version, _)| version).collect::<Vec<_>>(), ["1.2.0"]);
        // An app that ships the campaign's own version, an older one or a file it can't read has
        // nothing to add.
        for bundled in [write("1.2.0", &nobody), write("1.1.0", &nobody), nothing_bundled()] {
            assert_eq!(granted(&bundled, "bo", "call-the-stroke").await, not_known);
        }
        // An installed version later than the bundled one answers.
        install_source(&store, "1.11.0", &named(rules("1.11.0", &nobody))).await;
        assert_eq!(granted(&newer, "ann", "call-the-stroke").await, None);
        close(store, thread).await;
    });
}
