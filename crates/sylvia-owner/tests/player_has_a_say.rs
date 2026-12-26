//! A reply hands the story back before another turn begins, on a ruleset made up for this test: a
//! night watch, where whoever sleeps through their turn draws a breath and the turn passes on. The
//! rules pass a sleeper's turn inside the end of the one before it, so a GM-controlled actor's turn
//! follows its own with nothing to see between them. The campaign is real (installed, created,
//! played through the session loop); nothing here names another ruleset.

use serde_json::{json, Value as J};
use std::path::PathBuf;
use sylvia_agent::builder::ruleset_tests::run_scenario;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_owner::ruleset_test_worker::scenario_owner;

/// The watch's ruleset as Builder writes it.
const SOURCE: &str = "format: 1
id: example.watch
version: 1.0.0
label: Night Watch
publisher: Example author
action_guarantees:
  format: 1
  boundaries:
    turn_end: [end_the_turn]
mechanic_families:
  pass_on:
    parameters: []
    pre_conditions: []
    effects:
    - condition: combat.ann_wakes == true
      on_true:
      - set: {field: combat.whose_watch, value: '''ann'''}
      on_false:
      - set: {field: combat.breaths, value: combat.breaths + 1}
    - log: {message: The watch goes on.}
    narrative: {}
public_actions:
- {name: end_the_turn, family: pass_on, description: End the turn of whoever has the watch., configure: {},
   capability: example.watch.play, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
private_mechanics: []
definitions: {}
participant_artifacts:
- kind: watcher
  schema_id: example.watch.watcher.v1
  entity_kind: watcher
  schema:
    $id: example.watch.watcher.v1
    type: object
    required: [name, control]
    properties:
      name: {type: string, minLength: 1, maxLength: 32}
      control: {type: string, enum: [player, gm]}
    additionalProperties: false
  entity_state_schema: {type: object, properties: {}, additionalProperties: true}
  initial_state_calculations: []
state_schemas:
- {key: state, schema: {type: object}, references: [], visibility: engine}
- {key: entities, schema: {type: object}, references: [], visibility: engine}
- {key: combat, schema: {type: object}, references: [], visibility: engine}
model_decision_boundary:
  active_actor: {namespace: example.watch, key: combat.whose_watch}
  actor_entities: {namespace: example.watch, key: entities}
  participant_control: {field: control, player_values: [player]}
  default_owner: gm
  out_of_play:
    field: lost_at_sea
    equals: true
    says: {one: is lost at sea, several: are lost at sea}
ui_surfaces: []
operating_guide: null
";

fn watcher(id: &str, name: &str, control: &str) -> J {
    json!({"id": id, "kind": "watcher", "schema_id": "example.watch.watcher.v1",
           "data": {"name": name, "control": control}})
}

/// The same watch with no turn end declared: the engine keeps whose turn it is, and two of the GM's
/// people watch, the cook after the guard. Ann's turn passes inside the end of the cook's.
fn engine_kept() -> String {
    let guarantees = "action_guarantees:
  format: 1
  boundaries:
    turn_end: [end_the_turn]
";
    let turns = "    - condition: combat.ann_wakes == true
      on_true:
      - set: {field: combat.whose_watch, value: '''ann'''}
      on_false:
      - set: {field: combat.breaths, value: combat.breaths + 1}
";
    let in_order = "    - condition: combat.current_actor == 'guard'
      on_true:
      - set: {field: combat.current_actor, value: '''cook'''}
      on_false:
      - set: {field: combat.breaths, value: combat.breaths + 1}
      - set: {field: combat.current_actor, value: '''guard'''}
";
    assert!(SOURCE.contains(guarantees) && SOURCE.contains(turns));
    SOURCE
        .replace(guarantees, "")
        .replace(turns, in_order)
        .replace("key: combat.whose_watch", "key: combat.current_actor")
}

/// The watch with a turn end declared and an order the engine keeps, the guard after the cook, Ann's turn
/// passing inside the end of the guard's. The cook can be made to act inside the guard's turn, which is
/// the guard's still.
fn cook_is_called() -> String {
    let turns = "    - condition: combat.ann_wakes == true
      on_true:
      - set: {field: combat.whose_watch, value: '''ann'''}
      on_false:
      - set: {field: combat.breaths, value: combat.breaths + 1}
";
    let in_order = "    - condition: combat.current_actor == 'cook'
      on_true:
      - set: {field: combat.current_actor, value: '''guard'''}
      on_false:
      - set: {field: combat.breaths, value: combat.breaths + 1}
      - set: {field: combat.current_actor, value: '''cook'''}
    - set: {field: combat.whose_watch, value: combat.current_actor}
";
    let called = "  call_the_cook:
    parameters: []
    pre_conditions: []
    effects:
    - condition: combat.whose_watch == combat.current_actor
      on_true:
      - set: {field: combat.whose_watch, value: '''cook'''}
      on_false:
      - set: {field: combat.whose_watch, value: combat.current_actor}
    - log: {message: The cook stirs the fire.}
    narrative: {}
public_actions:
- {name: stir_the_fire, family: call_the_cook, description: The cook comes to the fire or goes back., configure: {},
   capability: example.watch.play, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
";
    assert!(SOURCE.contains(turns) && SOURCE.contains("public_actions:\n"));
    SOURCE.replace(turns, in_order).replace("public_actions:\n", called)
}

/// The watch with a turn end declared and no order of the engine's: the guard's end opens the cook's turn
/// directly, and Ann's turn passes inside the end of the cook's.
fn one_end_opens_the_next() -> String {
    let turns = "    - condition: combat.ann_wakes == true
      on_true:
      - set: {field: combat.whose_watch, value: '''ann'''}
      on_false:
      - set: {field: combat.breaths, value: combat.breaths + 1}
";
    let in_turn = "    - condition: combat.whose_watch == 'guard'
      on_true:
      - set: {field: combat.whose_watch, value: '''cook'''}
      on_false:
      - set: {field: combat.breaths, value: combat.breaths + 1}
      - set: {field: combat.whose_watch, value: '''guard'''}
";
    assert!(SOURCE.contains(turns));
    SOURCE.replace(turns, in_turn)
}

/// The watch in rounds: the guard, the cook, then Ann, whose turn passes inside the end of the cook's. The
/// guard can hand the turn itself to the cook for a moment, as a rider does to a mount.
fn guard_hands_over() -> String {
    let source = cook_is_called();
    let in_order = "    - condition: combat.current_actor == 'cook'
      on_true:
      - set: {field: combat.current_actor, value: '''guard'''}
      on_false:
      - set: {field: combat.breaths, value: combat.breaths + 1}
      - set: {field: combat.current_actor, value: '''cook'''}
";
    let in_rounds = "    - condition: combat.current_actor == 'guard'
      on_true:
      - set: {field: combat.current_actor, value: '''cook'''}
      on_false:
      - set: {field: combat.breaths, value: combat.breaths + 1}
      - set: {field: combat.current_actor, value: '''guard'''}
      - set: {field: combat.round, value: combat.round + 1}
";
    let called = "    - condition: combat.whose_watch == combat.current_actor
      on_true:
      - set: {field: combat.whose_watch, value: '''cook'''}
      on_false:
      - set: {field: combat.whose_watch, value: combat.current_actor}
";
    let handed = "    - condition: combat.current_actor == 'guard'
      on_true:
      - set: {field: combat.current_actor, value: '''cook'''}
      on_false:
      - set: {field: combat.current_actor, value: '''guard'''}
    - set: {field: combat.whose_watch, value: combat.current_actor}
";
    assert!(source.contains(in_order) && source.contains(called));
    source.replace(in_order, in_rounds).replace(called, handed)
}

/// A call the GM makes.
fn calls(tool: &str, arguments: J) -> J {
    json!({"kind": "tool", "tool": tool, "arguments": arguments})
}

/// The player writes and the GM ends `ends` turns, then tells the scene: the reply is over, with
/// `breaths` drawn, and the page tells the player what is `next`.
fn night(message: &str, ends: usize, breaths: i64, next: &J) -> J {
    let mut replies = vec![json!({"kind": "tool", "tool": "end_the_turn", "arguments": {}}); ends];
    replies.push(json!({"kind": "narration", "text": "The fire burns low."}));
    json!({
        "kind": "gm_turn", "message": message, "replies": replies,
        "expect": [{"subject": "whats_next", "path": [], "equals": next},
                   {"subject": "state", "path": ["example.watch.combat", "breaths"],
                    "equals": breaths}]
    })
}

/// One scenario at a time: they share the process's dice.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A watch by the rules in `source`, begun as `ann` and `combat` say: Ann is the player's and sleeps, the
/// `others` are the GM's.
fn watch(id: &str, source: &str, ann: J, others: &[&str], combat: J, steps: Vec<J>) {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let compiled = compile_ruleset_source(source.as_bytes()).expect("the watch's ruleset compiles");
    let archive =
        materialize_package_archive(&[compiled.draft]).expect("the watch's ruleset archives").archive;
    let mut entities = json!({"ann": ann});
    let mut watchers = vec![watcher("ann", "Ann", "player")];
    for other in others {
        entities[*other] = json!({});
        watchers.push(watcher(other, &format!("The {other}"), "gm"));
    }
    let scenario = json!({
        "id": id, "description": "Ann sleeps through her turns.", "covers": [],
        "initial_state": [{"key": "entities", "value": entities}, {"key": "combat", "value": combat}],
        "participants": watchers, "rolls": [], "steps": steps
    });
    let scratch = Scratch::new(id);
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
    let result = runtime.block_on(async {
        let scenario = scenario.as_object().unwrap();
        let played = run_scenario(&archive, scenario, &scratch.0, &scenario_owner);
        tokio::time::timeout(std::time::Duration::from_secs(120), played).await
    });
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    let result = result.expect("a result within 120 s");
    assert_eq!(result["status"], "passed", "{}", serde_json::to_string_pretty(&result).unwrap());
}

/// Ann sleeps, and the GM's guard has every other turn. One turn of hers passes in a reply, and
/// the player writes before the next.
#[test]
fn a_turn_the_rules_pass_inside_anothers_end_is_the_replys_last() {
    let begins = json!({"whose_watch": "guard", "ann_wakes": false, "breaths": 0});
    let waits = json!({"kind": "next_turn"});
    let nights = vec![night("I sleep.", 1, 1, &waits), night("I dream of the sea.", 1, 2, &waits)];
    watch("night-watch", SOURCE, json!({}), &["guard"], begins, nights);
}

/// The Ruleset says when a character is out of play. The player with nobody left in play is told so by
/// name and in the Ruleset's words, and isn't asked to let the next turn begin.
#[test]
fn a_player_with_nobody_left_in_play_is_told_by_name() {
    let begins = json!({"whose_watch": "guard", "ann_wakes": false, "breaths": 0});
    let gone = json!({"kind": "out_of_play", "names": ["Ann"], "says": "is lost at sea"});
    let nights = vec![night("I am gone.", 1, 1, &gone)];
    watch("lost-watch", SOURCE, json!({"lost_at_sea": true}), &["guard"], begins, nights);
}

/// The Ruleset declares no turn end, and the engine keeps the order: the guard and the cook have one
/// turn each in a reply, and the player writes before the guard's next.
#[test]
fn a_turn_order_the_engine_keeps_goes_round_once_a_reply() {
    let begins = json!({"current_actor": "guard", "breaths": 0});
    let waits = json!({"kind": "next_turn"});
    let nights = vec![night("I sleep.", 2, 1, &waits), night("I dream of the sea.", 2, 2, &waits)];
    watch("engine-watch", &engine_kept(), json!({}), &["guard", "cook"], begins, nights);
}

/// The cook comes to the fire and goes back inside the guard's turn, after a turn of the cook's own. That
/// is nobody's second turn: the guard's goes on to its end, and the reply stops at the cook's next one.
#[test]
fn acting_inside_anothers_turn_is_no_turn_of_ones_own() {
    let begins = json!({"current_actor": "cook", "whose_watch": "cook", "breaths": 0});
    let mut night = night("I sleep.", 1, 1, &json!({"kind": "next_turn"}));
    let calls = ["stir_the_fire", "stir_the_fire", "end_the_turn"]
        .map(|tool| json!({"kind": "tool", "tool": tool, "arguments": {}}));
    night["replies"].as_array_mut().unwrap().splice(1..1, calls);
    watch("called-watch", &cook_is_called(), json!({}), &["guard", "cook"], begins, vec![night]);
}

/// The guard's end opens the cook's turn. Words told before the cook acts end no turn, so the cook still
/// acts in this reply, which stops when the guard's turn comes round.
#[test]
fn telling_something_in_a_new_turn_does_not_end_it() {
    let begins = json!({"whose_watch": "guard", "ann_wakes": false, "breaths": 0});
    let mut night = night("I sleep.", 2, 1, &json!({"kind": "next_turn"}));
    let words = calls("narrate", json!({"blocks": [{"kind": "narration", "text": "The cook yawns."}]}));
    night["replies"].as_array_mut().unwrap().insert(1, words);
    watch("told-watch", &one_end_opens_the_next(), json!({}), &["guard", "cook"], begins, vec![night]);
}

/// The reply fails just after the cook's end opened the guard's turn. A Retry finds that turn still to be
/// played, and stops when the guard's comes round.
#[test]
fn a_retry_plays_the_turn_that_had_just_begun() {
    let begins = json!({"current_actor": "cook", "whose_watch": "cook", "breaths": 0});
    let mut failed = night("I sleep.", 1, 0, &J::Null);
    failed["replies"][1] = json!({"kind": "fail"});
    failed["fails"] = json!(true);
    let mut again = night("", 2, 1, &json!({"kind": "next_turn"}));
    again.as_object_mut().unwrap().remove("message");
    again["retry"] = json!(true);
    watch("retried-watch", &cook_is_called(), json!({}), &["guard", "cook"], begins, vec![failed, again]);
}

/// The guard hands the turn to the cook and takes it back, and the cook's own turn follows in the same
/// round. Nobody has had a second turn until the next round begins.
#[test]
fn a_turn_handed_over_and_taken_back_is_one_turn() {
    let begins = json!({"current_actor": "guard", "whose_watch": "guard", "round": 1, "breaths": 0});
    let mut night = night("I sleep.", 2, 1, &json!({"kind": "next_turn"}));
    let there_and_back = [calls("stir_the_fire", json!({})), calls("stir_the_fire", json!({}))];
    night["replies"].as_array_mut().unwrap().splice(0..0, there_and_back);
    watch("handed-watch", &guard_hands_over(), json!({}), &["guard", "cook"], begins, vec![night]);
}

/// A scratch folder, removed afterwards.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("sylvia-player-say-{name}-{}", std::process::id()));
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
