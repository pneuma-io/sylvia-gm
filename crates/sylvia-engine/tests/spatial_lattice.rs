//! Placement on a lattice: the nearest free place among points a fixed step apart, or the kind
//! of thing that keeps the mover from it.

use serde_json::{json, Value as Json};
use sylvia_engine::spatial::{
    admit_spatial_query, admit_spatial_result, admit_spatial_scene, resolve_spatial_query,
    AdmittedSpatialScene,
};

/// A 100 by 100 map, 20 high, with bodies 0.8 wide and 6 high at `bodies`: boxes, or
/// round ones for an id that begins with `round`.
fn scene(bodies: &[(&str, [f64; 3])], geometry: &[Json]) -> AdmittedSpatialScene {
    let entities: Vec<Json> = bodies
        .iter()
        .map(|(id, position)| {
            let footprint = match id.starts_with("round") {
                true => json!({"kind": "circle", "radius": 0.4}),
                false => json!({"kind": "box", "half_extents": [0.4, 0.4]}),
            };
            json!({"id": id, "map_id": "field", "position": position,
                   "footprint": footprint, "height": 6, "facing": [1, 0],
                   "active": true, "movement": "blocking", "visibility": "opaque", "metadata": {}})
        })
        .collect();
    admit_spatial_scene(&json!({
        "format": 1,
        "map": {"id": "field", "revision": 1, "bounds": {"min": [0, 0, -20], "max": [100, 100, 20]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "ground", "min_elevation": -20, "max_elevation": 20}]},
        "geometry": geometry, "entities": entities, "zones": [], "terrain": []
    }))
    .expect("an admissible scene")
}

fn solid(id: &str, min: [f64; 3], max: [f64; 3]) -> Json {
    json!({"id": id, "map_id": "field", "volume": {"kind": "box", "min": min, "max": max},
           "active": true, "movement": "blocking", "occupies_cells": false, "visibility": "opaque",
           "metadata": {"ground": "yes"}})
}

/// The lattice of a space `width` wide on 5 by 5 squares: it always fills whole squares.
fn lattice(width: f64, taken: &[(&str, f64)]) -> Json {
    let taken: Vec<Json> = taken.iter().map(|(id, width)| json!({"entity_id": id, "width": width})).collect();
    let offset = width / 2.0 % 5.0;
    json!({"step": 5, "offset": [offset, offset], "width": width, "reach": 10, "taken": taken})
}

fn ask(scene: &AdmittedSpatialScene, origin: [f64; 3], lattice: Json) -> Json {
    ask_for("mover", scene, origin, lattice, &[])
}

fn ask_for(
    mover: &str,
    scene: &AdmittedSpatialScene,
    origin: [f64; 3],
    lattice: Json,
    left_out: &[&str],
) -> Json {
    let query = json!({"kind": "placement", "map_id": "field", "moving_entity_id": mover, "origin": origin,
        "exclude_entity_ids": left_out, "max_candidates": 100, "lattice": lattice,
        "metadata_filter": {"key": "", "value": "", "missing_matches": true}});
    let query = admit_spatial_query(scene, &query).expect("an admissible query");
    let result = Json::Object(resolve_spatial_query(scene, &query).expect("a resolved query"));
    assert_eq!(result, Json::Object(resolve_spatial_query(scene, &query).unwrap()), "the same every time");
    let admitted = admit_spatial_result(scene, &result).expect("an admissible result");
    assert_eq!(Json::Object(admitted.as_payload()), result);
    result
}

fn place(result: &Json) -> [f64; 3] {
    assert_eq!((&result["found"], &result["blocked_by"]), (&json!(true), &Json::Null), "{result}");
    [0, 1, 2].map(|i| result["position"][i].as_f64().unwrap())
}

fn why(result: &Json) -> &str {
    assert_eq!((&result["found"], &result["reason"]), (&json!(false), &json!("no_placement")), "{result}");
    result["blocked_by"].as_str().expect("a reason")
}

const MOVER: (&str, [f64; 3]) = ("mover", [90.0, 90.0, 0.0]);

