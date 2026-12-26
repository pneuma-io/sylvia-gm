//! What a control checks before it is offered (`player_controls.preflight`), on a small made-up
//! ruleset: a boat in a harbour, moored or fogbound by the state of the tide, with a dredger in the
//! channel until its work is done. The check runs on its own copy of the campaign, so it may bring
//! the boat's conditions up to date there, and take the dredger away.

use serde_json::{json, Value as Json};
use std::collections::BTreeSet;
use sylvia_app::package_mechanic::{
    materialize_package_mechanic, materialize_player_action_checker, materialize_player_action_previewer,
    Seen,
};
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
  sail_out:
    parameters:
      - {name: boat, type: string, resolve: entity, kind: boat}
    metadata:
      player_controls:
        preflight: [look_at_the_way_out]
        preflight_path: {scene: state.chart, route: _way, cost: _fuel}
    effects:
      - call: look_at_the_way_out
        params: {boat: '{_boat_id}'}
        export_context: {_way: _way, _fuel: _fuel}
      - set: {field: _berth, value: '_way.points[1]'}
      - spatial_mutation:
          scene: state.chart
          map_id: '{state.chart.map.id}'
          expected_revision: '{state.chart.map.revision}'
          target: {kind: entity, id: '{_boat_id}'}
          patch: {position: '{_berth}'}
        store_as: _sailed
      - decrement: {field: state.fuel, amount: _fuel}
  look_at_the_way_out:
    parameters:
      - {name: boat, type: string, resolve: entity, kind: boat}
    effects:
      - call: end_the_dredging
        condition: state.tide >= state.dredged_until and state.dredgers > 0
      - set: {field: _way, value: {found: true, truncated: false, points: [[0, 0, 0], [30, 0, 0]]}}
      - set: {field: _fuel, value: 30 + 20 * state.dredgers}
  end_the_dredging:
    effects:
      - decrement: {field: state.dredgers, amount: 1}
      - spatial_mutation:
          scene: state.chart
          map_id: '{state.chart.map.id}'
          expected_revision: '{state.chart.map.revision}'
          target: {kind: entity, id: dredger}
          patch: {active: false}
        store_as: _towed_away
";

/// The declaration of `name`, a tool for the boat.
fn for_the_boat(name: &str) -> ToolDeclaration {
    ToolDeclaration {
        name: name.into(),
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
    let checker =
        materialize_player_action_checker(NAMESPACE, &for_the_boat("cast_off"), RUNTIME.as_bytes()).unwrap();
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
    let mechanic = materialize_package_mechanic(
        NAMESPACE,
        "1.0.0",
        &"a".repeat(64),
        &for_the_boat("cast_off"),
        RUNTIME.as_bytes(),
    )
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

/// The channel: the tern lies at the quay, and the dredger works in the middle, where the player sees it
/// or, in fog, doesn't.
fn channel(tide: i64, seen: bool) -> JsonMap {
    let vessel = |id: &str, at: i64| {
        json!({"id": id, "map_id": "channel", "position": [at, 0, 0],
               "footprint": {"kind": "box", "half_extents": [1, 1]}, "height": 2, "facing": [1, 0],
               "active": true, "movement": "blocking", "visibility": "clear",
               "metadata": {"player": {"label": id, "kind": "vessel"}}})
    };
    let mut dredger = vessel("dredger", 15);
    if !seen {
        dredger["metadata"] = json!({});
    }
    let chart = json!({"format": 1,
        "map": {"id": "channel", "revision": 4, "bounds": {"min": [-10, -10, 0], "max": [40, 10, 10]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [-10, -10]},
                "layers": [{"id": "water", "min_elevation": 0, "max_elevation": 10}]},
        "entities": [vessel("tern", 0), dredger], "geometry": [], "zones": [], "terrain": []});
    let mut roots = harbour(tide);
    roots.insert(
        format!("{NAMESPACE}.state"),
        json!({"tide": tide, "fog_until": 5, "dredgers": 1, "dredged_until": 5, "fuel": 100, "chart": chart}),
    );
    roots
}

/// A dredger whose time is up still lies in the channel as saved. The look takes it away on its own
/// copy, so the preview shows the way and the price the player then gets, on the map they see. It is the
/// same when they don't see the dredger, and nothing in the preview tells them of it.
#[test]
fn a_preview_past_something_overdue_is_what_the_press_does() {
    for (tide, seen, fuel, dredgers) in [(5, true, 30, 0), (4, true, 50, 1), (5, false, 30, 0)] {
        let saved = channel(tide, seen);
        let sail = for_the_boat("sail_out");
        let previewer = materialize_player_action_previewer(NAMESPACE, &sail, RUNTIME.as_bytes()).unwrap();
        for _ in 0..10 {
            let preview = previewer.preview(&the_tern(), &saved, &JsonMap::new()).expect("a preview");
            assert_eq!(saved, channel(tide, seen), "the look saved nothing");
            assert_eq!(
                preview["map_preview"]["path"],
                json!({"found": true, "truncated": false, "points": [[0, 0, 0], [30, 0, 0]], "cost": fuel}),
                "tide {tide}"
            );
            assert_eq!(preview["map_preview"]["map_revision"], 4, "the map the player sees");
            let keys: Vec<&String> = preview.keys().collect();
            assert_eq!(keys, ["preview", "map_preview"], "nothing else of the look comes out");
            assert!(!json!(preview).to_string().contains("dredger"), "{preview:?}");
        }

        let mechanic =
            materialize_package_mechanic(NAMESPACE, "1.0.0", &"a".repeat(64), &sail, RUNTIME.as_bytes())
                .unwrap();
        let outcome = mechanic
            .execute(&MechanicContext {
                campaign_id: "campaign".into(),
                turn_id: "turn".into(),
                action_id: "action".into(),
                state: saved,
                parameters: the_tern(),
                participants: JsonMap::new(),
                choice_resolution: None,
            })
            .unwrap();
        let state = &outcome
            .mutations
            .iter()
            .find(|mutation| mutation.key == "state")
            .expect("the boat sailed")
            .value;
        assert_eq!(state["fuel"], 100 - fuel, "tide {tide}: the price shown is the price paid");
        let vessels = state["chart"]["entities"].as_array().unwrap();
        let tern = vessels.iter().find(|vessel| vessel["id"] == "tern").unwrap();
        assert_eq!(tern["position"], json!([30, 0, 0]), "tide {tide}");
        assert_eq!(state["dredgers"], dredgers, "tide {tide}");
    }
}
