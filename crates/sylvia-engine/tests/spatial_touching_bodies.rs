//! Bodies that only touch. A creature whose move was cut short at a reach boundary is left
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
    // The positions from the issue: the body is 4.99999999998932 ft from the move's end.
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
fn an_overlap_under_the_touch_tolerance_only_touches_and_one_over_it_ends_inside() {
    // 1e-10 ft is the tolerance: half of it only touches; the 5e-10 overlap the recorded spatial
    // vectors test still counts.
    for (x, inside) in [(27.49999999995, false), (27.4999999995, true)] {
        let scene = scene(&[("mover", [17.5, 17.5, 0.0]), ("body", [x, 22.5, 0.0])]);
        let result = overlap(&scene, "body", [22.5, 22.5, 0.0]);
        assert_eq!(
            (&result["hit"], &result["ends_inside"]),
            (&json!(inside), &json!(inside)),
            "body at x {x}: {result}"
        );
    }
}

#[test]
fn the_longest_move_on_the_map_cut_at_a_reach_boundary_stops_within_the_touch_tolerance() {
    // A 130 ft diagonal move leaving a reach near its start, cut as SRD Lite cuts it. The 12-decimal
    // exit fraction puts the stop at most half a trillionth of the move's length off the boundary,
    // here 6.5e-11 ft at worst: inside the 1e-10 tolerance.
    let (start, destination, reactor) = ([4.0, 4.0, 0.0], [96.0, 96.0, 0.0], [4.0, 12.0, 0.0]);
    let scene = scene(&[("mover", start), ("reactor", reactor)]);
    let reach = resolve(
        &scene,
        json!({"kind": "body_proximity", "map_id": "field", "moving_entity_id": "mover",
               "fixed_entity_id": "reactor", "destination": destination, "radius": 5}),
    );
    let exit = reach["exit"].as_f64().expect("the move leaves the reach");
    let stop = [0, 1].map(|i| start[i] + (destination[i] - start[i]) * exit);
    // Where the boundary really is: s ft along the move, 10 ft (reach plus both radii) from the reactor.
    let unit = [std::f64::consts::FRAC_1_SQRT_2; 2];
    let along = (start[0] - reactor[0]) * unit[0] + (start[1] - reactor[1]) * unit[1];
    let gap2 = (start[0] - reactor[0]).powi(2) + (start[1] - reactor[1]).powi(2);
    let s = -along + (along * along - gap2 + 100.0).sqrt();
    let boundary = [start[0] + unit[0] * s, start[1] + unit[1] * s];
    let off = (stop[0] - boundary[0]).hypot(stop[1] - boundary[1]);
    println!("stopped {off:e} ft off the reach boundary");
    assert!(off < 1e-10, "the stop is {off:e} ft off the boundary");

    // A creature coming in square to the move and ending touching where the boundary really is,
    // on either side, is not inside the stopped one.
    for side in [-5.0, 5.0] {
        let end = [boundary[0] + unit[0] * side, boundary[1] + unit[1] * side, 0.0];
        let from = [end[0] - unit[0] * 10.0, end[1] + unit[1] * 10.0, 0.0];
        let scene = self::scene(&[("mover", from), ("stopped", [stop[0], stop[1], 0.0])]);
        let result = overlap(&scene, "stopped", end);
        assert_eq!(
            (&result["hit"], &result["ends_inside"]),
            (&json!(false), &json!(false)),
            "ending at {end:?}: {result}"
        );
    }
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

#[test]
fn a_reach_query_that_asks_for_points_gets_the_exit_point_on_the_boundary() {
    let (start, destination, reactor) = ([13.0, 54.0, 0.0], [90.0, 54.0, 0.0], [10.0, 50.0, 0.0]);
    let scene = scene(&[("mover", start), ("reactor", reactor)]);
    let query = json!({"kind": "body_proximity", "map_id": "field", "moving_entity_id": "mover",
                       "fixed_entity_id": "reactor", "destination": destination, "radius": 5});
    let plain = resolve(&scene, query.clone());
    let mut asked = query.clone();
    asked["points"] = json!(true);
    let with_points = resolve(&scene, asked);
    // The same answer, with the points beside it.
    for key in ["hit", "entry", "exit", "minimum_distance"] {
        assert_eq!(plain[key], with_points[key], "{key}");
    }
    assert!(plain.get("exit_point").is_none(), "{plain}");
    assert_eq!(with_points["entry_point"], json!(start), "{with_points}");
    let exit = with_points["exit_point"].as_array().expect("an exit point");
    let exit: Vec<f64> = exit.iter().map(|value| value.as_f64().unwrap()).collect();
    let off = ((exit[0] - reactor[0]).hypot(exit[1] - reactor[1]) - 10.0).abs();
    assert!(off <= 1e-12, "the exit point is {off:e} ft off the boundary");
    assert_eq!(exit[1..], [54.0, 0.0]);
    sylvia_engine::spatial::admit_spatial_result(&scene, &with_points).expect("the result admits");

    // `points: false` is the plain query; a miss carries null points.
    let mut unasked = query.clone();
    unasked["points"] = json!(false);
    assert_eq!(resolve(&scene, unasked), plain);
    let far = self::scene(&[("mover", [13.0, 90.0, 0.0]), ("reactor", reactor)]);
    let mut missed = query;
    missed["destination"] = json!([90.0, 90.0, 0.0]);
    missed["points"] = json!(true);
    let missed = resolve(&far, missed);
    assert_eq!((&missed["hit"], &missed["exit_point"]), (&json!(false), &Json::Null), "{missed}");
    sylvia_engine::spatial::admit_spatial_result(&far, &missed).expect("the miss admits");
}

/// A stretch of a route further on: asked from a given point, the reach query answers as it would with
/// the mover standing there, wherever the mover is now.
#[test]
fn a_reach_query_from_a_given_point_answers_as_if_the_mover_stood_there() {
    let (from, to, reactor) = ([14.0, 58.0, 0.0], [40.0, 70.0, 0.0], [10.0, 50.0, 0.0]);
    let query = json!({"kind": "body_proximity", "map_id": "field", "moving_entity_id": "mover",
                       "fixed_entity_id": "reactor", "destination": to, "radius": 5, "points": true});
    let there = resolve(&scene(&[("mover", from), ("reactor", reactor)]), query.clone());
    assert_eq!((&there["hit"], &there["entry_point"]), (&json!(true), &json!(from)), "{there}");
    let elsewhere = scene(&[("mover", [90.0, 10.0, 0.0]), ("reactor", reactor)]);
    assert_ne!(resolve(&elsewhere, query.clone())["exit"], there["exit"]);
    let mut asked = query;
    asked["start"] = json!(from);
    let answer = resolve(&elsewhere, asked.clone());
    for key in ["hit", "entry", "exit", "minimum_distance", "entry_point", "exit_point"] {
        assert_eq!(answer[key], there[key], "{key}");
    }

    asked["start"] = json!([120.0, 58.0, 0.0]);
    let refused = admit_spatial_query(&elsewhere, &asked).expect_err("a start off the map");
    assert!(format!("{refused:?}").contains("Start is outside map bounds"), "{refused:?}");
}

#[test]
fn the_ruleset_check_accepts_a_starting_point_and_reports_one_that_is_not() {
    assert_eq!(proximity_findings(Some("true\n      start: '{from}'")), Vec::<String>::new());
    let findings = proximity_findings(Some("true\n      start: here"));
    assert!(
        findings.iter().any(|finding| finding.contains("start must contain three coordinates")),
        "{findings:?}"
    );
}

/// The Ruleset check of a `body_proximity` query whose `points` is `value` (YAML).
fn proximity_findings(points: Option<&str>) -> Vec<String> {
    let points = points.map(|value| format!("\n      points: {value}")).unwrap_or_default();
    let text = format!(
        "- spatial_query:\n    scene: state.spatial_scene\n    operation: body_proximity\n    query:\n      \
         map_id: '{{map}}'\n      moving_entity_id: '{{mover}}'\n      fixed_entity_id: '{{reactor}}'\n      \
         destination: '{{destination}}'\n      radius: 5{points}\n  store_as: _reach\n"
    );
    let effects = sylvia_base::yaml::load(&text, sylvia_base::yaml::Options::default())
        .expect("YAML")
        .to_data()
        .expect("not recursive")
        .expect("a list");
    let sylvia_base::yaml::Data::List(effects) = effects else { panic!("a list") };
    sylvia_engine::ruleset::validate_effects("reach", &effects).expect("checked").into_iter().collect()
}

#[test]
fn a_ruleset_may_ask_a_reach_query_for_points() {
    assert_eq!(proximity_findings(None), Vec::<String>::new());
    assert_eq!(proximity_findings(Some("true")), Vec::<String>::new());
    assert_eq!(proximity_findings(Some("false")), Vec::<String>::new());
    assert_eq!(
        proximity_findings(Some("'yes'")),
        ["Tool 'reach': effect 0 spatial_query points must be true or false"]
    );
}

/// Two people drawn 0.8 ft wide, and a Large creature drawn 2 ft wide, on open ground.
fn drawn_small(mover: [f64; 3], other: [f64; 3], half: f64) -> AdmittedSpatialScene {
    let body = |id: &str, position: [f64; 3], half: f64| {
        json!({"id": id, "map_id": "field", "position": position,
               "footprint": {"kind": "box", "half_extents": [half, half]}, "height": 6, "facing": [1, 0],
               "active": true, "movement": "blocking", "visibility": "opaque", "metadata": {}})
    };
    admit_spatial_scene(&json!({
        "format": 1,
        "map": {"id": "field", "revision": 1, "bounds": {"min": [0, 0, 0], "max": [100, 100, 60]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 60}]},
        "geometry": [], "entities": [body("mover", mover, 0.4), body("other", other, half)],
        "zones": [], "terrain": []
    }))
    .expect("an admissible scene")
}