#[test]
fn a_space_ends_where_it_fills_whole_squares_and_round_numbers_all_go_the_same_way() {
    let scene = scene(&[MOVER], &[]);
    for (width, origin, expected) in [
        (5.0, [50.0, 50.0, 0.0], [52.5, 52.5, 0.0]),
        (5.0, [30.0, 50.0, 0.0], [32.5, 52.5, 0.0]),
        (5.0, [51.0, 48.0, 0.0], [52.5, 47.5, 0.0]),
        (5.0, [52.5, 47.5, 3.0], [52.5, 47.5, 3.0]),
        (10.0, [50.0, 50.0, 0.0], [50.0, 50.0, 0.0]),
        (10.0, [52.5, 52.5, 0.0], [55.0, 55.0, 0.0]),
        (15.0, [50.0, 50.0, 0.0], [52.5, 52.5, 0.0]),
        (20.0, [51.0, 49.0, 0.0], [50.0, 50.0, 0.0]),
    ] {
        assert_eq!(place(&ask(&scene, origin, lattice(width, &[]))), expected, "{width} at {origin:?}");
    }
    // Four small spaces share a square.
    let mut quarter = lattice(5.0, &[]);
    for (key, value) in [("step", json!(2.5)), ("offset", json!([1.25, 1.25])), ("width", json!(2.5))] {
        quarter[key] = value;
    }
    assert_eq!(place(&ask(&scene, [51.0, 53.0, 0.0], quarter)), [51.25, 53.75, 0.0]);
}

#[test]
fn a_tie_goes_towards_the_point_named() {
    let scene = scene(&[MOVER], &[]);
    let mut back = lattice(5.0, &[]);
    back["toward"] = json!([20, 80]);
    assert_eq!(place(&ask(&scene, [50.0, 50.0, 0.0], back)), [47.5, 52.5, 0.0]);
}

#[test]
fn a_taken_space_is_passed_over_and_touching_it_is_free() {
    // The body beside is drawn 0.8 wide; its space is 5, and in the second case 10.
    let scene = scene(&[MOVER, ("beside", [52.5, 52.5, 0.0])], &[]);
    let small = place(&ask(&scene, [50.0, 50.0, 0.0], lattice(5.0, &[("beside", 5.0)])));
    assert_eq!(small, [52.5, 47.5, 0.0]);
    let large = scene_with_large();
    let next = place(&ask(&large, [55.0, 52.5, 0.0], lattice(5.0, &[("beside", 10.0)])));
    assert_eq!(next, [57.5, 52.5, 0.0]);
    // High above it nothing is taken.
    assert_eq!(place(&ask(&scene, [50.0, 50.0, 8.0], lattice(5.0, &[("beside", 5.0)]))), [52.5, 52.5, 8.0]);
}

fn scene_with_large() -> AdmittedSpatialScene {
    scene(&[MOVER, ("beside", [50.0, 50.0, 0.0])], &[])
}

#[test]
fn a_place_is_never_across_a_wall_and_the_reason_is_named() {
    // A wall along x = 50, and the point right against its western face.
    let wall = solid("wall", [50.0, 0.0, 0.0], [51.0, 100.0, 10.0]);
    let walled = scene(&[MOVER, ("beside", [47.5, 47.5, 0.0])], &[wall]);
    let near = ask(&walled, [50.0, 48.0, 0.0], lattice(5.0, &[("beside", 5.0)]));
    assert_eq!(place(&near), [47.5, 52.5, 0.0]);
    let mut short = lattice(5.0, &[]);
    short["reach"] = json!(2.5);
    assert_eq!(why(&ask(&walled, [50.5, 48.0, 0.0], short.clone())), "origin");
    short["taken"] = json!([{"entity_id": "beside", "width": 5}]);
    assert_eq!(why(&ask(&walled, [47.5, 47.5, 0.0], short.clone())), "entity");
    // Two walls leave a lane narrower than the body.
    let lane = scene(
        &[MOVER],
        &[
            solid("west", [40.0, 0.0, 0.0], [47.4, 100.0, 10.0]),
            solid("east", [47.6, 0.0, 0.0], [60.0, 100.0, 10.0]),
        ],
    );
    short["taken"] = json!([]);
    assert_eq!(why(&ask(&lane, [47.5, 47.5, 0.0], short)), "geometry");
}

