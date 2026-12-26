//! What a control checks before it is offered (`player_controls.preflight`), on a small made-up
//! ruleset: a boat in a harbour, moored or fogbound by the state of the tide. The check runs on
//! its own copy of the campaign, so it may bring the boat's conditions up to date there.

use serde_json::{json, Value as Json};
use std::collections::BTreeSet;
use sylvia_app::package_mechanic::{materialize_package_mechanic, materialize_player_action_checker, Seen};
use sylvia_base::JsonMap;
use sylvia_domain::authority::MechanicContext;
use sylvia_domain::package_library::ToolDeclaration;

const NAMESPACE: &str = "test.harbour";

/// Fog lies on a boat until the tide reaches `fog_until`; at low tide the boat is moored.
const RUNTIME: &str = r"
sylvia_gm_runtime:
  format: 1
  state_namespace: test.harbour
state_kinds:
  boat:
    type: object
    properties:
      conditions: {type: array, items: {type: string}}
      at: {type: string}
tools:
  cast_off:
    parameters:
      - {name: boat, type: string, resolve: entity, kind: boat}
    metadata:
      player_controls: {preflight: [look_at_the_channel]}
    effects:
      - call: look_at_the_channel
        params: {boat: '{_boat_id}'}
      - set: {field: boat.at, value: '''sea'''}
  look_at_the_channel:
    parameters:
      - {name: boat, type: string, resolve: entity, kind: boat}
    effects:
      - call: bring_up_to_date
        params: {boat: '{_boat_id}'}
      - require: {condition: '''moored'' not in boat.conditions', error: The boat is still moored.}
  bring_up_to_date:
    parameters:
      - {name: boat, type: string, resolve: entity, kind: boat}
    effects:
      - remove_condition: {target: boat, condition: fogbound}
      - condition: state.tide < state.fog_until
        on_true:
          - apply_condition: {target: boat, condition: fogbound}
      - remove_condition: {target: boat, condition: moored}
      - condition: state.tide < 1
        on_true:
          - apply_condition: {target: boat, condition: moored}
";

fn cast_off() -> ToolDeclaration {
    ToolDeclaration {
        name: "cast_off".into(),
        capability: NAMESPACE.into(),
        input_schema: json!({"type": "object", "additionalProperties": false, "required": ["boat"],
            "properties": {"boat": {"type": "string", "x-sylvia-gm-reference": "entity"}}})
        .as_object()
        .unwrap()
        .clone(),
        state_predicates: Vec::new(),
        turn_statuses: vec!["open".into()],
        writers: vec!["dm".into()],
    }
}

/// The campaign with the tide at `tide`: the tern was moored and in fog when it was last saved.
fn harbour(tide: i64) -> JsonMap {
    let mut roots = JsonMap::new();
    roots.insert(format!("{NAMESPACE}.state"), json!({"tide": tide, "fog_until": 5}));
    roots.insert(
        format!("{NAMESPACE}.entities"),
        json!({"tern": {"conditions": ["moored", "fogbound"], "at": "quay"}}),
    );
    roots.insert(format!("{NAMESPACE}.combat"), json!({}));
    roots
}

fn the_tern() -> JsonMap {
    json!({"boat": "tern"}).as_object().unwrap().clone()
}

/// Why the tern can't cast off, if it can't. The campaign it looked at must be as it was.
fn why_not(tide: i64) -> Option<String> {
    let checker = materialize_player_action_checker(NAMESPACE, &cast_off(), RUNTIME.as_bytes()).unwrap();
    let seen = Seen { state: harbour(tide), participants: JsonMap::new() };
    let decision = checker.decide(&the_tern(), &seen, &BTreeSet::new());
    assert_eq!(seen.state, harbour(tide), "the look saved nothing");
    decision.reason
}

#[test]
fn a_look_brings_conditions_up_to_date_on_its_own_copy() {
    // Ten looks, and the fog is still on the boat when it leaves.
    for _ in 0..10 {
        assert_eq!(why_not(3), None);
    }
    let mechanic =
        materialize_package_mechanic(NAMESPACE, "1.0.0", &"a".repeat(64), &cast_off(), RUNTIME.as_bytes())
            .unwrap();
    let outcome = mechanic
        .execute(&MechanicContext {
            campaign_id: "campaign".into(),
            turn_id: "turn".into(),
            action_id: "action".into(),
            state: harbour(3),
            parameters: the_tern(),
            participants: JsonMap::new(),
            choice_resolution: None,
        })
        .unwrap();
    let entities: &Json =
        &outcome.mutations.iter().find(|mutation| mutation.key == "entities").expect("the boat moved").value;
    assert_eq!(entities["tern"], json!({"conditions": ["fogbound"], "at": "sea"}));
}

#[test]
fn a_look_still_refuses_in_the_rulesets_words() {
    let reason = why_not(0).expect("the boat is moored at low tide");
    assert!(reason.contains("The boat is still moored."), "{reason}");
}