/// The query for a mover that goes to `destination`, with the circles both control.
fn between_circles(destination: [f64; 3], radii: [f64; 2]) -> Json {
    json!({"kind": "body_proximity", "map_id": "field", "moving_entity_id": "mover", "fixed_entity_id": "other",
           "destination": destination, "radius": 5, "points": true,
           "moving_radius": radii[0], "fixed_radius": radii[1]})
}

fn close(found: &Json, wanted: f64) {
    let found = found.as_f64().expect("a number");
    assert!((found - wanted).abs() < 1e-9, "{found} is not {wanted}");
}

/// The gap runs from the edge of one circle to the edge of the other, the same in every direction,
/// whatever size the bodies are drawn, and never below 0.
#[test]
fn a_reach_query_measures_between_the_circles_two_creatures_control() {
    let other = [50.0, 50.0, 0.0];
    for (mover, radii, gap) in [
        ([60.0, 50.0, 0.0], [2.5, 2.5], 5.0),
        ([56.0, 58.0, 0.0], [2.5, 2.5], 5.0),
        ([55.0, 55.0, 0.0], [2.5, 2.5], 50.0_f64.sqrt() - 5.0),
        ([57.5, 50.0, 0.0], [2.5, 5.0], 0.0),
        ([52.0, 50.0, 0.0], [2.5, 2.5], 0.0),
    ] {
        let there = resolve(&drawn_small(mover, other, 1.0), between_circles(mover, radii));
        assert_eq!(there["hit"], json!(true), "{mover:?} {there}");
        close(&there["minimum_distance"], gap);
    }
    let past = [60.1, 50.0, 0.0];
    let answer = resolve(&drawn_small(past, other, 1.0), between_circles(past, [2.5, 2.5]));
    assert_eq!(answer["hit"], json!(false), "{answer}");
}

