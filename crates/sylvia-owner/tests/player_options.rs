//! The owner's options projection (`sylvia_app::authority::options`) on a ruleset made up for
//! these tests: a longboat crew who pull oars, raise signal flags and ring the bell. Its turn
//! resource is the oar stroke, which is neither an action nor a bonus action. The campaign is
//! real (installed, created, saved in SQLite); nothing here names another ruleset.

use serde_json::{json, Value as J};
use std::path::Path;
use sylvia_agent::builder::ruleset_tests::prepare_campaign;
use sylvia_app::authority::actions::{execute_action, ActionExecution};
use sylvia_app::authority::campaign_creation::create_campaign;
use sylvia_app::authority::campaign_panels::campaign_panels;
use sylvia_app::authority::direct_actions::player_action_availability;
use sylvia_app::authority::options::player_options;
use sylvia_app::authority::snapshots;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_base::JsonMap;
use sylvia_domain::authority::{ActionCommand, ActionStatus, WriterRole};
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

/// The crew's campaign: Ann, a mate (rank 2, steady), and Bo, a hand (rank 1, shaken).
async fn crew(directory: &Path) -> (StoreHandle, StoreThread) {
    campaign_of(directory, SOURCE, json!({}), J::Null).await
}

/// The campaign of `source`, a form of the crew's ruleset, with `others` beside the crew and `scene` as
/// the bay they row in.
async fn campaign_of(directory: &Path, source: &str, others: J, scene: J) -> (StoreHandle, StoreThread) {
    let mut compiled = compile_ruleset_source(source.as_bytes()).expect("the crew's ruleset compiles");
    declare_copy(&mut compiled.draft.record, "hail_the_shore", "voice", "rower");
    declare_copy(&mut compiled.draft.record, "pass_the_word", "echo", "word");
    let archive =
        materialize_package_archive(&[compiled.draft]).expect("the crew's ruleset archives").archive;
    let mut entities = json!({
        "ann": {"strokes": 1, "max_strokes": 2, "rank": 2, "nerve": 1, "songs": ["The Long Haul"]},
        "bo": {"strokes": 0, "max_strokes": 2, "rank": 1, "nerve": 0},
    });
    entities.as_object_mut().unwrap().extend(others.as_object().unwrap().clone());
    let mut initial_state = vec![json!({"key": "entities", "value": entities})];
    if !scene.is_null() {
        initial_state.push(json!({"key": "combat", "value": {"bay": scene}}));
    }
    let scenario =
        json!({"participants": [rower("ann", "Ann"), rower("bo", "Bo")], "initial_state": initial_state});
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
        let options = json!(player_options(&store, CAMPAIGN).await.unwrap());
        assert!(option(character(&options, "ann"), "call-the-stroke").is_some(), "{options:#}");
        assert!(option(character(&options, "bo"), "call-the-stroke").is_none(), "{options:#}");
        // A control that binds no character is listed once.
        let shared = options["shared"].as_array().unwrap();
        assert_eq!(shared.iter().filter(|option| option["action"] == "ring-bell").count(), 1);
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
        let options = json!(player_options(&store, CAMPAIGN).await.unwrap());
        let ann = option(character(&options, "ann"), "pull-oar").unwrap();
        assert_eq!(ann["available"], true, "{ann:#}");
        assert_eq!(ann["cost"]["text"], "1 Oar stroke");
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

/// The crew's ruleset with a map of the bay, a procedure that works out how well a boat's crew is
/// guarded, and two groups of lines for every creature the player is shown.
fn bay_source() -> String {
    let with = |source: String, find: &str, replace: &str| {
        assert_eq!(source.matches(find).count(), 1, "the crew's ruleset holds {find:?} once");
        source.replace(find, replace)
    };
    let source = with(
        SOURCE.to_owned(),
        "private_mechanics: []\n",
        "private_mechanics:
- {name: work_out_guard, family: guard, description: Work out a rower's guard., configure: {}}
- {name: raise_the_guard, family: raise, description: Raise a rower's guard., configure: {}}
",
    );
    let source = with(
        source,
        "  bell:\n    parameters: []\n",
        "  guard:
    parameters:
    - {name: creature, type: entity_id, source: choice, resolve: entity, kind: rower}
    - {name: shown, type: array, items: {type: string}, required: false, default: [], source: choice}
    pre_conditions: []
    effects:
    - set: {field: _guard, value: 10 + creature.rank}
    - condition: creature.nerve >= 1
      on_true:
      - set: {field: _guard, value: _guard + 2}
      - list_push: {list: _lasting, value: {label: \"'Steady'\", left: creature.nerve}}
    - for_each:
        collection: shown
        as: _one
        do:
        - list_push: {list: _in_the_bay, value: _one}
    narrative: {}
  raise:
    parameters:
    - {name: creature, type: entity_id, source: choice, resolve: entity, kind: rower}
    pre_conditions: []
    effects:
    - set: {field: creature.rank, value: creature.rank + 1}
    - set: {field: _guard, value: creature.rank}
    narrative: {}
  bell:\n    parameters: []\n",
    );
    let source = with(
        source,
        "      character_lines:\n        kind: literal\n        value:\n",
        "      character_lines:
        kind: literal
        value:
          guard:
            label: Guard
            for: creatures
            worked_out_by: work_out_guard
            from: definitions.one
            text: value
            number: found._guard
          lasting:
            label: Lasting
            for: creatures
            worked_out_by: work_out_guard
            from: found._lasting
            text: value.label
            ends: \"'{value.left} strokes left'\"
          in_the_bay:
            label: In the bay
            for: creatures
            worked_out_by: work_out_guard
            from: found._in_the_bay
            text: value
          raised:
            label: Raised
            for: creatures
            worked_out_by: raise_the_guard
            from: definitions.one
            text: value
            number: found._guard
",
    );
    let source = with(source, "definitions:\n", "definitions:\n  one: [Guard]\n");
    with(
        source,
        "ui_surfaces:\n",
        "ui_surfaces:
- id: bay
  capability: example.rowing.crew
  renderer: coordinate_map
  source:
    kind: object
    fields:
      scene: {kind: state, namespace: example.rowing, key: combat.bay}
  actions:
  - id: row-on
    label: Row on
    intent: pull_oar
    params: {}
    bindings: {rower: actor}
    actor_reference: rower_id
    granted_when: 'true'
",
    )
}

/// The bay, with a body for each creature: `shown` ones have the display record players see.
fn bay(bodies: &[(&str, bool)]) -> J {
    let bodies: Vec<J> = bodies
        .iter()
        .enumerate()
        .map(|(index, (id, shown))| {
            let mut metadata = json!({"rower_id": id});
            if *shown {
                metadata["player"] = json!({"label": id, "kind": "creature"});
            }
            json!({"id": format!("body-{id}"), "map_id": "bay", "position": [1.5 + index as f64 * 2.0, 1.5, 0],
                   "footprint": {"kind": "circle", "radius": 0.5}, "height": 2, "facing": [1, 0],
                   "active": true, "movement": "blocking", "visibility": "clear", "metadata": metadata})
        })
        .collect();
    json!({
        "format": 1,
        "map": {"id": "bay", "revision": 0, "bounds": {"min": [0, 0, 0], "max": [60, 40, 10]},
                "grid": {"cell_size": 1, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "water", "min_elevation": 0, "max_elevation": 10}]},
        "geometry": [], "entities": bodies, "zones": [], "terrain": [],
    })
}

/// A group for creatures is worked out for each one the player is shown, the crew and the raider on
/// the map alike, by a procedure of the ruleset's. The raider the map hides has no line, and a
/// procedure that would change the campaign shows nothing and changes nothing.
#[test]
fn a_panel_shows_lines_for_each_creature_the_player_is_shown() {
    runtime().block_on(async {
        let directory = scratch("options-creatures");
        let raiders = json!({
            "raider": {"strokes": 0, "max_strokes": 1, "rank": 4, "nerve": 3},
            "lurker": {"strokes": 0, "max_strokes": 1, "rank": 5, "nerve": 1},
        });
        let scene = bay(&[("ann", true), ("bo", true), ("raider", true), ("lurker", false)]);
        let (store, thread) = campaign_of(directory.path(), &bay_source(), raiders, scene).await;
        let before = snapshots::snapshot(&store, CAMPAIGN).await.unwrap().state.state;
        let panels = json!(campaign_panels(&store, CAMPAIGN, None).await.unwrap());
        let crew = panels["surfaces"].as_array().unwrap().iter().find(|surface| surface["id"] == "crew");
        let lines = &crew.unwrap()["data"]["character_lines"];
        let guard = |number: i64| {
            json!({"label": "Guard", "creatures": true, "rows": [{"text": "Guard", "number": number, "marked": false}]})
        };
        let steady = |left: &str| {
            json!({"label": "Lasting", "creatures": true, "rows": [{"text": "Steady", "marked": false, "ends": left}]})
        };
        assert_eq!(lines["ann"]["guard"], guard(14), "{panels:#}");
        assert_eq!(lines["ann"]["lasting"], steady("1 strokes left"));
        assert!(lines["ann"].get("drills").is_some(), "a character keeps its own groups");
        assert_eq!(lines["bo"]["guard"], guard(11));
        assert_eq!(lines["bo"].get("lasting"), None);
        let row = |name: &str| json!({"text": name, "marked": false});
        let in_the_bay = json!({"label": "In the bay", "creatures": true,
                                "rows": [row("ann"), row("bo"), row("raider")]});
        assert_eq!(
            lines["raider"],
            json!({"guard": guard(16), "lasting": steady("3 strokes left"), "in_the_bay": in_the_bay}),
            "a procedure is told who else is shown, and the hidden one isn't among them"
        );
        assert_eq!(lines.get("lurker"), None, "{lines:#}");
        assert_eq!(lines["ann"].get("raised"), None, "a procedure that writes is refused");
        assert_eq!(json!(before), json!(snapshots::snapshot(&store, CAMPAIGN).await.unwrap().state.state));
        close(store, thread).await;
    });
}

#[test]
fn each_value_of_a_choice_is_decided_on_its_own() {
    runtime().block_on(async {
        let directory = scratch("options-choices");
        let (store, thread) = crew(directory.path()).await;
        let options = json!(player_options(&store, CAMPAIGN).await.unwrap());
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
        let options = json!(player_options(&store, CAMPAIGN).await.unwrap());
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
        let options = json!(player_options(&store, CAMPAIGN).await.unwrap());
        let revision = options["revision"].as_i64().unwrap();
        for who in ["ann", "bo"] {
            for listed in character(&options, who).iter().filter(|option| option["open"] == json!([])) {
                let request = json!([{"source": {"kind": "panel", "surface_id": listed["surface"], "action_id": listed["action"]},
                                      "selection": {"actor": who}}]);
                let checked = player_action_availability(&store, CAMPAIGN, revision, &request).await.unwrap();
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
        let options = json!(player_options(&store, CAMPAIGN).await.unwrap());
        for listed in character(&options, "ann") {
            assert_eq!(listed["available"], false, "{listed:#}");
            assert_eq!(listed["reason"], "Gameplay is unavailable in this session");
        }
        close(store, thread).await;
    });
}
