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
/// `fall`, one at a time, which only landing ends. Each opener writes what its completion checks.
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
      opened_by: [begin_cast]
      complete: {tool: complete_cast, id_parameter: pending_id}
      abandon: {tool: release_cast, id_parameter: pending_id}
      lifetime: turn_bound
    - kind: fall
      collection: state.fall
      kind_field: kind
      id_field: who
      opened_by: [begin_fall]
      complete: {tool: land_fall, id_parameter: who}
      abandon: null
      no_abandon_reason: a fall always lands
      lifetime: turn_bound
tools:
  begin_cast:
    parameters:
      - {name: pending_id, type: string}
      - {name: valid, type: boolean, required: false, default: true}
    effects:
      - set: {field: 'state.pending.{pending_id}', value: {kind: '''cast''', valid: valid}}
  complete_cast:
    parameters:
      - {name: pending_id, type: string}
      - {name: pending, type: object, from_state: state.pending}
    effects:
      - require: {condition: 'pending[pending_id].valid == true', error: The cast has no valid target.}
      - set: {field: 'state.pending.{pending_id}.kind', value: '''done'''}
      - set: {field: state.last_completed, value: pending_id}
    metadata:
      result_card: {version: 1, footprint: inline, title: Cast resolved}
  release_cast:
    parameters:
      - {name: pending_id, type: string}
    effects:
      - set: {field: 'state.pending.{pending_id}.kind', value: '''released'''}
  sneaky_cast:
    parameters:
      - {name: pending_id, type: string}
    effects:
      - set: {field: 'state.pending.{pending_id}', value: {kind: '''cast''', valid: true}}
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
      - set: {field: state.fall, value: null}
      - set: {field: state.landed, value: who}
  end_turn:
    parameters: []
    effects:
      - set: {field: state.turn_ended, value: true}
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
        "end_turn" | "end_fight" => &[],
        _ => &[("pending_id", "string", true)],
    };
    materialize_package_mechanic(
        NAMESPACE,
        "1.0.0",
        &"a".repeat(64),
        &declaration(name, inputs),
        RUNTIME.as_bytes(),
    )
    .unwrap_or_else(|error| panic!("{name} materializes: {error:?}"))
}

fn context(state: &Json, parameters: Json) -> MechanicContext {
    let mut roots = JsonMap::new();
    roots.insert(format!("{NAMESPACE}.state"), state.clone());
    MechanicContext {
        campaign_id: "campaign".into(),
        turn_id: "turn".into(),
        action_id: "action".into(),
        state: roots,
        parameters: parameters.as_object().unwrap().clone(),
        participants: JsonMap::new(),
        choice_resolution: None,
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
    assert_eq!(state["pending"]["a"], json!({"kind": "cast", "valid": true}));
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
    assert_eq!(after["pending"]["a"]["kind"], "done");
    assert_eq!(after["pending"]["b"]["kind"], "done");
    assert_eq!(after["last_completed"], "a", "b, opened last, resolves first");
    assert_eq!(after["turn_ended"], true);
    let listed = outcome.result["resolved_first"].as_array().unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0]["tool"], "complete_cast");
    assert_eq!(listed[0]["result_card"]["title"], "Cast resolved");
}

/// A cast that can no longer complete at the boundary is released by its abandon exit.
#[test]
fn a_cast_that_can_no_longer_complete_is_released_at_the_turn_end() {
    let state = json!({"pending": {"a": {"kind": "cast", "valid": false}}});
    let outcome = call("end_fight", &state, json!({})).unwrap();
    let after = state_after(&state, &outcome);
    assert_eq!(after["pending"]["a"]["kind"], "released");
    assert_eq!(after["fight_ended"], true);
    assert_eq!(outcome.result["resolved_first"][0]["tool"], "release_cast");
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
        materialize_package_mechanic(NAMESPACE, "1.0.0", &"b".repeat(64), &declaration, bare.as_bytes())
            .unwrap();
    let outcome = mechanic.execute(&context(&json!({}), json!({"pending_id": "a", "valid": false}))).unwrap();
    assert_eq!(state_after(&json!({}), &outcome)["pending"]["a"]["valid"], false);
}