/// Without a radius, or with null, a body counts as it is drawn: a door, a hand in the air.
#[test]
fn a_reach_query_without_a_circle_measures_the_drawn_body() {
    let (mover, other) = ([60.0, 50.0, 0.0], [50.0, 50.0, 0.0]);
    let scene = drawn_small(mover, other, 1.0);
    let ask = |fields: &[(&str, Json)]| {
        let mut query = json!({"kind": "body_proximity", "map_id": "field", "moving_entity_id": "mover",
                               "fixed_entity_id": "other", "destination": mover, "radius": 5});
        for (name, value) in fields {
            query[*name] = value.clone();
        }
        resolve(&scene, query)["minimum_distance"].clone()
    };
    close(&ask(&[]), 8.6);
    close(&ask(&[("moving_radius", Json::Null), ("fixed_radius", Json::Null)]), 8.6);
    close(&ask(&[("moving_radius", json!(2.5)), ("fixed_radius", Json::Null)]), 6.5);
}

/// A move that leaves a reach names the place where the gap passes it, and a creature flying close
/// overhead is still within reach.
#[test]
fn a_reach_query_between_circles_finds_where_a_move_leaves_and_counts_height() {
    let (from, other) = ([55.0, 50.0, 0.0], [50.0, 50.0, 0.0]);
    let leaves = resolve(&drawn_small(from, other, 0.4), between_circles([80.0, 50.0, 0.0], [2.5, 2.5]));
    close(&leaves["exit_point"][0], 60.0);

    // Six feet tall, so feet at 9 ft are 3 ft above the head.
    let above = [50.0, 50.0, 9.0];
    let scene = drawn_small(above, other, 0.4);
    let overhead = resolve(&scene, between_circles(above, [2.5, 2.5]));
    assert_eq!(overhead["hit"], json!(true), "{overhead}");
    close(&overhead["minimum_distance"], 3.0);
    let rises = resolve(&scene, between_circles([50.0, 50.0, 30.0], [2.5, 2.5]));
    close(&rises["exit_point"][2], 11.0);
    // Four feet across and four up is the straight line between them, not the longer side.
    let slant = [59.0, 50.0, 10.0];
    let answer = resolve(&drawn_small(slant, other, 0.4), between_circles(slant, [2.5, 2.5]));
    assert_eq!(answer["hit"], json!(false), "{answer}");
    close(&answer["minimum_distance"], 32.0_f64.sqrt());
}

#[test]
fn a_reach_query_refuses_a_circle_that_is_no_size() {
    let mover = [60.0, 50.0, 0.0];
    let scene = drawn_small(mover, [50.0, 50.0, 0.0], 1.0);
    let refused = admit_spatial_query(&scene, &between_circles(mover, [0.0, 2.5])).expect_err("no size");
    assert!(format!("{refused:?}").contains("Occupied radius must be positive"), "{refused:?}");
    assert_eq!(
        proximity_findings(Some("true\n      moving_radius: '{mine}'\n      fixed_radius: 5")),
        Vec::<String>::new()
    );
    let findings = proximity_findings(Some("true\n      moving_radius: 0"));
    assert!(
        findings.iter().any(|finding| finding.contains("moving_radius must be a finite valid radius")),
        "{findings:?}"
    );
}