#[test]
fn the_whole_space_stays_on_the_map() {
    let scene = scene(&[MOVER], &[]);
    assert_eq!(place(&ask(&scene, [0.0, 0.0, 0.0], lattice(20.0, &[]))), [10.0, 10.0, 0.0]);
    let mut near = lattice(20.0, &[]);
    near["reach"] = json!(5);
    assert_eq!(why(&ask(&scene, [1.0, 50.0, 0.0], near)), "bounds");
    assert_eq!(why(&ask(&scene, [-3.0, 50.0, 0.0], lattice(5.0, &[]))), "bounds");
    assert_eq!(why(&ask(&scene, [50.0, 50.0, 18.0], lattice(5.0, &[]))), "bounds");
}

#[test]
fn a_point_on_a_surface_keeps_its_place_on_that_level() {
    // A ledge that ends at x = 51, with the floor far below, and a point near its end.
    let ledge = scene(
        &[MOVER],
        &[
            solid("ledge", [0.0, 0.0, -1.0], [51.0, 100.0, 0.0]),
            solid("floor", [0.0, 0.0, -20.0], [100.0, 100.0, -15.0]),
        ],
    );
    let origin = [50.5, 50.5, 0.0];
    assert_eq!(place(&ask(&ledge, origin, lattice(5.0, &[]))), [52.5, 52.5, 0.0], "any place will do");
    let mut level = lattice(5.0, &[]);
    level["surface"] = json!({"key": "ground", "value": "yes", "missing_matches": false});
    assert_eq!(place(&ask(&ledge, origin, level.clone())), [47.5, 52.5, 0.0]);
    // With nothing under the point itself, a place needs nothing under it either.
    assert_eq!(place(&ask(&ledge, [60.0, 50.5, 0.0], level.clone())), [62.5, 52.5, 0.0]);
    level["reach"] = json!(2.4);
    assert_eq!(why(&ask(&ledge, [50.5, 52.5, 0.0], level)), "surface");
}

#[test]
fn fifteen_bodies_on_one_point_each_get_a_place_of_their_own_in_120_looks() {
    let ids: Vec<String> = (0..15).map(|index| format!("body-{index:02}")).collect();
    let point = [50.0, 50.0, 0.0];
    let mut places: Vec<[f64; 3]> = Vec::new();
    let mut looks = 0;
    for (index, id) in ids.iter().enumerate() {
        // Those not placed yet all stand on the point, and are left out.
        let at = |other: usize| places.get(other).copied().unwrap_or(point);
        let bodies: Vec<(&str, [f64; 3])> =
            ids.iter().enumerate().map(|(other, id)| (id.as_str(), at(other))).collect();
        let taken: Vec<(&str, f64)> = ids[..index].iter().map(|id| (id.as_str(), 5.0)).collect();
        let waiting: Vec<&str> = ids[index + 1..].iter().map(String::as_str).collect();
        let result = ask_for(id, &scene(&bodies, &[]), point, lattice(5.0, &taken), &waiting);
        let found = place(&result);
        assert!(!places.contains(&found), "{id} has a square of its own");
        looks += result["examined"].as_u64().unwrap();
        places.push(found);
    }
    // The nth body passes over the n - 1 places already taken.
    assert_eq!(looks, 120);
}

