//! The owner's options projection (`sylvia_app::authority::options`) on a ruleset made up for
//! these tests: a longboat crew who pull oars, raise signal flags and ring the bell. Its turn
//! resource is the oar stroke, which is neither an action nor a bonus action. The campaign is
//! real (installed, created, saved in SQLite); nothing here names another ruleset.

use serde_json::{json, Value as J};
use std::path::Path;
use std::sync::Arc;
use sylvia_agent::builder::ruleset_tests::prepare_campaign;
use sylvia_app::action_sequences::{compose_action_sequence, ComposeRequest};
use sylvia_app::authority::actions::{execute_action, ActionExecution};
use sylvia_app::authority::campaign_creation::create_campaign;
use sylvia_app::authority::campaign_panels::campaign_panels;
use sylvia_app::authority::direct_actions::{
    player_action, player_action_availability, PlayerActionAnswer, PlayerActionRequest,
};
use sylvia_app::authority::options::player_options;
use sylvia_app::authority::sequence_owner::AuthoritySequences;
use sylvia_app::authority::snapshots;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources, BUNDLED_RIICHI_PACKAGES};
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_base::JsonMap;
use sylvia_domain::authority::{ActionCommand, ActionStatus, WriterRole};
use sylvia_domain::session::{SessionRecord, SessionRecordFields, SessionStatus};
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
  toll:
    parameters:
    - {name: rower, type: entity_id, source: choice, resolve: entity, kind: rower}
    - {name: peal, type: string, source: choice}
    - {name: times, type: integer, source: choice}
    - {name: words, type: string, source: choice, required: false}
    pre_conditions:
    - condition: peal != 'cracked'
      error: The bell is cracked. Check input 'peal'.
      reason: The bell is cracked.
    effects:
    - log: {message: 'Tolled {peal} {times}: {words}'}
    narrative: {}
  bell:
    parameters: []
    pre_conditions: []
    effects:
    - log: {message: The bell rings.}
    narrative: {}
  boats:
    parameters: []
    pre_conditions: []
    effects:
    - set: {field: _ours, value: []}
    - set: {field: _theirs, value: []}
    - set: {field: _boats, value: state.boats}
    - for_each:
        collection: _boats
        as: _boat
        do:
        - list_push: {list: _ours, value: _boat.rower}
          condition: _boat.side == 'ally' or (_boat.side == '' and _boat.crew)
        - list_push: {list: _theirs, value: _boat.rower}
          condition: _boat.side == 'hostile' or (_boat.side == '' and _boat.racing and not _boat.crew)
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
- {name: toll_the_peal, family: toll, description: Toll a peal., configure: {},
   capability: example.rowing.crew, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
- {name: ring_bell, family: bell, description: Ring the bell., configure: {}, capability: example.rowing.crew,
   state_predicates: [], turn_statuses: [open], writers: [dm], reference_availability: included,
   gameplay_resolution: engine_family, deterministic_part: null, gm_part: null}
private_mechanics:
- {name: tell_the_boats_apart, family: boats, description: Who rows for whom., configure: {}}
definitions:
  flags: [blue, black]
  rung: [alarm, vesper, cracked]
  peals:
    alarm: {label: The Alarm, most: 3, cry: 12}
    vesper: {label: Vespers, most: 1}
    cracked: {label: The Cracked Bell, most: 2}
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
- id: water
  capability: example.rowing.crew
  renderer: coordinate_map
  source:
    kind: object
    fields:
      scene: {kind: state, namespace: example.rowing, key: state.water}
      sides:
        kind: literal
        value: {rule: tell_the_boats_apart, ally: _ours, hostile: _theirs}
  actions:
  - id: wave
    label: Wave
    intent: hail_the_shore
    params: {}
    actor_reference: rower
    bindings: {rower: actor}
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
  - id: toll-the-peal
    label: Toll
    intent: toll_the_peal
    params: {}
    bindings: {rower: actor}
    granted_when: 'true'
    choices:
      peal: {from: definitions.rung, label: 'definitions.peals[value].label'}
      times:
        range: {min: '1', max: 'definitions.peals[peal].most'}
        per: peal
        label: if(definitions.peals[peal].most == 1, '', text(value) + ' times')
      words: {text: {max: 'definitions.peals[peal].cry'}, per: peal}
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

/// The water, with who each body is and the side its map records, if any.
fn water() -> J {
    let body = |id: &str, x: f64, side: Option<&str>| {
        let mut body = json!({"id": format!("boat-{id}"), "map_id": "bay", "position": [x, 0, 0],
               "footprint": {"kind": "circle", "radius": 1}, "height": 2, "facing": [1, 0], "active": true,
               "movement": "blocking", "visibility": "clear",
               "metadata": {"rower": id, "player": {"label": id, "kind": "boat"}}});
        if let Some(side) = side {
            body["metadata"]["player"]["side"] = json!(side);
        }
        body
    };
    // A swimmer the player hasn't seen has nothing to show.
    let mut unseen = body("unseen", 15.0, Some("hostile"));
    unseen["metadata"].as_object_mut().unwrap().remove("player");
    json!({"format": 1,
           "map": {"id": "bay", "revision": 1, "bounds": {"min": [-20, -20, 0], "max": [20, 20, 5]},
                   "grid": {"cell_size": 5, "unit": "ft", "origin": [-20, -20]},
                   "layers": [{"id": "sea", "min_elevation": 0, "max_elevation": 5}]},
           "entities": [
               body("ann", -15.0, None), body("cy", -10.0, None), body("di", -5.0, None),
               body("bo", 0.0, Some("ally")), body("fay", 5.0, Some("hostile")), body("gus", 10.0, Some("rowdy")),
               unseen,
           ],
           "geometry": [], "zones": [], "terrain": []})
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
    let archive = archive(source);
    let scenario = json!({
        "participants": [rower("ann", "Ann"), rower("bo", "Bo")],
        "initial_state": [{"key": "entities", "value": {
            "ann": {"strokes": 1, "max_strokes": 2, "rank": 2, "nerve": 1,
                    "songs": ["The Long Haul"]},
            "bo": {"strokes": 0, "max_strokes": 2, "rank": 1, "nerve": 0},
        }}, {"key": "state", "value": {"water": water(), "boats": [
            {"rower": "ann", "side": "", "crew": true, "racing": true},
            {"rower": "cy", "side": "", "crew": false, "racing": true},
            {"rower": "di", "side": "", "crew": false, "racing": false},
            {"rower": "bo", "side": "ally", "crew": false, "racing": true},
            {"rower": "fay", "side": "hostile", "crew": true, "racing": true},
            {"rower": "gus", "side": "neutral", "crew": false, "racing": true},
            {"rower": "unseen", "side": "hostile", "crew": false, "racing": true},
        ]}}],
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
        .replace("private_mechanics:\n", MEASURING_TOOL)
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

/// A map shows the side the ruleset's own rule gives a creature: with no side recorded, one in the race
/// (cy) is hostile, one of the crew (ann) an ally and one only looking on (di) neutral. The rule's word
/// stands over the map's (gus), and one the player hasn't seen isn't mentioned at all. The page test
/// `frontend_map_sides.browser.cjs` draws the saved surface; UPDATE_MAP_SIDES=1 saves it again.
#[test]
fn a_map_shows_the_sides_the_rules_work_out() {
    runtime().block_on(async {
        let directory = scratch("options-sides");
        let (store, thread) = crew(directory.path()).await;
        let panels = json!(campaign_panels(&store, CAMPAIGN, None).await.unwrap());
        let map =
            panels["surfaces"].as_array().unwrap().iter().find(|surface| surface["id"] == "water").unwrap();
        let shown: Vec<(J, J)> = map["data"]["entities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|body| (body["actor_ref"].clone(), body["display"]["side"].clone()))
            .collect();
        let sides = [
            ("ann", "ally"),
            ("bo", "ally"),
            ("cy", "hostile"),
            ("di", "neutral"),
            ("fay", "hostile"),
            ("gus", "neutral"),
        ];
        assert_eq!(shown, sides.map(|(id, side)| (json!(id), json!(side))));
        assert!(!panels.to_string().contains("unseen"), "{panels:#}");
        let saved = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/map_sides_surface.json");
        if std::env::var_os("UPDATE_MAP_SIDES").is_some() {
            std::fs::write(&saved, format!("{map:#}\n")).unwrap();
        }
        let drawn: J = serde_json::from_str(&std::fs::read_to_string(&saved).unwrap()).unwrap();
        assert_eq!(map, &drawn, "the surface the page test draws");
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

/// Tolling a peal, with what the player picked.
fn toll(rower: &str, picks: J) -> J {
    let mut step = step("toll-the-peal", rower);
    step["selection"]["choices"] = picks;
    step
}

/// How many times a peal can be tolled depends on the peal, and only the alarm takes words: each is
/// worked out for each peal, and a peal that takes no words isn't there.
#[test]
fn a_choice_that_depends_on_another_is_given_for_each_of_its_values() {
    runtime().block_on(async {
        let directory = scratch("options-per");
        let (store, thread) = crew(directory.path()).await;
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        let toll = option(character(&options, "ann"), "toll-the-peal").unwrap();
        let peals = toll["choices"]["peal"]["values"].as_array().unwrap();
        let shown: Vec<(J, J)> =
            peals.iter().map(|value| (value["label"].clone(), value["reason"].clone())).collect();
        assert_eq!(
            shown,
            vec![
                (json!("The Alarm"), J::Null),
                (json!("Vespers"), J::Null),
                (json!("The Cracked Bell"), json!("The bell is cracked.")),
            ]
        );
        assert_eq!(
            toll["choices"]["times"],
            json!({"per": {"input": "peal", "values": {
                "alarm": {"range": {"min": 1, "max": 3}},
                "vesper": {"range": {"min": 1, "max": 1}},
                "cracked": {"range": {"min": 1, "max": 2}},
            }}})
        );
        assert_eq!(
            toll["choices"]["words"],
            json!({"per": {"input": "peal", "values": {"alarm": {"text": {"max": 12}}}}})
        );
        close(store, thread).await;
    });
}

/// The panel only offers these picks, but a press is held to them by the owner: the check before a
/// press and the press itself refuse anything else.
#[test]
fn a_press_takes_only_what_the_choices_offer() {
    runtime().block_on(async {
        let directory = scratch("options-picks");
        let (store, thread) = crew(directory.path()).await;
        let mut presses = 0;
        let mut press = async |picks: J| {
            presses += 1;
            let revision = snapshots::snapshot(&store, CAMPAIGN).await.unwrap().state.revision;
            let step = toll("ann", picks);
            let checked =
                player_action_availability(&store, CAMPAIGN, revision, &json!([step.clone()]), &json!([]))
                    .await;
            let request = PlayerActionRequest {
                campaign_id: CAMPAIGN.into(),
                source: step["source"].clone(),
                operation_id: format!("press-{presses}"),
                expected_revision: revision,
                selection: step["selection"].clone(),
                session_id: None,
                confirmation: None,
                preview_only: false,
            };
            let pressed = match player_action(&store, OWNER, &request).await {
                Ok(PlayerActionAnswer::Receipt(receipt)) => {
                    assert_eq!(receipt.status, ActionStatus::Committed);
                    None
                }
                Ok(_) => panic!("tolling asks nothing"),
                Err(error) => Some(error.into_coded().message),
            };
            let reason = match checked {
                Ok(checked) => checked["results"][0]["reason"].as_str().map(str::to_owned),
                Err(error) => Some(error.into_coded().message),
            };
            assert_eq!(reason.is_none(), pressed.is_none(), "{reason:?} and {pressed:?}");
            pressed
        };
        assert_eq!(press(json!({"peal": "alarm", "times": 3, "words": "Fog ahead"})).await, None);
        assert_eq!(press(json!({"peal": "vesper", "times": 1})).await, None);
        let refused = Some("That pick isn't one of the choices now".to_owned());
        for wrong in [
            json!({"peal": "matins", "times": 1}),
            json!({"peal": "alarm", "times": 4}),
            json!({"peal": "alarm", "times": 1.5}),
            json!({"peal": "alarm", "times": "2"}),
            // What another peal allows.
            json!({"peal": "vesper", "times": 2}),
            json!({"peal": "vesper", "times": 1, "words": "Amen"}),
            json!({"peal": "alarm", "times": 1, "words": "Thirteen long"}),
            json!({"peal": "alarm", "times": 1, "words": "  "}),
            // One the panel gives, and one that isn't the control's at all.
            json!({"peal": "alarm", "times": 1, "rower": "bo"}),
            json!({"peal": "alarm", "times": 1, "loudness": 11}),
        ] {
            assert_eq!(press(wrong.clone()).await, refused, "{wrong}");
        }
        assert_eq!(
            press(json!({"peal": "cracked", "times": 1})).await.as_deref(),
            Some("The bell is cracked."),
            "one that is offered and off is refused with its reason"
        );
        for (without, reason) in [
            (json!({}), "Choose the peal first."),
            (json!({"times": 1}), "Choose the peal first."),
            (json!({"peal": "vesper"}), "Choose the times first."),
            (json!({"peal": "alarm", "times": 1}), "Choose the words first."),
        ] {
            assert_eq!(press(without.clone()).await.as_deref(), Some(reason), "{without}");
        }
        close(store, thread).await;
    });
}

/// The crew's queue of `steps`, saved.
async fn queue_of(store: &StoreHandle, mut steps: Vec<J>) -> JsonMap {
    let session = SessionRecord::new(SessionRecordFields {
        session_id: "crew-session".into(),
        campaign_id: Some(CAMPAIGN.into()),
        role: WriterRole::Dm,
        provider_id: "stand-in".into(),
        model_id: "stand-in".into(),
        status: SessionStatus::Active,
        ..SessionRecordFields::default()
    })
    .unwrap();
    let known = store.session_record("crew-session").await.is_ok();
    if !known {
        store.call(move |store| store.create_agent_session(&session)).await.unwrap();
    }
    let revision = snapshots::snapshot(store, CAMPAIGN).await.unwrap().state.revision;
    for (index, step) in steps.iter_mut().enumerate() {
        step["step_id"] = json!(format!("step-{index}"));
    }
    let owner = AuthoritySequences::new(store, OWNER);
    let request = ComposeRequest {
        campaign_id: CAMPAIGN.into(),
        session_id: "crew-session".into(),
        sequence_id: format!("queue-{}", QUEUES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)),
        expected_revision: J::from(revision),
        steps: J::Array(steps),
        expected_version: J::from(0),
    };
    compose_action_sequence(&owner, &request, false).await.unwrap()
}

static QUEUES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Two queued steps of one control that differ only in what was picked read differently.
#[test]
fn a_queued_step_is_named_with_its_picks() {
    runtime().block_on(async {
        let directory = scratch("options-named");
        let (store, thread) = crew(directory.path()).await;
        let steps = vec![
            toll("ann", json!({"peal": "alarm", "times": 2, "words": "Fog ahead"})),
            toll("ann", json!({"peal": "vesper", "times": 1})),
            step("pull-oar", "ann"),
        ];
        let queue = queue_of(&store, steps).await;
        let labels: Vec<&str> =
            queue["steps"].as_array().unwrap().iter().map(|step| step["label"].as_str().unwrap()).collect();
        assert_eq!(labels, ["Toll: The Alarm, 2 times, Fog ahead", "Toll: Vespers", "Pull"]);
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
                let mut step = step_on(&listed["surface"], &listed["action"], who);
                // A map's control is used with the creature's body, any other with the character.
                if listed["surface"] == "water" {
                    step["selection"] = json!({"actor": format!("boat-{who}"), "map_revision": 1});
                }
                let request = json!([step]);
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

/// A queued row warns of what would still refuse it behind the rows before it, as its button does. Each
/// saving of the queue asks again, so a row that is taken out or moved changes the others' warnings.
#[test]
fn a_queued_row_is_checked_behind_the_rows_before_it() {
    runtime().block_on(async {
        let directory = scratch("options-warned");
        let (store, thread) = crew_on(directory.path(), &with_ways_to_find_nerve()).await;
        let mut sequence = 0;
        call(&store, &mut sequence, "take_the_oar", json!({"rower": "ann"})).await;
        let warned = async |steps: Vec<J>| {
            let queue = queue_of(&store, steps).await;
            let rows = queue["steps"].as_array().unwrap().iter();
            rows.map(|row| row["warning"].clone()).collect::<Vec<J>>()
        };
        let signal = || {
            let mut signal = step("raise-signal", "bo");
            signal["selection"]["choices"] = json!({"flag": "blue"});
            signal
        };
        let (tune, shaken) = (|| step("hum-a-tune", "bo"), json!("Too shaken to signal."));
        // The tune he hums first steadies him.
        assert_eq!(warned(vec![tune(), signal()]).await, [J::Null, J::Null]);
        assert_eq!(warned(vec![signal()]).await, std::slice::from_ref(&shaken));
        assert_eq!(warned(vec![signal(), tune()]).await, [shaken, J::Null]);
        // Two strokes are Ann's for the turn, and the third row says so before it is run.
        let pull = || step("pull-oar", "ann");
        let spent = json!("No Oar stroke left after the steps already queued.");
        assert_eq!(warned(vec![pull(), pull(), pull()]).await, [J::Null, J::Null, spent]);
        close(store, thread).await;
    });
}

/// The bell's rules with a check on what a peal comes to, worked out from the peal in two steps.
fn with_a_long_peal() -> String {
    let family = "  toll:\n    parameters:\n";
    assert!(SOURCE.contains(family));
    let checked = "  toll:
    metadata:
      player_controls:
        actor_parameter: rower
        calculations:
        - set: {field: _strokes, value: 'definitions.peals[peal].most'}
        - set: {field: _tiring, value: _strokes > 2}
        checks:
        - {condition: _tiring == false, reason: That peal is too long.}
        - {condition: rower.rank < 9, reason: An admiral tolls nothing.}
    parameters:
";
    SOURCE.replace(family, checked)
}

/// A check on a value worked out from a pick waits for the pick: the button is lit, and each value
/// says for itself whether it can be picked.
#[test]
fn a_check_on_a_value_worked_out_from_a_pick_waits_for_the_pick() {
    runtime().block_on(async {
        let directory = scratch("options-worked-out");
        let (store, thread) = crew_on(directory.path(), &with_a_long_peal()).await;
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        let toll = option(character(&options, "ann"), "toll-the-peal").unwrap();
        assert_eq!((&toll["available"], &toll["reason"]), (&json!(true), &J::Null));
        let peals = toll["choices"]["peal"]["values"].as_array().unwrap();
        let shown: Vec<(J, J)> =
            peals.iter().map(|value| (value["label"].clone(), value["reason"].clone())).collect();
        assert_eq!(
            shown,
            vec![
                (json!("The Alarm"), json!("That peal is too long.")),
                (json!("Vespers"), J::Null),
                (json!("The Cracked Bell"), json!("The bell is cracked.")),
            ]
        );
        close(store, thread).await;
    });
}

/// The crew's rules with a newer button that stands in for "Hail the shore": a mate waves a flag, by
/// a tool on offer once the flags are out. "Unpack the flags" gets them out.
fn with_a_newer_hail(hail_granted: &str) -> String {
    let edits = [
        ("mechanic_families:\n", "mechanic_families:
  unpack:
    parameters:
    - {name: rower, type: entity_id, source: choice, resolve: entity, kind: rower}
    pre_conditions: []
    effects:
    - set: {field: combat.flags_out, value: true}
    narrative: {}
"),
        ("public_actions:\n", "public_actions:
- {name: unpack_the_flags, family: unpack, description: Unpack the flags., configure: {},
   capability: example.rowing.crew, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
"),
        ("Raise a signal flag., configure: {},\n   capability: example.rowing.crew, state_predicates: [",
         "Raise a signal flag., configure: {},\n   capability: example.rowing.crew, state_predicates: \
          [{namespace: example.rowing, key: combat.flags_out, equals: true}"),
        ("    intent: hail_the_shore\n    params: {}\n    bindings: {rower: actor}\n    granted_when: 'true'\n",
         "    intent: hail_the_shore\n    params: {}\n    bindings: {rower: actor}\n    granted_when: HAIL\n"),
        ("  - id: ring-bell\n", "  - id: wave-a-flag
    label: Wave a flag
    intent: raise_signal
    params: {flag: blue}
    bindings: {rower: actor}
    granted_when: actor_state.rank >= 2
    replaces: hail-the-shore
  - id: unpack-the-flags
    label: Unpack the flags
    intent: unpack_the_flags
    params: {}
    bindings: {rower: actor}
    granted_when: 'true'
  - id: ring-bell
"),
    ];
    let mut source = SOURCE.to_owned();
    for (find, replace) in edits {
        assert!(source.contains(find), "{find}");
        source = source.replacen(find, replace, 1);
    }
    source.replace("HAIL", hail_granted)
}

/// A button that stands in for an older one and that older one are never both shown: the newer one
/// is, for a character that has it, while its tool is on offer, the queued steps counted.
#[test]
fn a_newer_control_takes_the_older_ones_place_while_its_tool_is_on_offer() {
    runtime().block_on(async {
        let directory = scratch("options-replaces");
        let (store, thread) = crew_on(directory.path(), &with_a_newer_hail("'true'")).await;
        let shown = async |queued: J, who: &str| {
            let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &queued).await.unwrap());
            let has = |action: &str| option(character(&options, who), action).is_some();
            (has("hail-the-shore"), has("wave-a-flag"))
        };
        let (older, newer) = ((true, false), (false, true));
        // The flags are packed away, so the older one stays.
        assert_eq!(shown(json!([]), "ann").await, older);
        // A queued step that gets them out changes which one is next.
        assert_eq!(shown(json!([step("unpack-the-flags", "bo")]), "ann").await, newer);
        assert_eq!(shown(json!([]), "ann").await, older);
        let mut sequence = 0;
        call(&store, &mut sequence, "unpack_the_flags", json!({"rower": "bo"})).await;
        assert_eq!(shown(json!([]), "ann").await, newer);
        // Bo is a hand and has only the older one.
        assert_eq!(shown(json!([]), "bo").await, older);
        // A step queued from the older one before the change is still a step.
        assert_eq!(shown(json!([step("hail-the-shore", "ann")]), "ann").await, newer);
        close(store, thread).await;
    });
}

/// Where the older one isn't the character's, the newer one is shown with its reason.
#[test]
fn a_newer_control_alone_is_listed_like_any_other() {
    runtime().block_on(async {
        let directory = scratch("options-replaces-alone");
        let source = with_a_newer_hail("actor_state.rank < 2");
        let (store, thread) = crew_on(directory.path(), &source).await;
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        assert!(option(character(&options, "ann"), "hail-the-shore").is_none(), "{options:#}");
        let wave = option(character(&options, "ann"), "wave-a-flag").unwrap();
        assert_eq!(
            (&wave["available"], &wave["reason"]),
            (&json!(false), &json!("This action isn't available right now"))
        );
        close(store, thread).await;
    });
}

/// The crew's rules at `version`, each of `edits` made once in their text.
fn revised(version: &str, edits: &[(&str, &str)]) -> String {
    let mut source = SOURCE.replacen("version: 1.0.0", &format!("version: {version}"), 1);
    for (find, replace) in edits {
        assert!(source.contains(find), "{find}");
        source = source.replacen(find, replace, 1);
    }
    source
}

/// What the crew's saved campaign is told about taking the rules in `source`, and their candidate.
async fn update_to(store: &StoreHandle, source: &str) -> (String, JsonMap) {
    use sylvia_app::authority::campaign_rules_update::preview_campaign_rules_update;
    let archive = archive(source);
    let install = format!("update-{}", source.len());
    let candidate = store
        .call(move |store| sylvia_app::package_library::install_package_archive(&*store, &archive, &install))
        .await
        .unwrap();
    let id = candidate.candidate_id().to_owned();
    let preview = preview_campaign_rules_update(store, CAMPAIGN, &id).await.unwrap();
    (id, preview)
}

/// A released button stays as it is and a newer one stands in for it: a saved campaign takes that
/// update, is shown the newer button, and a press saved from the older one still runs. An update that
/// rewords or drops the older button is refused, and one that drops it and still names it is never
/// built.
#[test]
fn a_saved_campaign_takes_an_update_whose_newer_control_stands_in() {
    use sylvia_app::action_sequences::{PlayerActionAnswer, PlayerActionRequest};
    use sylvia_app::authority::campaign_rules_update::{adopt_campaign_rules_update, RulesUpdateAdoption};
    use sylvia_app::authority::{direct_actions::player_action, turns};
    const BELL: &str = "  - id: ring-bell\n";
    const WAVE_THEN_BELL: &str = "  - id: wave-a-flag
    label: Wave a flag
    intent: raise_signal
    params: {flag: blue}
    bindings: {rower: actor}
    granted_when: actor_state.rank >= 2
    replaces: hail-the-shore
  - id: ring-bell
";
    const HAIL: &str = "  - id: hail-the-shore
    label: Hail the shore
    intent: hail_the_shore
    params: {}
    bindings: {rower: actor}
    granted_when: 'true'
";
    let (label, reworded) = ("    label: Hail the shore\n", "    label: Hail the harbour\n");
    runtime().block_on(async {
        let directory = scratch("options-replaces-update");
        let (store, thread) = crew(directory.path()).await;
        turns::complete_turn(&store, CAMPAIGN, TURN).await.unwrap();

        let incompatible = "An existing panel is removed or its saved view/binding becomes incompatible.";
        for source in [
            revised("1.1.0", &[(label, reworded)]),
            revised("1.2.0", &[(HAIL, "")]),
            revised("1.3.0", &[(label, reworded), (BELL, WAVE_THEN_BELL)]),
        ] {
            let (_, preview) = update_to(&store, &source).await;
            assert_eq!(preview["conflicts"][0]["message"], incompatible, "{preview:?}");
        }
        let built = |source: &str| {
            compile_ruleset_source(source.as_bytes())
                .is_ok_and(|compiled| materialize_package_archive(&[compiled.draft]).is_ok())
        };
        let newer = revised("1.4.0", &[(BELL, WAVE_THEN_BELL)]);
        assert!(built(&newer));
        assert!(!built(&revised("1.4.0", &[(BELL, WAVE_THEN_BELL), (HAIL, "")])));

        let (candidate, preview) = update_to(&store, &newer).await;
        assert_eq!((&preview["conflicts"], &preview["compatible"]), (&json!([]), &json!(true)));
        let adoption = RulesUpdateAdoption {
            campaign_id: CAMPAIGN,
            candidate_id: &candidate,
            activation_id: "take-the-newer-button",
            expected_revision: preview["expected_revision"].as_i64().unwrap(),
            expected_lock_id: preview["expected_lock_id"].as_str().unwrap(),
            confirmation: preview["confirmation"].as_str().unwrap(),
        };
        adopt_campaign_rules_update(&store, &adoption).await.unwrap();
        turns::open_turn(&store, CAMPAIGN, "scenario-turn-1").await.unwrap();

        let older_step = json!([step("hail-the-shore", "ann")]);
        for queued in [json!([]), older_step] {
            let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &queued).await.unwrap());
            let has = |who: &str, action: &str| option(character(&options, who), action).is_some();
            assert_eq!((has("ann", "hail-the-shore"), has("ann", "wave-a-flag")), (false, true));
            // Bo is a hand and keeps the older one.
            assert_eq!((has("bo", "hail-the-shore"), has("bo", "wave-a-flag")), (true, false));
        }
        for action in ["hail-the-shore", "wave-a-flag"] {
            let pressed = step(action, "ann");
            let request = PlayerActionRequest {
                campaign_id: CAMPAIGN.into(),
                source: pressed["source"].clone(),
                operation_id: format!("press-{action}"),
                expected_revision: snapshots::snapshot(&store, CAMPAIGN).await.unwrap().state.revision,
                selection: pressed["selection"].clone(),
                session_id: None,
                confirmation: None,
                preview_only: false,
            };
            let answer = player_action(&store, OWNER, &request).await.unwrap();
            let PlayerActionAnswer::Receipt(receipt) = answer else { panic!("{action} asks nothing") };
            assert_eq!(receipt.status, ActionStatus::Committed, "{action}");
        }
        close(store, thread).await;
    });
}

/// Who has a button and what it asks for are read from the rules the campaign is on, so a saved
/// campaign takes an update that changes either, and shows the buttons as the new rules have them.
#[test]
fn a_saved_campaign_takes_an_update_that_says_who_has_a_button_and_what_it_asks() {
    use sylvia_app::authority::campaign_rules_update::{adopt_campaign_rules_update, RulesUpdateAdoption};
    use sylvia_app::authority::turns;
    const PULL: &str =
        "    intent: pull_oar\n    params: {}\n    bindings: {rower: actor}\n    granted_when: 'true'\n";
    const TOLL: &str = "      words: {text: {max: 'definitions.peals[peal].cry'}, per: peal}\n";
    const WORD: &str = "    choices:\n      word: {from: definitions.flags, label: value}\n";
    let without_who = |text: &str| text.replace("    granted_when: 'true'\n", "");
    runtime().block_on(async {
        let directory = scratch("options-granted-update");
        // The present rules say neither who pulls nor what the word is.
        let present = SOURCE.replacen(PULL, &without_who(PULL), 1).replacen(WORD, "", 1);
        assert_ne!(present, SOURCE);
        let (store, thread) = crew_on(directory.path(), &present).await;
        turns::complete_turn(&store, CAMPAIGN, TURN).await.unwrap();
        let mates_only = PULL.replace("'true'", "actor_state.rank >= 2");
        let newer = revised("1.5.0", &[(PULL, &mates_only), (TOLL, "")]);
        let (candidate, preview) = update_to(&store, &newer).await;
        assert_eq!((&preview["conflicts"], &preview["compatible"]), (&json!([]), &json!(true)));
        let adoption = RulesUpdateAdoption {
            campaign_id: CAMPAIGN,
            candidate_id: &candidate,
            activation_id: "say-who-pulls",
            expected_revision: preview["expected_revision"].as_i64().unwrap(),
            expected_lock_id: preview["expected_lock_id"].as_str().unwrap(),
            confirmation: preview["confirmation"].as_str().unwrap(),
        };
        adopt_campaign_rules_update(&store, &adoption).await.unwrap();
        turns::open_turn(&store, CAMPAIGN, "scenario-turn-1").await.unwrap();
        let options = json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
        let shown = |who: &str, action: &str| option(character(&options, who), action).cloned();
        assert!(shown("ann", "pull-oar").is_some() && shown("bo", "pull-oar").is_none(), "{options:#}");
        let asks = |action: &str, input: &str| shown("ann", action).unwrap()["choices"].get(input).is_some();
        assert!(asks("pass-the-word", "word") && !asks("toll-the-peal", "words"));
        close(store, thread).await;
    });
}

/// `where` says which values belong in a list. One it leaves out isn't shown; one it can't decide is.
#[test]
fn a_choice_lists_only_the_values_that_belong() {
    let listed = |filter: &str| -> Vec<J> {
        runtime().block_on(async {
            let directory = scratch("options-where");
            let find = "      flag: {from: definitions.flags, label: value}\n";
            assert!(SOURCE.contains(find));
            let replace =
                format!("      flag: {{from: definitions.flags, label: value, where: \"{filter}\"}}\n");
            let (store, thread) = crew_on(directory.path(), &SOURCE.replace(find, &replace)).await;
            let options =
                json!(player_options(&store, &nothing_bundled(), CAMPAIGN, &json!([])).await.unwrap());
            close(store, thread).await;
            flags(&options).into_iter().map(|(label, _)| label).collect()
        })
    };
    assert_eq!(listed("value != 'black'"), ["blue"]);
    assert_eq!(listed("actor_state.rank == 2 and value == 'black'"), ["black"]);
    assert_eq!(listed("value == 'red'"), Vec::<J>::new());
    // It answers neither yes nor no.
    assert_eq!(listed("value > 3"), ["blue", "black"]);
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
