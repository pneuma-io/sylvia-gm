//! The host's action guarantees (`sylvia_app::action_guarantees`) on a small synthetic runtime:
//! the completion dry run, the undeclared-opener gaps and resolve-first at a boundary
//! (docs/design/engine-actions.md, sections 5, 6 and 8).

use serde_json::{json, Value as Json};
use sylvia_app::package_mechanic::{materialize_package_mechanic, MechanicFailure, PackageMechanic};
use sylvia_base::JsonMap;
use sylvia_domain::authority::{MechanicContext, MechanicOutcome};
use sylvia_domain::package_library::ToolDeclaration;

const NAMESPACE: &str = "test.guarantees";

/// Two pending kinds: `cast` windows, a mapping keyed by id, completed or released; and a
/// `fall`, one at a time, which only landing ends (and which ending a turn can open, with a
/// Feather Fall choice when it lands). A `volley` takes one completion for
/// each arrow left, and may wait for another state. Each opener writes what its completion checks.
const RUNTIME: &str = r"
sylvia_gm_runtime:
  format: 1
  state_namespace: test.guarantees
action_guarantees:
  format: 1
  boundaries: {turn_end: [end_turn], fight_end: [end_fight]}
  pending:
    - kind: cast
      collection: state.pending
      kind_field: kind
      open_when: {field: status, equals: open}
      opened_by: [begin_cast]
      complete: {tool: complete_cast, id_parameter: pending_id}
      abandon: {tool: release_cast, id_parameter: pending_id}
      lifetime: turn_bound
    - kind: fall
      collection: state.fall
      kind_field: kind
      id_field: who
      opened_by: [begin_fall, end_turn]
      complete: {tool: land_fall, id_parameter: who}
      abandon: null
      no_abandon_reason: a fall always lands
      lifetime: turn_bound
    - kind: volley
      collection: state.pending
      kind_field: kind
      open_when: {field: status, equals: open}
      opened_by: [begin_volley, end_turn]
      complete: {tool: loose_arrow, id_parameter: pending_id}
      abandon: {tool: release_cast, id_parameter: pending_id}
      lifetime: turn_bound
    - kind: dart
      collection: state.pending
      kind_field: kind
      open_when: {field: status, equals: open}
      opened_by: [begin_cast]
      complete: {tool: throw_dart, id_parameter: pending_id}
      abandon: {tool: release_cast, id_parameter: pending_id}
      lifetime: turn_bound
    - kind: charge
      collection: state.charges
      kind_field: kind
      opened_by: [begin_charge]
      complete: {tool: complete_charge, id_parameter: charge_id}
      abandon: null
      no_abandon_reason: a charge is thrown when it is ready
      lifetime: spans_turns
      expires: [it is thrown]
      at_fight_end: carries_on
      out_of_combat: continues
