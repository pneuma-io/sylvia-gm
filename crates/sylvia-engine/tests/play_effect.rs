//! A tool's `play_effect` step records a typed, player-safe effect event on the spatial bridge:
//! positions read from the snapshot, hidden targets dropped, a miss given its end point beside the
//! target, the area admitted as the spatial engine admits it, and params read only from the
//! published result.

use serde_json::{json, Value as Json};
use std::collections::HashMap;
use sylvia_engine::exec::context::NestedMode;
use sylvia_engine::exec::effect_events::{EffectArea, Outcome, ParamValue};
use sylvia_engine::exec::{execute_tool, Combat, ExecTool, MemoryStateBridge, ToolHost};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::Dice;

const NAMESPACE: &str = "effects-test";

struct Host {
    tools: HashMap<String, ExecTool>,
    nothing: Value,
}

impl ToolHost for Host {
    fn tool(&self, name: &str) -> Option<&ExecTool> {
        self.tools.get(name)
    }
    fn ruleset_config(&self) -> &Value {
        &self.nothing
    }
    fn definitions(&self) -> &Value {
        &self.nothing
    }
}

fn unit(id: &str, position: [f64; 3], visible: bool) -> Json {
    let metadata = if visible {
        json!({"participant_ref": id, "player": {"label": id, "kind": "unit"}})
    } else {
        json!({"participant_ref": id})
    };
    json!({
        "id": id, "map_id": "arena", "position": position,
        "footprint": {"kind": "box", "half_extents": [0.4, 0.4]}, "height": 1.8, "facing": [1, 0],
        "active": true, "movement": "blocking", "visibility": "opaque", "metadata": metadata,
    })
}

fn scene() -> Json {
    json!({
        "format": 1,
        "map": {
            "id": "arena", "revision": 0, "bounds": {"min": [0, 0, 0], "max": [40, 20, 10]},
            "grid": {"cell_size": 1, "unit": "m", "origin": [0, 0]},
            "layers": [{"id": "floor", "min_elevation": 0, "max_elevation": 10}],
        },
        "geometry": [],
        "entities": [
            unit("caster", [2.0, 10.0, 0.0], true),
            unit("guard", [20.0, 10.0, 0.0], true),
            unit("lurker", [30.0, 4.0, 0.0], false),
        ],
        "zones": [],
        "terrain": [],
    })
}

fn bridge() -> MemoryStateBridge {
    let values = json!({ format!("{NAMESPACE}.state"): {"scene": scene()} });
    let Value::Dict(values) = Value::from_json(&values) else { unreachable!("an object") };
    MemoryStateBridge::new(NAMESPACE, &values, None).expect("a bridge over the scene")
}

/// Runs one tool whose last step is `play_effect` with `body`, and answers the bridge after it.
fn run(body: Json) -> MemoryStateBridge {
    let effects = json!([
        {"spatial_query": {"operation": "snapshot", "scene": "state.scene"}, "store_as": "_snap"},
        {"play_effect": body},
    ]);
    let tool = ExecTool {
        name: "cast".into(),
        parameters: Vec::new(),
        works_out: Vec::new(),
        pre_conditions: Value::None,
        effects: Value::from_json(&effects),
        range: Value::None,
        spends: None,
        refuses_failed_values: false,
    };
    let host = Host { tools: HashMap::from([("cast".to_owned(), tool)]), nothing: Value::None };
    let mut bridge = bridge();
    let result = execute_tool(
        "cast",
        &Dict::new(),
        &host,
        Some(&mut bridge),
        Combat::Own(Default::default()),
        None,
        &mut Dice::new(),
        None,
        None,
        NestedMode::Package,
    )
    .expect("the tool runs");
    assert!(result.success, "{:?}", result.error);
    bridge
}