#[test]
fn a_place_is_as_high_as_asked_and_leaves_out_the_geometry_named() {
    // A beam 8 above the square nearest the point: room for the body, not for one 10 high.
    let beam = solid("beam", [50.0, 50.0, 8.0], [55.0, 55.0, 9.0]);
    let wall = solid("wall", [45.0, 45.0, 0.0], [55.0, 50.0, 10.0]);
    let scene = scene(&[MOVER], &[beam, wall]);
    let origin = [52.0, 51.0, 0.0];
    let mut query = lattice(5.0, &[]);
    assert_eq!(place(&ask(&scene, origin, query.clone())), [52.5, 52.5, 0.0]);
    query["height"] = json!(10);
    assert_eq!(place(&ask(&scene, origin, query.clone())), [47.5, 52.5, 0.0]);
    query["without_geometry"] = json!(["beam"]);
    assert_eq!(place(&ask(&scene, origin, query.clone())), [52.5, 52.5, 0.0]);
    // A point inside a wall that is left out is as good as any other.
    let inside = [52.0, 48.0, 0.0];
    assert_eq!(why(&ask(&scene, inside, query.clone())), "origin");
    query["without_geometry"] = json!(["beam", "wall"]);
    assert_eq!(place(&ask(&scene, inside, query)), [52.5, 47.5, 0.0]);
}

#[test]
fn round_bodies_and_pillars_are_measured_as_round() {
    let pillar = |id: &str, center: [f64; 3], radius: f64| {
        let mut pillar = solid(id, [0.0; 3], [1.0; 3]);
        pillar["volume"] = json!({"kind": "cylinder", "center": center, "radius": radius, "height": 10});
        pillar
    };
    let (far, near) = (pillar("far", [10.0, 10.0, 0.0], 3.0), pillar("near", [52.5, 52.5, 0.0], 2.0));
    // One far away changes nothing, and neither does a round body on the far side.
    let bodies = [MOVER, ("round", [20.0, 80.0, 0.0]), ("round-too", [52.5, 47.5, 0.0])];
    let clear = scene(&bodies, std::slice::from_ref(&far));
    let blocked = scene(&bodies, &[far, near]);
    let origin = [50.5, 50.5, 0.0];
    for mover in ["mover", "round"] {
        let ask = |scene| ask_for(mover, scene, origin, lattice(5.0, &[]), &[]);
        assert_eq!(place(&ask(&clear)), [52.5, 52.5, 0.0], "{mover}");
        // The pillar fills the nearest square and the round body the next.
        assert_eq!(place(&ask(&blocked)), [47.5, 52.5, 0.0], "{mover}");
    }
}

#[test]
fn the_search_is_bounded_and_a_malformed_lattice_is_refused() {
    let scene = scene(&[MOVER, ("beside", [52.5, 52.5, 0.0])], &[]);
    let mut wide = lattice(5.0, &[]);
    wide["reach"] = json!(1000);
    let result = ask(&scene, [50.0, 50.0, 0.0], wide);
    assert_eq!(
        (&result["supported"], &result["reason"], &result["examined"]),
        (&json!(false), &json!("candidate_limit"), &json!(0))
    );
    let refused = |change: &dyn Fn(&mut Json)| {
        let mut query = json!({"kind": "placement", "map_id": "field", "moving_entity_id": "mover",
            "origin": [50, 50, 0], "exclude_entity_ids": [], "max_candidates": 100,
            "metadata_filter": {"key": "", "value": "", "missing_matches": true},
            "lattice": lattice(5.0, &[("beside", 5.0)])});
        change(&mut query);
        admit_spatial_query(&scene, &query).is_err()
    };
    assert!(!refused(&|_| ()));
    assert!(refused(&|query| query["lattice"]["step"] = json!(0)));
    assert!(refused(&|query| query["lattice"]["width"] = json!(-5)));
    assert!(refused(&|query| query["lattice"]["reach"] = json!("far")));
    assert!(refused(&|query| query["lattice"]["extra"] = json!(1)));
    assert!(refused(&|query| query["lattice"]["height"] = json!(0)));
    assert!(refused(&|query| query["lattice"]["without_geometry"] = json!("wall")));
    assert!(refused(&|query| query["lattice"]["taken"] = json!([{"entity_id": "mover", "width": 5}])));
    assert!(refused(&|query| query["lattice"]["taken"] = json!([{"entity_id": "nobody", "width": 5}])));
    assert!(refused(&|query| {
        query["reference_face"] = json!({"target": {"kind": "entity", "id": "beside"}, "face": "east"});
    }));
}