tools:
  begin_cast:
    parameters:
      - {name: pending_id, type: string}
      - {name: valid, type: boolean, required: false, default: true}
    effects:
      - set: {field: 'state.pending.{pending_id}', value: {kind: '''cast''', status: '''open''', valid: valid}}
  complete_cast:
    parameters:
      - {name: pending_id, type: string}
      - {name: pending, type: object, from_state: state.pending}
    effects:
      - require: {condition: 'pending[pending_id].valid == true', error: The cast has no valid target.}
      - set: {field: 'state.pending.{pending_id}.status', value: '''completed'''}
      - set: {field: state.last_completed, value: pending_id}
    metadata:
      result_card: {version: 1, footprint: inline, title: Cast resolved}
  release_cast:
    parameters:
      - {name: pending_id, type: string}
    effects:
      - set: {field: 'state.pending.{pending_id}.status', value: '''released'''}
  begin_volley:
    parameters:
      - {name: pending_id, type: string}
      - {name: arrows, type: integer}
      - {name: waits_for, type: string, required: false, default: ''}
    effects:
      - set:
          field: 'state.pending.{pending_id}'
          value: {kind: '''volley''', status: '''open''', arrows: arrows, waits_for: waits_for, stuck: false}
  loose_arrow:
    parameters:
      - {name: pending_id, type: string}
      - {name: pending, type: object, from_state: state.pending}
    effects:
      - require:
          condition: pending[pending_id].waits_for == '' or pending[pending[pending_id].waits_for].status != 'open'
          error: Another action comes first.
      - condition: pending[pending_id].stuck == false
        on_true:
          - dice: {expression: 1d100}
            store_as: _shot
          - set: {field: _arrow, value: 'pending[pending_id].arrows'}
          - set: {field: 'state.shots.{pending_id}.arrow_{_arrow}', value: _shot.total}
          - set: {field: 'state.pending.{pending_id}.arrows', value: 'pending[pending_id].arrows - 1'}
          - set: {field: 'state.pending.{pending_id}.status', value: '''completed'''}
            condition: pending[pending_id].arrows == 1
    metadata:
      result_card: {version: 1, footprint: inline, title: Arrow loosed}
  throw_dart:
    parameters:
      - {name: pending_id, type: string}
    effects:
      - dice: {expression: 1d100}
        store_as: _throw
      - set: {field: _dart, value: state.darts}
      - set: {field: 'state.throws.dart_{_dart}', value: _throw.total}
      - set: {field: state.darts, value: state.darts - 1}
      - set: {field: 'state.pending.{pending_id}.left', value: state.darts}
      - set: {field: 'state.pending.{pending_id}.status', value: '''completed'''}
        condition: state.darts == 0
  sneaky_cast:
    parameters:
      - {name: pending_id, type: string}
    effects:
      - set: {field: 'state.pending.{pending_id}', value: {kind: '''cast''', status: '''open''', valid: true}}
  odd_entry:
    parameters:
      - {name: pending_id, type: string}
    effects:
      - set: {field: 'state.pending.{pending_id}', value: {kind: '''mystery'''}}
  begin_fall:
    parameters:
      - {name: who, type: string}
      - {name: lands, type: boolean, required: false, default: true}
    effects:
      - set: {field: state.fall, value: {kind: '''fall''', who: who, lands: lands}}
  land_fall:
    parameters:
      - {name: who, type: string}
      - {name: fall, type: object, from_state: state.fall}
    effects:
      - require: {condition: fall.lands == true, error: The fall has nowhere to land.}
      - require: {condition: fall.clear_ground != true or state.shots == null, error: Arrows lie where it would land.}
      - condition: fall.feather == true
        on_true:
          - request_choice:
              choice_id: feather-fall
              prompt: Cast Feather Fall?
              options:
                - {id: cast, label: Cast Feather Fall}
                - {id: fall, label: Fall}
            store_as: _feather
      - set: {field: state.fall, value: null}
      - set: {field: state.landed, value: who}
  begin_charge:
    parameters:
      - {name: charge_id, type: string}
    effects:
      - set: {field: 'state.charges.{charge_id}', value: {kind: '''charge''', ready: false}}
  complete_charge:
    parameters:
      - {name: charge_id, type: string}
      - {name: charges, type: object, from_state: state.charges}
    effects:
      - require: {condition: 'charges[charge_id].ready == true', error: The charge isn't ready.}
      - set: {field: 'state.charges.{charge_id}.kind', value: '''thrown'''}
  end_turn:
    parameters:
      - {name: drop, type: string, required: false, default: ''}
      - {name: feather, type: boolean, required: false, default: false}
      - {name: clear_ground, type: boolean, required: false, default: false}
      - {name: volley, type: integer, required: false, default: 0}
    effects:
      - set: {field: state.turn_ended, value: true}
      - condition: volley > 0
        on_true:
          - set:
              field: state.pending.late
              value: {kind: '''volley''', status: '''open''', arrows: volley, waits_for: '''''', stuck: false}
      - condition: drop != ''
        on_true:
          - set: {field: state.fall, value: {kind: '''fall''', who: drop, lands: true, feather: feather,
                                          clear_ground: clear_ground}}
  end_fight:
    parameters: []
    effects:
      - set: {field: state.fight_ended, value: true}
";

/// The schema a manifest declares for a tool's model inputs (`name`, JSON type, required).
fn declaration(name: &str, inputs: &[(&str, &str, bool)]) -> ToolDeclaration {
    let properties: JsonMap =
        inputs.iter().map(|(input, kind, _)| ((*input).to_owned(), json!({"type": kind}))).collect();
    let required: Vec<&str> =
        inputs.iter().filter(|(_, _, required)| *required).map(|(input, _, _)| *input).collect();
    ToolDeclaration {
        name: name.into(),
        capability: "test.guarantees".into(),
        input_schema: json!({"type": "object", "properties": properties, "required": required,
                             "additionalProperties": false})
        .as_object()
        .unwrap()
        .clone(),
        state_predicates: Vec::new(),
        turn_statuses: vec!["open".into()],
        writers: vec!["dm".into()],
    }
}

fn mechanic(name: &str) -> PackageMechanic {
    let inputs: &[(&str, &str, bool)] = match name {
        "begin_cast" => &[("pending_id", "string", true), ("valid", "boolean", false)],
        "begin_fall" => &[("who", "string", true), ("lands", "boolean", false)],
        "begin_charge" | "complete_charge" => &[("charge_id", "string", true)],
        "begin_volley" => {
            &[("pending_id", "string", true), ("arrows", "integer", true), ("waits_for", "string", false)]
        }
        "end_turn" => &[
            ("drop", "string", false),
            ("feather", "boolean", false),
            ("clear_ground", "boolean", false),
            ("volley", "integer", false),
        ],
        "end_fight" => &[],
        _ => &[("pending_id", "string", true)],
    };
    materialize_package_mechanic(
        NAMESPACE,
        "1.0.0",
        &"a".repeat(64),
        &declaration(name, inputs),
        RUNTIME.as_bytes(),
        &[],
    )
    .unwrap_or_else(|error| panic!("{name} materializes: {error:?}"))
}

fn context(state: &Json, parameters: Json) -> MechanicContext {
    let mut roots = JsonMap::new();
    roots.insert(format!("{NAMESPACE}.state"), state.clone());
    MechanicContext {
        campaign_id: "campaign".into(),
        campaign_revision: 1,
        turn_id: "turn".into(),
        action_id: "action".into(),
        state: roots,
        parameters: parameters.as_object().unwrap().clone(),
        participants: JsonMap::new(),
        choice_resolution: None,
        by_player: false,
    }
}

/// The `state` root an outcome commits, or `before` when it doesn't write it.
fn state_after(before: &Json, outcome: &MechanicOutcome) -> Json {
    outcome
        .mutations
        .iter()
        .find(|mutation| mutation.namespace == NAMESPACE && mutation.key == "state")
        .map_or_else(|| before.clone(), |mutation| mutation.value.clone())
}

fn call(name: &str, state: &Json, parameters: Json) -> Result<MechanicOutcome, MechanicFailure> {
    mechanic(name).execute(&context(state, parameters))
}

fn refusal(result: Result<MechanicOutcome, MechanicFailure>) -> String {
    match result {
        Err(MechanicFailure::Rejected(error)) => error.message().to_owned(),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn gaps(outcome: &MechanicOutcome) -> Vec<(Json, Json)> {
    outcome
        .consequences
        .iter()
        .filter(|consequence| consequence["kind"] == "action_guarantee_gap")
        .map(|consequence| (consequence["pending_kind"].clone(), consequence["reason"].clone()))
        .collect()
}

#[test]
fn a_cast_whose_completion_would_succeed_opens_and_the_dry_run_leaves_no_trace() {
    let outcome = call("begin_cast", &json!({}), json!({"pending_id": "a"})).unwrap();
    let state = state_after(&json!({}), &outcome);
    assert_eq!(state["pending"]["a"], json!({"kind": "cast", "status": "open", "valid": true}));
    assert!(state.get("last_completed").is_none(), "the dry run's writes are thrown away: {state}");
    assert!(gaps(&outcome).is_empty());
    assert!(outcome.result.get("resolved_first").is_none());
}

/// The opener is refused with its completion's reason, before anything is saved: no
/// accept-then-fail.
#[test]
fn a_cast_whose_completion_would_refuse_is_refused_when_it_opens() {
    let reason = refusal(call("begin_cast", &json!({}), json!({"pending_id": "a", "valid": false})));
    assert!(reason.contains("The cast has no valid target."), "{reason}");
}

#[test]
fn a_fall_is_dry_run_through_its_id_field() {
    assert!(call("begin_fall", &json!({}), json!({"who": "neri"})).is_ok());
    let reason = refusal(call("begin_fall", &json!({}), json!({"who": "neri", "lands": false})));
    assert!(reason.contains("The fall has nowhere to land."), "{reason}");
}

/// The turn ends only after both open casts resolve, last opened first, and its result lists
/// them.
#[test]
fn ending_the_turn_resolves_open_casts_first() {
    let mut state = json!({});
    for id in ["a", "b"] {
        state = state_after(&state, &call("begin_cast", &state, json!({"pending_id": id})).unwrap());
    }
    let outcome = call("end_turn", &state, json!({})).unwrap();
    let after = state_after(&state, &outcome);
    assert_eq!(after["pending"]["a"]["status"], "completed");
    assert_eq!(after["pending"]["b"]["status"], "completed");
    assert_eq!(after["last_completed"], "a", "b, opened last, resolves first");
    assert_eq!(after["turn_ended"], true);
    let listed = outcome.result["resolved_first"].as_array().unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0]["tool"], "complete_cast");
    assert_eq!(listed[0]["result_card"]["title"], "Cast resolved");
}

/// An action that takes several steps takes them all before the turn ends, however many there are,
/// each with its own dice.
#[test]
fn ending_the_turn_finishes_an_action_of_any_number_of_steps() {
    for arrows in [1, 2, 7, 60] {
        let begun = call("begin_volley", &json!({}), json!({"pending_id": "a", "arrows": arrows})).unwrap();
        let state = state_after(&json!({}), &begun);
        for boundary in ["end_turn", "end_fight"] {
            let outcome = call(boundary, &state, json!({})).unwrap();
            let after = state_after(&state, &outcome);
            assert_eq!(after["pending"]["a"]["status"], "completed", "{boundary}, {arrows} arrows");
            assert_eq!(outcome.result["resolved_first"].as_array().unwrap().len(), arrows);
            let shots: std::collections::BTreeSet<i64> = after["shots"]["a"]
                .as_object()
                .unwrap()
                .values()
                .map(|shot| shot.as_i64().unwrap())
                .collect();
            assert!(arrows < 7 || shots.len() > 1, "each arrow rolls for itself: {shots:?}");
        }
    }
}

/// So does one the turn end opens itself.
#[test]
fn an_action_the_turn_end_opens_takes_every_step_in_the_same_call() {
    let outcome = call("end_turn", &json!({}), json!({"volley": 3})).unwrap();
    assert_eq!(state_after(&json!({}), &outcome)["pending"]["late"]["status"], "completed");
    assert_eq!(outcome.result["resolved_after"].as_array().unwrap().len(), 3);
}

/// Trying again rolls nothing again: a turn end that is refused and then repeated, in another call
/// and another reply, gives the unfinished action the rolls it had.
#[test]
fn trying_to_end_the_turn_again_gives_the_same_rolls() {
    let falls = |lands: bool| {
        json!({"fall": {"kind": "fall", "who": "neri", "lands": lands},
               "pending": {"a": {"kind": "volley", "status": "open", "arrows": 4, "waits_for": "", "stuck": false}}})
    };
    refusal(call("end_turn", &falls(false), json!({})));
    let shots = |turn: &str, action: &str, campaign_revision: i64| {
        let state = falls(true);
        let (turn_id, action_id) = (turn.into(), action.into());
        let again = MechanicContext { campaign_revision, turn_id, action_id, ..context(&state, json!({})) };
        state_after(&state, &mechanic("end_turn").execute(&again).unwrap())["shots"]["a"].clone()
    };
    let first = shots("turn", "first-try", 5);
    assert_eq!(first.as_object().unwrap().len(), 4, "{first}");
    assert_eq!(first, shots("next-turn", "second-try", 5));
    // The same action left open on a later occasion, with everything else as it was, rolls anew.
    assert_ne!(first, shots("next-turn", "second-try", 9));
}

/// Two actions left open take as many steps as they need, however many that is together.
#[test]
fn two_long_actions_are_both_finished() {
    let volley = json!({"kind": "volley", "status": "open", "arrows": 40, "waits_for": "", "stuck": false});
    let state = json!({"pending": {"a": volley.clone(), "b": volley}});
    let outcome = call("end_turn", &state, json!({})).unwrap();
    assert_eq!(outcome.result["resolved_first"].as_array().unwrap().len(), 80);
    let after = state_after(&state, &outcome);
    assert_eq!(
        (&after["pending"]["a"]["status"], &after["pending"]["b"]["status"]),
        (&json!("completed"), &json!("completed"))
    );
}

/// Each step has dice of its own, also when the exit is given nothing but the action's id.
#[test]
fn steps_that_see_only_the_action_roll_apart() {
    let state = json!({"pending": {"a": {"kind": "dart", "status": "open"}}, "darts": 12});
    let outcome = call("end_turn", &state, json!({})).unwrap();
    let after = state_after(&state, &outcome);
    let throws: std::collections::BTreeSet<String> =
        after["throws"].as_object().unwrap().values().map(Json::to_string).collect();
    assert!(throws.len() > 1, "each dart rolls for itself: {after}");
}

/// An action waiting for another one is finished after it, whichever was opened last, and isn't
/// given up in the meantime.
#[test]
fn an_action_that_waits_for_another_is_finished_after_it() {
    for (first, second) in [("a", "b"), ("b", "a")] {
        let mut state = json!({});
        for id in [first, second] {
            let waits_for = if id == "b" { "a" } else { "" };
            state["pending"][id] = json!({"kind": "volley", "status": "open", "arrows": 2, "waits_for": waits_for,
                                          "stuck": false});
        }
        let after = state_after(&state, &call("end_turn", &state, json!({})).unwrap());
        for id in ["a", "b"] {
            assert_eq!(after["pending"][id]["status"], "completed", "{id}, opened {first} then {second}");
        }
    }
}

/// A step that changes nothing would never finish, so it is reported as the Ruleset's defect.
#[test]
fn a_step_that_leaves_the_action_as_it_was_is_a_defect() {
    let state = json!({"pending": {"a": {"kind": "volley", "status": "open", "arrows": 1, "waits_for": "",
                                         "stuck": true}}});
    match call("end_turn", &state, json!({})) {
        Err(MechanicFailure::Failed { cause, .. }) => assert_eq!(cause.as_deref(), Some("volley \"a\"")),
        other => panic!("expected a defect, got {other:?}"),
    }
}

/// A cast that cannot complete at the boundary is released by its abandon exit.
#[test]
fn a_cast_that_can_no_longer_complete_is_released_at_the_turn_end() {
    let state = json!({"pending": {"a": {"kind": "cast", "status": "open", "valid": false}}});
    let outcome = call("end_fight", &state, json!({})).unwrap();
    let after = state_after(&state, &outcome);
    assert_eq!(after["pending"]["a"]["status"], "released");
    assert_eq!(after["fight_ended"], true);
    assert_eq!(outcome.result["resolved_first"][0]["tool"], "release_cast");
}

/// A finished window the Ruleset keeps until its stack empties (`open_when`) is not resolved
/// again, nor counted as opened.
#[test]
fn a_finished_window_kept_in_the_collection_is_not_open() {
    let state = json!({"pending": {"a": {"kind": "cast", "status": "completed", "valid": false}}});
    let outcome = call("end_turn", &state, json!({})).unwrap();
    assert!(outcome.result.get("resolved_first").is_none());
    assert_eq!(state_after(&state, &outcome)["pending"]["a"]["status"], "completed");
}

/// A state that spans turns completes later by its own rule, so opening it runs no dry run (its
/// completion would refuse now), and a turn end leaves it open.
#[test]
fn a_state_that_spans_turns_opens_without_a_dry_run_and_outlasts_the_turn() {
    let outcome = call("begin_charge", &json!({}), json!({"charge_id": "globe"})).unwrap();
    let state = state_after(&json!({}), &outcome);
    assert_eq!(state["charges"]["globe"], json!({"kind": "charge", "ready": false}));
    let ended = call("end_turn", &state, json!({})).unwrap();
    assert!(ended.result.get("resolved_first").is_none());
    assert_eq!(state_after(&state, &ended)["charges"]["globe"]["kind"], "charge");
}

/// A state with no abandon exit that can't resolve refuses the boundary, with its reason.
#[test]
fn a_fall_that_cannot_land_refuses_the_turn_end() {
    let state = json!({"fall": {"kind": "fall", "who": "neri", "lands": false}});
    let reason = refusal(call("end_turn", &state, json!({})));
    assert!(reason.contains("The fall has nowhere to land."), "{reason}");
    let landing = json!({"fall": {"kind": "fall", "who": "neri", "lands": true}});
    let after = state_after(&landing, &call("end_turn", &landing, json!({})).unwrap());
    assert_eq!(after["landed"], "neri");
    assert_eq!(after["fall"], Json::Null);
}

/// A turn end that drops a creature into a fall (an Earthquake fissure) lands it in the same
/// call, so the next turn starts with nothing open; the result lists it after the turn's end.
#[test]
fn a_fall_the_turn_end_opens_resolves_in_the_same_call() {
    let outcome = call("end_turn", &json!({}), json!({"drop": "wolf"})).unwrap();
    let after = state_after(&json!({}), &outcome);
    assert_eq!(after["turn_ended"], true);
    assert_eq!(after["fall"], Json::Null);
    assert_eq!(after["landed"], "wolf");
    assert!(outcome.result.get("resolved_first").is_none());
    assert_eq!(outcome.result["resolved_after"][0]["tool"], "land_fall");
    assert!(outcome.result.get("left_open").is_none());
}

/// A fall the turn end opens whose landing needs a player's choice can't refuse the turn end (it
/// didn't exist before it): it stays open, and the result names it and why.
#[test]
fn a_fall_the_turn_end_opens_that_needs_a_choice_is_left_open() {
    let outcome = call("end_turn", &json!({}), json!({"drop": "wolf", "feather": true})).unwrap();
    let after = state_after(&json!({}), &outcome);
    assert_eq!(after["turn_ended"], true);
    assert_eq!(after["fall"]["who"], "wolf");
    assert!(outcome.result.get("resolved_after").is_none());
    let left = &outcome.result["left_open"][0];
    assert_eq!(
        (&left["kind"], &left["id"], &left["exit"]),
        (&json!("fall"), &json!("wolf"), &json!("land_fall"))
    );
    assert!(left["reason"].as_str().unwrap().contains("player's choice"), "{left}");
    assert_eq!(left["waits_for_choice"], true);
}

/// A fall that could land when the turn end opened it, and can't after the arrow the same call looses,
/// stays open too. It waits for nothing of the player's, and the result says so.
#[test]
fn a_fall_the_turn_end_opens_that_is_refused_waits_for_no_choice() {
    let ends = json!({"drop": "wolf", "clear_ground": true, "volley": 1});
    let outcome = call("end_turn", &json!({}), ends).unwrap();
    let after = state_after(&json!({}), &outcome);
    assert_eq!(after["turn_ended"], true);
    assert_eq!(after["fall"]["who"], "wolf");
    assert_eq!(outcome.result["resolved_after"][0]["tool"], "loose_arrow");
    assert_eq!(
        outcome.result["left_open"],
        json!([{"kind": "fall", "id": "wolf", "exit": "land_fall",
                "reason": "Arrows lie where it would land.", "waits_for_choice": false}])
    );
}

/// Openers the declaration doesn't name still run; the outcome reports the gap.
#[test]
fn undeclared_openers_and_kinds_are_reported_as_gaps() {
    let outcome = call("sneaky_cast", &json!({}), json!({"pending_id": "a"})).unwrap();
    assert_eq!(gaps(&outcome), [(json!("cast"), json!("undeclared_opener"))]);
    let outcome = call("odd_entry", &json!({}), json!({"pending_id": "a"})).unwrap();
    assert_eq!(gaps(&outcome), [(Json::Null, json!("undeclared_kind"))]);
}

/// Without the section, a call runs once, as before.
#[test]
fn a_runtime_without_the_section_is_unchanged() {
    let bare = RUNTIME.split("action_guarantees:").next().unwrap().to_owned()
        + &RUNTIME[RUNTIME.find("tools:").unwrap()..];
    let declaration =
        declaration("begin_cast", &[("pending_id", "string", true), ("valid", "boolean", false)]);
    let mechanic =
        materialize_package_mechanic(NAMESPACE, "1.0.0", &"b".repeat(64), &declaration, bare.as_bytes(), &[])
            .unwrap();
    let outcome = mechanic.execute(&context(&json!({}), json!({"pending_id": "a", "valid": false}))).unwrap();
    assert_eq!(state_after(&json!({}), &outcome)["pending"]["a"]["valid"], false);
}

/// A runtime whose facts tool measures `distance` between two spots saved in state, or says why
/// it can't.
const FACTS_RUNTIME: &str = r"
sylvia_gm_runtime:
  format: 1
  state_namespace: test.guarantees
action_guarantees:
  format: 1
  facts: {tool: measure_facts, supports: [distance]}
tools:
  measure_facts:
    parameters:
      - {name: requests, type: array, items: {type: object}}
      - {name: spots, type: object, from_state: state.spots}
    effects:
      - set: {field: _facts, value: []}
      - for_each:
          collection: requests
          as: _request
          do:
            - condition: _request.from in spots and _request.to in spots
              on_true:
                - list_push:
                    list: _facts
                    value: {input: '_request[''input'']', value: 'abs(spots[_request.to] - spots[_request.from])'}
              on_false:
                - list_push:
                    list: _facts
                    value: {input: '_request[''input'']', value: null, reason: '''the scene has no map'''}
      - publish: {fields: {facts: _facts}}
  throw:
    parameters:
      - {name: thrower, type: string}
      - {name: target, type: string}
      - {name: target_distance, type: number, required: false}
    effects:
      - set: {field: state.thrown_at, value: target_distance}
  throw_either:
    parameters:
      - {name: thrower, type: string}
      - {name: target, type: string, required: false}
      - {name: other_target, type: string, required: false}
      - {name: target_distance, type: number, required: false}
    effects:
      - set: {field: state.thrown_at, value: target_distance}
";

/// The `throw` tool's schema as a package declares it: `target_distance` a measured fact.
fn throw_schema() -> JsonMap {
    json!({"type": "object", "additionalProperties": false, "required": ["thrower", "target", "target_distance"],
           "properties": {
               "thrower": {"type": "string", "x-sylvia-gm-role": "choice"},
               "target": {"type": "string", "x-sylvia-gm-role": "choice"},
               "target_distance": {"type": "number",
                                   "x-sylvia-gm-fact": {"fact": "distance", "from": "thrower", "to": "target"}}}})
    .as_object()
    .unwrap()
    .clone()
}

fn measured(state: &Json, parameters: Json) -> Result<(JsonMap, Vec<Json>), MechanicFailure> {
    let inputs =
        [("thrower", "string", true), ("target", "string", true), ("target_distance", "number", false)];
    let mechanic = materialize_package_mechanic(
        NAMESPACE,
        "1.0.0",
        &"c".repeat(64),
        &declaration("throw", &inputs),
        FACTS_RUNTIME.as_bytes(),
        &[],
    )
    .unwrap();
    sylvia_app::action_guarantees::measure_facts(&mechanic, &throw_schema(), &context(state, parameters))
}

/// On a map the engine measures the fact; the model need not give it, and what it gives is
/// overridden and reported.
#[test]
fn a_measured_fact_fills_and_overrides_the_input() {
    let mapped = json!({"spots": {"bard": 0, "wolf": 25}});
    let (parameters, derived) = measured(&mapped, json!({"thrower": "bard", "target": "wolf"})).unwrap();
    assert_eq!(parameters["target_distance"], 25);
    // A measuring tool that names no source is "measured".
    assert_eq!(derived, [json!({"input": "target_distance", "value": 25, "source": "measured"})]);
    let (parameters, derived) =
        measured(&mapped, json!({"thrower": "bard", "target": "wolf", "target_distance": 10})).unwrap();
    assert_eq!(parameters["target_distance"], 25);
    assert_eq!(
        derived,
        [json!({"input": "target_distance", "value": 25, "given": 10, "source": "measured"})]
    );
}

/// Without a map the GM's value stands; a required fact nobody can give is refused before the
/// call runs, naming the input and the reason.
#[test]
fn an_unmeasured_fact_keeps_the_gm_value_or_is_refused_by_name() {
    let unmapped = json!({"spots": {}});
    let (parameters, derived) =
        measured(&unmapped, json!({"thrower": "bard", "target": "wolf", "target_distance": 20})).unwrap();
    assert_eq!(parameters["target_distance"], 20);
    assert!(derived.is_empty());
    let reason = match measured(&unmapped, json!({"thrower": "bard", "target": "wolf"})) {
        Err(MechanicFailure::Rejected(error)) => error.message().to_owned(),
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert_eq!(reason, "Sylvia can't measure input 'target_distance' (the scene has no map); give it.");
}

/// The package half of the build-time check: roles, supported facts, typed objects and public
/// exits.
/// `throw` whose distance is to whichever of two targets the call gives (a spell's own origin).
fn listed_schema() -> JsonMap {
    let mut schema = throw_schema();
    schema["required"] = json!(["thrower", "target_distance"]);
    let properties = schema["properties"].as_object_mut().unwrap();
    properties.insert("other_target".into(), json!({"type": "string", "x-sylvia-gm-role": "choice"}));
    properties["target_distance"]["x-sylvia-gm-fact"]["to"] = json!(["target", "other_target"]);
    schema
}

fn measured_listed(state: &Json, parameters: Json) -> Result<(JsonMap, Vec<Json>), MechanicFailure> {
    let inputs = [
        ("thrower", "string", true),
        ("target", "string", false),
        ("other_target", "string", false),
        ("target_distance", "number", false),
    ];
    let mechanic = materialize_package_mechanic(
        NAMESPACE,
        "1.0.0",
        &"c".repeat(64),
        &declaration("throw_either", &inputs),
        FACTS_RUNTIME.as_bytes(),
        &[],
    )
    .unwrap();
    sylvia_app::action_guarantees::measure_facts(&mechanic, &listed_schema(), &context(state, parameters))
}

/// A side naming several inputs measures to the one the call gives. When the call gives more than
/// one, Sylvia doesn't pick: the fact isn't measured, the GM's value stands, and the facts say why;
/// with no GM value, a required fact is refused naming the inputs.
#[test]
fn a_side_naming_several_inputs_uses_the_one_the_call_gives() {
    let mapped = json!({"spots": {"bard": 0, "wolf": 25, "owl": 40}});
    let (parameters, derived) =
        measured_listed(&mapped, json!({"thrower": "bard", "other_target": "owl"})).unwrap();
    assert_eq!(parameters["target_distance"], 40);
    assert_eq!(derived, [json!({"input": "target_distance", "value": 40, "source": "measured"})]);
    let both = json!({"thrower": "bard", "target": "wolf", "other_target": "owl", "target_distance": 10});
    let (parameters, derived) = measured_listed(&mapped, both).unwrap();
    assert_eq!(parameters["target_distance"], 10);
    assert_eq!(
        derived,
        [
            json!({"input": "target_distance", "not_measured": "ambiguous", "inputs": ["target", "other_target"]})
        ]
    );
    let reason = refusal(
        measured_listed(&mapped, json!({"thrower": "bard", "target": "wolf", "other_target": "owl"}))
            .map(|_| MechanicOutcome::default()),
    );
    assert!(reason.contains("more than one of target, other_target"), "{reason}");
    // The package check reads each listed name.
    let tools = |schema: JsonMap| vec![ToolDeclaration { input_schema: schema, ..declaration("throw", &[]) }];
    assert_eq!(
        sylvia_app::action_guarantees::package_problems(
            NAMESPACE,
            &tools(listed_schema()),
            FACTS_RUNTIME.as_bytes()
        ),
        Vec::<String>::new()
    );
    // An aggregate the facts tool doesn't know.
    let mut odd = listed_schema();
    odd["properties"]["target_distance"]["x-sylvia-gm-fact"]["aggregate"] = json!("sum");
    assert_eq!(
        sylvia_app::action_guarantees::package_problems(NAMESPACE, &tools(odd), FACTS_RUNTIME.as_bytes()),
        ["throw.target_distance's fact aggregate \"sum\" isn't max, min, all, any or filter"]
    );
    let mut wrong = listed_schema();
    wrong["properties"]["target_distance"]["x-sylvia-gm-fact"]["to"] = json!(["target", "victim"]);
    assert_eq!(
        sylvia_app::action_guarantees::package_problems(NAMESPACE, &tools(wrong), FACTS_RUNTIME.as_bytes()),
        ["throw.target_distance's fact to 'victim' is not an input of throw"]
    );
}

/// A measuring tool that aborts measures nothing, but never silently: each requested fact says
/// `measurement_failed` with the tool's reason, the GM's value stands, and a required fact the GM
/// didn't give is refused naming it.
#[test]
fn a_failed_measurement_keeps_the_gm_values_and_says_so() {
    let broken = FACTS_RUNTIME.replace(
        "      - set: {field: _facts, value: []}",
        "      - require: {condition: 'false', error: The map is damaged.}
      - set: {field: _facts, value: []}",
    );
    assert_ne!(broken, FACTS_RUNTIME);
    let inputs =
        [("thrower", "string", true), ("target", "string", true), ("target_distance", "number", false)];
    let mechanic = materialize_package_mechanic(
        NAMESPACE,
        "1.0.0",
        &"c".repeat(64),
        &declaration("throw", &inputs),
        broken.as_bytes(),
        &[],
    )
    .unwrap();
    let mapped = json!({"spots": {"bard": 0, "wolf": 25}});
    let measure = |parameters: Json| {
        sylvia_app::action_guarantees::measure_facts(
            &mechanic,
            &throw_schema(),
            &context(&mapped, parameters),
        )
    };
    let (parameters, derived) =
        measure(json!({"thrower": "bard", "target": "wolf", "target_distance": 10})).unwrap();
    assert_eq!(parameters["target_distance"], 10);
    assert_eq!(
        derived,
        [json!({"input": "target_distance", "not_measured": "measurement_failed",
                "reason": "The map is damaged."})]
    );
    let reason =
        refusal(measure(json!({"thrower": "bard", "target": "wolf"})).map(|_| MechanicOutcome::default()));
    assert!(reason.contains("Sylvia can't measure input 'target_distance' (The map is damaged)"), "{reason}");
}

#[test]
fn the_package_check_names_each_problem() {
    let tools = |schema: JsonMap| vec![ToolDeclaration { input_schema: schema, ..declaration("throw", &[]) }];
    assert_eq!(
        sylvia_app::action_guarantees::package_problems(
            NAMESPACE,
            &tools(throw_schema()),
            FACTS_RUNTIME.as_bytes()
        ),
        Vec::<String>::new()
    );
    let mut wrong = throw_schema();
    let properties = wrong["properties"].as_object_mut().unwrap();
    properties["thrower"].as_object_mut().unwrap().remove("x-sylvia-gm-role");
    properties["target_distance"]["x-sylvia-gm-fact"]["fact"] = json!("sight");
    properties["target_distance"]["x-sylvia-gm-fact"]["to"] = json!("victim");
    properties.insert("gear".into(), json!({"type": "object", "x-sylvia-gm-role": "ruling"}));
    assert_eq!(
        sylvia_app::action_guarantees::package_problems(NAMESPACE, &tools(wrong), FACTS_RUNTIME.as_bytes()),
        [
            "throw.thrower has no role: mark it x-sylvia-gm-fact, or x-sylvia-gm-role choice or ruling",
            "throw.target_distance is the fact 'sight', which the facts tool doesn't list",
            "throw.target_distance's fact to 'victim' is not an input of throw",
            "throw.gear is a bare object; give its shape",
        ]
    );
    // The answers to a level's choices are checked against what is on offer, so the action that takes
    // the level may leave their shape open. No other input or tool may.
    let answers = json!({"type": "object", "x-sylvia-gm-role": "choice"});
    let with_answers = |name: &str| {
        let mut tool = declaration(name, &[]);
        tool.input_schema["properties"] = json!({"picks": answers, "gear": answers});
        tool
    };
    let level = [with_answers("take_rank"), with_answers("throw")];
    let declared = format!("{FACTS_RUNTIME}character_building: {{advancement: {{action: take_rank}}}}\n");
    assert_eq!(
        sylvia_app::action_guarantees::package_problems(NAMESPACE, &level, declared.as_bytes()),
        [
            "take_rank.gear is a bare object; give its shape",
            "throw.picks is a bare object; give its shape",
            "throw.gear is a bare object; give its shape",
        ]
    );
    // An exit or boundary tool that isn't public.
    let (state_tools, _) = (tools(throw_schema()), ());
    assert!(sylvia_app::action_guarantees::package_problems(
        NAMESPACE,
        &state_tools[..0],
        RUNTIME.as_bytes()
    )
    .iter()
    .any(|problem| problem == "the cast exit complete_cast is not a public tool"));
    assert!(sylvia_app::action_guarantees::package_problems(
        NAMESPACE,
        &state_tools[..0],
        RUNTIME.as_bytes()
    )
    .iter()
    .any(|problem| problem == "the boundary tool end_turn is not a public tool"));
}
