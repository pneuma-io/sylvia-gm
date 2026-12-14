//! Bodies that only touch (#987). A creature whose move was cut short at a reach boundary is left
//! where the move's fraction puts it, which can sit a hair off the boundary. A later move that
//! ends touching it must not count as ending in its space.

use serde_json::{json, Value as Json};
use sylvia_engine::spatial::{
    admit_spatial_query, admit_spatial_scene, resolve_spatial_query, AdmittedSpatialScene,
};

/// Circle bodies of radius 2.5 ft on a 100 by 100 ft map with 5 ft cells.
fn scene(bodies: &[(&str, [f64; 3])]) -> AdmittedSpatialScene {
    let entities: Vec<Json> = bodies
        .iter()
        .map(|(id, position)| {
            json!({"id": id, "map_id": "field", "position": position,
                   "footprint": {"kind": "circle", "radius": 2.5}, "height": 5.5, "facing": [1, 0],
                   "active": true, "movement": "blocking", "visibility": "opaque", "metadata": {}})
        })
        .collect();
    admit_spatial_scene(&json!({
        "format": 1,
        "map": {"id": "field", "revision": 1, "bounds": {"min": [0, 0, 0], "max": [100, 100, 30]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 30}]},
        "geometry": [], "entities": entities, "zones": [], "terrain": []
    }))
    .expect("an admissible scene")
}

fn resolve(scene: &AdmittedSpatialScene, query: Json) -> Json {
    let query = admit_spatial_query(scene, &query).expect("an admissible query");
    Json::Object(resolve_spatial_query(scene, &query).expect("a resolved query"))
}

/// The mover's move to `destination` against the body `fixed`, as the creature-space check asks it.
fn overlap(scene: &AdmittedSpatialScene, fixed: &str, destination: [f64; 3]) -> Json {
    resolve(
        scene,
        json!({"kind": "circle_overlap", "map_id": "field", "moving_entity_id": "mover", "fixed_entity_id": fixed,
               "destination": destination, "moving_radius": 2.5, "fixed_radius": 2.5}),
    )
}

#[test]
fn a_move_ending_against_a_body_left_a_hair_short_of_its_square_does_not_end_inside_it() {
    // The positions in #987: the body is 4.99999999998932 ft from the move's end.
    let scene = scene(&[("mover", [17.5, 17.5, 0.0]), ("left_short", [27.49999999998932, 22.5, 0.0])]);
    let result = overlap(&scene, "left_short", [22.5, 22.5, 0.0]);
    assert_eq!((&result["hit"], &result["ends_inside"]), (&json!(false), &json!(false)), "{result}");
}

#[test]
fn a_move_ending_exactly_against_a_body_does_not_end_inside_it() {
    let scene = scene(&[("mover", [17.5, 17.5, 0.0]), ("beside", [22.5, 27.5, 0.0])]);
    let result = overlap(&scene, "beside", [22.5, 22.5, 0.0]);
    assert_eq!((&result["hit"], &result["ends_inside"]), (&json!(false), &json!(false)), "{result}");
}

#[test]
fn a_move_ending_a_tenth_of_a_foot_into_a_body_still_ends_inside_it() {
    let scene = scene(&[("mover", [17.5, 17.5, 0.0]), ("overlapped", [27.4, 22.5, 0.0])]);
    let result = overlap(&scene, "overlapped", [22.5, 22.5, 0.0]);
    assert_eq!((&result["hit"], &result["ends_inside"]), (&json!(true), &json!(true)), "{result}");
}

#[test]
fn a_move_cut_short_at_a_reach_boundary_stops_within_a_touch_of_it() {
    // A creature leaving a reactor's 5 ft reach along a long move, cut at the reach boundary the
    // way the SRD Lite opportunity check cuts it: the start plus the move times the exit fraction.
    let (start, destination, reactor) = ([13.0, 54.0, 0.0], [90.0, 54.0, 0.0], [10.0, 50.0, 0.0]);
    let scene = scene(&[("mover", start), ("reactor", reactor)]);
    let reach = resolve(
        &scene,
        json!({"kind": "body_proximity", "map_id": "field", "moving_entity_id": "mover",
               "fixed_entity_id": "reactor", "destination": destination, "radius": 5}),
    );
    let exit = reach["exit"].as_f64().expect("the move leaves the reach");
    let stop = [0, 1].map(|i| start[i] + (destination[i] - start[i]) * exit);
    // The boundary: centres 5 ft of reach plus both radii apart.
    let off = ((stop[0] - reactor[0]).hypot(stop[1] - reactor[1]) - 10.0).abs();
    println!("stopped at {stop:?}, {off:e} ft off the reach boundary");
    assert!(off < 1e-9, "the stop is {off:e} ft off the boundary");

    // A second creature ending its move against the stopped one, its centre 5 ft from where the
    // boundary really is along the line of the move, on either side, is not inside it.
    let boundary_x = reactor[0] + 84f64.sqrt();
    for side in [-5.0, 5.0] {
        let x = boundary_x + side;
        let scene = self::scene(&[("mover", [x, 30.0, 0.0]), ("stopped", [stop[0], stop[1], 0.0])]);
        let result = overlap(&scene, "stopped", [x, 54.0, 0.0]);
        assert_eq!(result["ends_inside"], json!(false), "ending at x {x}: {result}");
    }
}
