//! A tool's `play_effect` step records a typed, player-safe effect event on the spatial bridge:
//! positions read from the snapshot, hidden targets dropped, a miss given its end point beside the
//! target, the area admitted as the spatial engine admits it, and params read only from the
//! published result.

use serde_json::{json, Value as Json};
use std::collections::HashMap;
use sylvia_engine::exec::context::NestedMode;
use sylvia_engine::exec::effect_events::{
    AreaFacts, EffectArea, MoveAnchor, Outcome, ParamValue, SegmentAnchor,
};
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

/// A box of solid geometry; the player knows it when `visible`.
fn wall(id: &str, min: [f64; 3], max: [f64; 3], visible: bool) -> Json {
    let metadata = if visible { json!({"player": {"label": id, "kind": "wall"}}) } else { json!({}) };
    json!({
        "id": id, "map_id": "arena", "volume": {"kind": "box", "min": min, "max": max}, "active": true,
        "movement": "blocking", "visibility": "opaque", "metadata": metadata,
        "destroyed": {"active": false, "movement": "passable", "visibility": "clear"},
    })
}

fn scene() -> Json {
    let mut entities = vec![
        unit("caster", [2.0, 10.0, 0.0], true),
        unit("guard", [20.0, 10.0, 0.0], true),
        unit("lurker", [30.0, 4.0, 0.0], false),
    ];
    // A crowd along the south edge, west of the wall, for the target limit.
    entities.extend(
        (0..70).map(|i| {
            unit(&format!("crowd{i}"), [0.5 + f64::from(i % 23), 0.5 + f64::from(i / 23), 0.0], true)
        }),
    );
    json!({
        "format": 1,
        "map": {
            "id": "arena", "revision": 0, "bounds": {"min": [0, 0, 0], "max": [40, 20, 10]},
            "grid": {"cell_size": 1, "unit": "m", "origin": [0, 0]},
            "layers": [{"id": "floor", "min_elevation": 0, "max_elevation": 10}],
        },
        "geometry": [
            // East of the guard, a wall the player knows; north of it, one they don't.
            wall("east_wall", [24.0, 0.0, 0.0], [25.0, 20.0, 3.0], true),
            wall("secret_wall", [10.0, 15.0, 0.0], [30.0, 16.0, 3.0], false),
        ],
        "entities": entities,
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
        pre_conditions: Value::None,
        effects: Value::from_json(&effects),
        range: Value::None,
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
    let shape = EffectArea::Sphere { center: [20.0, 10.0, 0.0], radius: 6.0 };
    assert_eq!(event.area, Some(AreaFacts { shape, bands: Vec::new(), reach: None }));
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

fn one_event(body: Json) -> sylvia_engine::exec::effect_events::EffectEvent {
    let bridge = run(body.clone());
    let presentation = bridge.spatial().effect_presentation(&json!({})).expect("a presentation");
    assert!(!presentation.unavailable, "{body}");
    presentation.events.into_iter().next().expect("one event")
}

#[test]
fn a_clipped_area_stops_at_walls_the_player_knows() {
    let event = one_event(json!({
        "recipe": "blast", "scene": "state.scene", "snapshot": "{_snap}",
        "area": {"kind": "sphere", "center": [20, 10, 0], "radius": 8, "bands": [6, 2]},
        "area_clip": "line_of_effect",
    }));
    let area = event.area.expect("an area");
    assert_eq!(area.bands, vec![2.0, 6.0], "bands in ascending order");
    let reach = area.reach.expect("a reach");
    assert_eq!(reach.len(), 64);
    // Eastward the known wall's west face stops the blast; westward it reaches its radius.
    assert_eq!(reach[0], [24.0, 10.0]);
    assert_eq!(reach[32], [12.0, 10.0]);
    // Northward the wall the player doesn't know is not drawn: the reach goes through it.
    assert_eq!(reach[16], [20.0, 18.0]);
    let saved = serde_json::to_value(&area.shape).unwrap();
    assert_eq!(saved["kind"], "sphere");
}

#[test]
fn a_cone_reaches_from_its_apex() {
    let event = one_event(json!({
        "recipe": "cone", "scene": "state.scene", "snapshot": "{_snap}",
        "area": {"kind": "cone", "apex": [20, 10, 0], "direction": [1, 0, 0], "length": 8, "radius": 4},
        "area_clip": "line_of_effect",
    }));
    let reach = event.area.and_then(|area| area.reach).expect("a reach");
    assert_eq!(reach[0], [20.0, 10.0], "the polygon starts at the apex");
    assert!(reach[1..].iter().all(|point| point[0] <= 24.0 + 1e-9), "{reach:?}");
}

#[test]
fn cells_segments_moves_aim_points_and_degrees_are_recorded() {
    let event = one_event(json!({
        "recipe": "guarded", "scene": "state.scene", "snapshot": "{_snap}",
        "source": "caster",
        "targets": [{"id": "guard", "outcome": "critical", "intensity": 3}],
        "point": [21, 11, 0],
        "aim_point": [20, 10, 0],
        "area": {"kind": "cells", "cells": [[3, 4], [2, 5], [3, 4], [2, 4]]},
        "segment": "east_wall",
        "moves": [{"id": "guard", "from": [18, 10, 0]}, {"id": "lurker", "from": [29, 4, 0]}],
    }));
    let target = &event.targets[0];
    assert_eq!((target.outcome, target.intensity), (Outcome::Critical, Some(3)));
    assert_eq!(event.aim_point, Some([20.0, 10.0, 0.0]));
    let area = event.area.clone().expect("an area");
    assert_eq!(
        area.shape,
        EffectArea::Cells { origin: [0.0, 0.0], cell_size: 1.0, cells: vec![[2, 4], [3, 4], [2, 5]] }
    );
    assert_eq!(
        event.segment,
        Some(SegmentAnchor { id: "east_wall".into(), from: [24.5, 0.0, 0.0], to: [24.5, 20.0, 0.0] }),
    );
    // The hidden lurker's move is left out.
    assert_eq!(
        event.moves,
        vec![MoveAnchor { id: "guard".into(), from: [18.0, 10.0, 0.0], to: [20.0, 10.0, 0.0] }],
    );
    let saved = serde_json::to_value(&event).unwrap();
    assert_eq!(saved["area"]["kind"], "cells");
    assert_eq!(saved["targets"][0]["outcome"], "critical");
    let read: sylvia_engine::exec::effect_events::EffectEvent = serde_json::from_value(saved).unwrap();
    assert_eq!(read, event, "a saved event reads back the same");
}

#[test]
fn an_event_without_the_added_fields_saves_as_before() {
    let event = one_event(json!({
        "recipe": "fire_bolt", "scene": "state.scene", "snapshot": "{_snap}", "targets": ["guard"],
    }));
    let saved = serde_json::to_value(&event).unwrap();
    let keys: Vec<&str> = saved.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        ["recipe", "map_id", "delay_ms", "source", "targets", "point", "area", "path", "params"]
    );
    assert_eq!(saved["targets"][0].as_object().unwrap().len(), 4);
}

#[test]
fn added_fields_that_cannot_be_shown_mark_effects_unavailable() {
    let base = |extra: Json| {
        let mut body =
            json!({"recipe": "x", "scene": "state.scene", "snapshot": "{_snap}", "targets": ["guard"]});
        body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        body
    };
    for body in [
        base(json!({"targets": [{"id": "guard", "intensity": 5}]})),
        base(json!({"aim_point": [99, 0, 0]})),
        base(json!({"area": {"kind": "cells", "cells": [[40, 0]]}})),
        base(json!({"area": {"kind": "cells", "cells": []}})),
        base(json!({"area": {"kind": "cells", "cells": [[1, 1]]}, "area_clip": "line_of_effect"})),
        base(json!({"area": {"kind": "sphere", "center": [20, 10, 0], "radius": 6, "bands": [6]}})),
        base(json!({"area": {"kind": "sphere", "center": [20, 10, 0], "radius": 6, "bands": [2, 2]}})),
        base(
            json!({"area": {"kind": "box", "min": [1, 1, 0], "max": [3, 3, 1]}, "area_clip": "line_of_effect"}),
        ),
        base(json!({"area_clip": "line_of_effect"})),
        base(json!({"area_clip": "sight"})),
        base(json!({"segment": "nowhere"})),
        base(json!({"moves": [{"id": "guard", "from": [99, 0, 0]}]})),
        base(json!({"moves": [{"id": "nobody", "from": [1, 1, 0]}]})),
    ] {
        let bridge = run(body.clone());
        let presentation = bridge.spatial().effect_presentation(&json!({})).expect("a presentation");
        assert!(presentation.unavailable && presentation.events.is_empty(), "{body}");
    }
}

/// What a step about only hidden things leaves on the action: nothing, exactly as no step.
#[test]
fn a_step_about_only_hidden_things_leaves_nothing() {
    for body in [
        json!({"recipe": "fire_bolt", "scene": "state.scene", "snapshot": "{_snap}", "targets": ["lurker"]}),
        json!({"recipe": "fire_bolt", "scene": "state.scene", "snapshot": "{_snap}", "source": "lurker"}),
        json!({"recipe": "breach", "scene": "state.scene", "snapshot": "{_snap}", "segment": "secret_wall"}),
        json!({"recipe": "shove", "scene": "state.scene", "snapshot": "{_snap}",
               "moves": [{"id": "lurker", "from": [29, 4, 0]}]}),
        // A path the player can't follow: the shooter is hidden.
        json!({"recipe": "rifle_round", "scene": "state.scene", "snapshot": "{_snap}", "source": "lurker",
               "path": {"origin": [30, 4, 1.4], "target": "guard", "destination": [20, 10, 1.2],
                        "contacts": [], "miss": false}}),
    ] {
        let bridge = run(body.clone());
        assert_eq!(bridge.spatial().effect_presentation(&json!({})), None, "{body}");
    }
}

#[test]
fn hidden_parts_are_left_out_of_a_visible_event() {
    let event = one_event(json!({
        "recipe": "x", "scene": "state.scene", "snapshot": "{_snap}", "targets": ["guard"],
        "segment": "secret_wall", "source": "caster",
        "path": {
            "origin": [2.5, 10, 1.4], "target": "guard", "destination": [20, 10, 1.2],
            "contacts": [{"kind": "geometry", "id": "secret_wall", "point": [12, 15, 1], "cue": "cover"}],
            "miss": false,
        },
    }));
    assert!(event.segment.is_none() && event.path.is_none(), "{event:?}");
    assert_eq!(event.targets.len(), 1);
}

#[test]
fn an_event_keeps_the_first_sixty_four_targets() {
    let mut targets = vec![json!("lurker"), json!("guard"), json!("guard")];
    targets.extend((0..70).map(|i| json!(format!("crowd{i}"))));
    let event = one_event(json!({
        "recipe": "x", "scene": "state.scene", "snapshot": "{_snap}", "targets": targets,
    }));
    let ids: Vec<&str> = event.targets.iter().map(|target| target.id.as_str()).collect();
    assert_eq!(ids.len(), 64);
    // Hidden and repeated targets never count toward the limit.
    assert_eq!((ids[0], ids[1], ids[63]), ("guard", "crowd0", "crowd62"));
}

#[test]
fn a_literal_recipe_that_is_not_a_name_is_a_finding() {
    use sylvia_base::yaml::Data;
    let step = |recipe: &str| {
        let text = format!(
            "- play_effect: {{recipe: '{recipe}', scene: state.scene, snapshot: '{{_snap}}', targets: [guard]}}"
        );
        let loaded = sylvia_base::yaml::load(&text, sylvia_base::yaml::Options::default()).expect("yaml");
        let Ok(Some(Data::List(effects))) = loaded.to_data() else { panic!("a list") };
        sylvia_engine::ruleset::validate_effects("cast", &effects).expect("validates")
    };
    assert_eq!(step("fire_bolt"), Vec::<String>::new());
    assert_eq!(step("{_spell_id}"), Vec::<String>::new(), "a template is checked when it runs");
    let findings = step("Fire Bolt");
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(findings[0].contains("play_effect recipe 'Fire Bolt' is not a recipe name"), "{findings:?}");
}