#[test]
fn an_effect_records_visible_anchors_an_admitted_area_and_published_params() {
    let bridge = run(json!({
        "recipe": "fire_bolt",
        "scene": "state.scene",
        "snapshot": "{_snap}",
        "source": "caster",
        "targets": [{"id": "guard", "outcome": "miss"}, {"id": "lurker", "outcome": "hit"}],
        "point": [20, 10, 0],
        "area": {"kind": "sphere", "center": [20, 10, 0], "radius": 6},
        "params": {"damage_type": "damage_type", "secret": "_roll"},
        "delay_ms": 120,
    }));
    let published = json!({"damage_type": "fire", "unrelated": 3});
    let presentation = bridge.spatial().effect_presentation(&published).expect("one event");
    assert!(!presentation.unavailable);
    let [event] = presentation.events.as_slice() else { panic!("one event: {presentation:?}") };
    assert_eq!(event.recipe, "fire_bolt");
    assert_eq!(event.map_id, "arena");
    assert_eq!(event.delay_ms, 120);
    let source = event.source.as_ref().expect("the caster is visible");
    assert_eq!((source.id.as_str(), source.point), ("caster", [2.0, 10.0, 0.0]));
    // The hidden lurker is left out; the visible guard keeps its outcome.
    let [guard] = event.targets.as_slice() else { panic!("one visible target: {:?}", event.targets) };
    assert_eq!((guard.id.as_str(), guard.point, guard.outcome), ("guard", [20.0, 10.0, 0.0], Outcome::Miss));
    // A miss ends beside the target, past it and off its line.
    let miss = guard.miss_point.expect("a near-miss end point");
    assert!(miss[0] > 20.0 && (miss[1] - 10.0).abs() > 0.4, "{miss:?}");
    assert_eq!(event.area, Some(EffectArea::Sphere { center: [20.0, 10.0, 0.0], radius: 6.0 }));
    // Only the published field is read; the roll context was never published.
    assert_eq!(event.params.len(), 1);
    assert_eq!(event.params["damage_type"], ParamValue::Text("fire".into()));
    let saved = serde_json::to_value(&presentation).unwrap();
    assert_eq!(saved["version"], 1);
    assert_eq!(saved["events"][0]["area"]["kind"], "sphere");
    assert_eq!(saved["events"][0]["targets"][0]["outcome"], "miss");
}

#[test]
fn a_hidden_source_leaves_only_the_arrival() {
    let bridge = run(json!({
        "recipe": "fire_bolt", "scene": "state.scene", "snapshot": "{_snap}",
        "source": "lurker", "targets": ["guard"],
    }));
    let presentation = bridge.spatial().effect_presentation(&json!({})).expect("one event");
    let event = &presentation.events[0];
    assert!(event.source.is_none());
    assert_eq!(event.targets[0].outcome, Outcome::Hit);
    assert!(event.targets[0].miss_point.is_none());
}

#[test]
fn an_effect_that_cannot_be_shown_marks_effects_unavailable() {
    for body in [
        // An unknown entity.
        json!({"recipe": "fire_bolt", "scene": "state.scene", "snapshot": "{_snap}", "targets": ["nobody"]}),
        // A point off the map.
        json!({"recipe": "fire_bolt", "scene": "state.scene", "snapshot": "{_snap}", "point": [99, 0, 0]}),
        // An area the spatial engine refuses.
        json!({"recipe": "fire_bolt", "scene": "state.scene", "snapshot": "{_snap}",
               "area": {"kind": "sphere", "center": [20, 10, 0], "radius": -1}}),
        // A recipe name that is not a name.
        json!({"recipe": "Fire Bolt", "scene": "state.scene", "snapshot": "{_snap}", "targets": ["guard"]}),
        // Nothing to anchor: only hidden things.
        json!({"recipe": "fire_bolt", "scene": "state.scene", "snapshot": "{_snap}", "targets": ["lurker"]}),
        // An unknown field.
        json!({"recipe": "fire_bolt", "scene": "state.scene", "snapshot": "{_snap}", "targets": ["guard"],
               "colour": "#FF0000"}),
    ] {
        let bridge = run(body.clone());
        let presentation = bridge.spatial().effect_presentation(&json!({})).expect("a presentation");
        assert!(presentation.unavailable && presentation.events.is_empty(), "{body}");
    }
}

#[test]
fn a_path_is_admitted_as_a_shot_is() {
    let bridge = run(json!({
        "recipe": "rifle_round", "scene": "state.scene", "snapshot": "{_snap}", "source": "caster",
        "path": {
            "origin": [2.5, 10, 1.4], "target": "guard", "destination": [20, 10, 1.2],
            "contacts": [{"kind": "entity", "id": "guard", "point": [19.6, 10, 1.2], "cue": "character"}],
            "miss": false,
        },
    }));
    let presentation = bridge.spatial().effect_presentation(&json!({})).expect("one event");
    let path = presentation.events[0].path.as_ref().expect("a path");
    assert_eq!(path.origin, [2.5, 10.0, 1.4]);
    assert_eq!(path.destination, [19.6, 10.0, 1.2], "a hit ends at its last contact");
    assert_eq!(path.contacts.len(), 1);
}
