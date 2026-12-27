//! Who an area catches when each creature counts as the circle it controls, standing or along a move.

use serde_json::{json, Value as Json};
use sylvia_engine::spatial::{
    admit_effect_area, admit_spatial_query, admit_spatial_scene, resolve_spatial_query, AdmittedSpatialScene,
};

/// Bodies drawn 0.8 ft wide on a 100 by 100 ft map.
fn scene(bodies: &[(&str, [f64; 3])]) -> AdmittedSpatialScene {
    let entities: Vec<Json> = bodies
        .iter()
        .map(|(id, position)| {
            json!({"id": id, "map_id": "field", "position": position,
                   "footprint": {"kind": "box", "half_extents": [0.4, 0.4]}, "height": 6, "facing": [1, 0],
                   "active": true, "movement": "blocking", "visibility": "opaque", "metadata": {}})
        })
        .collect();
    admit_spatial_scene(&json!({
        "format": 1,
        "map": {"id": "field", "revision": 1, "bounds": {"min": [0, 0, 0], "max": [100, 100, 60]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 60}]},
        "geometry": [], "entities": entities, "zones": [], "terrain": []
    }))
    .expect("an admissible scene")
}

fn area(more: Json) -> Json {
    let mut query = json!({"kind": "area", "map_id": "field", "include": ["entities"], "max_results": 64});
    query.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    query
}

fn results(scene: &AdmittedSpatialScene, more: Json) -> Vec<Json> {
    let query = admit_spatial_query(scene, &area(more)).expect("an admissible query");
    let result = Json::Object(resolve_spatial_query(scene, &query).expect("a resolved query"));
    result["results"].as_array().unwrap().clone()
}

fn caught(scene: &AdmittedSpatialScene, more: Json) -> Vec<String> {
    results(scene, more).iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect()
}

fn refusal(scene: &AdmittedSpatialScene, more: Json) -> String {
    admit_spatial_query(scene, &area(more)).expect_err("a refused query").to_string()
}

/// One creature of radius 2.5 at `x`, 50 in every shape, and whether each catches it.
fn standing(x: f64) -> [bool; 5] {
    let scene = scene(&[("one", [x, 50.0, 0.0])]);
    [
        json!({"kind": "sphere", "center": [50, 50, 3], "radius": 20}),
        json!({"kind": "cylinder", "center": [50, 50, 0], "radius": 20, "height": 40}),
        json!({"kind": "box", "min": [30, 40, 0], "max": [70, 60, 20]}),
        json!({"kind": "prism", "origin": [30, 50, 3], "direction": [1, 0, 0], "up": [0, 0, 1],
               "length": 40, "width": 5, "height": 5}),
        json!({"kind": "cone", "apex": [30, 50, 3], "direction": [1, 0, 0], "length": 40, "radius": 20}),
    ]
    .map(|shape| {
        let circles = json!([{"entity_id": "one", "radius": 2.5}]);
        !caught(&scene, json!({"shape": shape, "circles": circles})).is_empty()
    })
}

#[test]
fn every_shape_catches_a_creature_whose_circle_touches_it() {
    // Each shape ends at 70 on the creature's line, so the circle touches with its middle at 72.5.
    assert_eq!(standing(72.4), [true; 5]);
    assert_eq!(standing(72.6), [false; 5]);
}

#[test]
fn touching_counts() {
    let [sphere, cylinder, cube, line, _] = standing(72.5);
    assert_eq!([sphere, cylinder, cube, line], [true; 4]);
}

#[test]
fn a_creature_without_a_circle_counts_as_drawn() {
    let scene = scene(&[("circle", [72.0, 50.0, 0.0]), ("drawn", [72.0, 52.0, 0.0])]);
    let shape = json!({"kind": "box", "min": [30, 40, 0], "max": [70, 60, 20]});
    assert_eq!(caught(&scene, json!({"shape": shape})), Vec::<String>::new());
    let circles = json!([{"entity_id": "circle", "radius": 2.5}]);
    assert_eq!(caught(&scene, json!({"shape": shape, "circles": circles})), ["circle"]);
}

#[test]
fn height_counts_as_before() {
    // The bodies are 6 ft tall. The cylinder is 10 ft high from the ground.
    let scene = scene(&[("over", [50.0, 50.0, 10.1]), ("under", [50.0, 50.0, 9.9])]);
    let circles = json!([{"entity_id": "over", "radius": 5}, {"entity_id": "under", "radius": 5}]);
    let shape = json!({"kind": "cylinder", "center": [50, 50, 0], "radius": 10, "height": 10});
    assert_eq!(caught(&scene, json!({"shape": shape, "circles": circles})), ["under"]);
}

#[test]
fn several_shapes_catch_a_creature_once() {
    let scene =
        scene(&[("both", [20.0, 10.0, 0.0]), ("second", [32.4, 10.0, 0.0]), ("none", [32.6, 30.0, 0.0])]);
    let circles = json!([{"entity_id": "both", "radius": 2.5}, {"entity_id": "second", "radius": 2.5},
                         {"entity_id": "none", "radius": 2.5}]);
    let shapes = json!([{"kind": "box", "min": [10, 5, 0], "max": [20, 15, 10]},
                        {"kind": "box", "min": [20, 5, 0], "max": [30, 15, 10]}]);
    assert_eq!(caught(&scene, json!({"shapes": shapes, "circles": circles})), ["both", "second"]);
}

/// Where a creature of radius 2.5 first and last touches `shapes` on its way.
fn crossing(shapes: Json, start: [f64; 3], destination: [f64; 3]) -> Option<(f64, f64)> {
    let scene = scene(&[("one", [1.0, 1.0, 0.0])]);
    let circles = json!([{"entity_id": "one", "radius": 2.5, "start": start, "destination": destination}]);
    let found = results(&scene, json!({"shapes": shapes, "circles": circles}));
    found.first().map(|row| (row["entry"].as_f64().unwrap(), row["exit"].as_f64().unwrap()))
}

fn near(found: Option<(f64, f64)>, entry: f64, exit: f64) {
    let (first, last) = found.expect("the move touches the area");
    assert!((first - entry).abs() < 1e-9 && (last - exit).abs() < 1e-9, "{first} and {last}");
}

#[test]
fn a_move_says_where_the_circle_goes_in_and_out() {
    // 80 ft along the middle of a 20 ft wide area: in after 27.5 ft, out after 52.5 ft.
    for shape in [
        json!({"kind": "sphere", "center": [50, 50, 3], "radius": 10}),
        json!({"kind": "cylinder", "center": [50, 50, 0], "radius": 10, "height": 40}),
        json!({"kind": "box", "min": [40, 40, 0], "max": [60, 60, 20]}),
    ] {
        near(crossing(json!([shape]), [10.0, 50.0, 0.0], [90.0, 50.0, 0.0]), 27.5 / 80.0, 52.5 / 80.0);
    }
}

#[test]
fn a_move_that_starts_inside_goes_in_at_its_start() {
    let shapes = json!([{"kind": "sphere", "center": [50, 50, 3], "radius": 10}]);
    near(crossing(shapes.clone(), [50.0, 50.0, 0.0], [90.0, 50.0, 0.0]), 0.0, 12.5 / 40.0);
    // It only touches at the start: it is in there, and out at once.
    near(crossing(shapes.clone(), [62.5, 50.0, 0.0], [90.0, 50.0, 0.0]), 0.0, 0.0);
    near(crossing(shapes, [45.0, 50.0, 0.0], [55.0, 50.0, 0.0]), 0.0, 1.0);
}

#[test]
fn a_move_past_a_corner_touches_it_only_within_the_circle() {
    let cube = json!([{"kind": "box", "min": [40, 40, 0], "max": [60, 60, 20]}]);
    // Straight past the corner (60, 60) at a slant, 2.4 and 2.6 ft from it.
    let past = |feet: f64| {
        let at = 60.0 + feet / 2.0f64.sqrt();
        crossing(cube.clone(), [at - 20.0, at + 20.0, 0.0], [at + 20.0, at - 20.0, 0.0])
    };
    let half = (2.5f64 * 2.5 - 2.4 * 2.4).sqrt() / (40.0 * 2.0f64.sqrt());
    near(past(2.4), 0.5 - half, 0.5 + half);
    assert_eq!(past(2.6), None);
}

#[test]
fn a_climb_out_of_an_area_counts_the_height() {
    let shapes = json!([{"kind": "cylinder", "center": [50, 50, 0], "radius": 10, "height": 10}]);
    near(crossing(shapes, [50.0, 50.0, 0.0], [50.0, 50.0, 40.0]), 0.0, 0.25);
}

#[test]
fn a_move_through_two_shapes_goes_in_at_the_first_and_out_of_the_last() {
    let shapes = json!([{"kind": "box", "min": [60, 40, 0], "max": [70, 60, 10]},
                        {"kind": "box", "min": [30, 40, 0], "max": [40, 60, 10]}]);
    near(crossing(shapes, [10.0, 50.0, 0.0], [90.0, 50.0, 0.0]), 17.5 / 80.0, 62.5 / 80.0);
}

/// An area that comes ten feet closer reaches a creature at the map's edge as if the creature came to it.
#[test]
fn a_move_told_against_a_moving_area_may_leave_the_map() {
    let shapes = json!([{"kind": "sphere", "center": [10, 50, 0], "radius": 5}]);
    near(crossing(shapes, [4.0, 50.0, 0.0], [-6.0, 50.0, 0.0]), 0.0, 0.15);
    let shapes = json!([{"kind": "sphere", "center": [90, 50, 0], "radius": 5}]);
    near(crossing(shapes, [105.0, 50.0, 0.0], [95.0, 50.0, 0.0]), 0.75, 1.0);
}

#[test]
fn an_area_may_reach_past_the_edge_of_the_map() {
    let scene = scene(&[("one", [3.0, 50.0, 0.0])]);
    for shape in [
        json!({"kind": "sphere", "center": [0, 50, 0], "radius": 20}),
        json!({"kind": "cylinder", "center": [0, 50, 0], "radius": 20, "height": 400}),
        json!({"kind": "box", "min": [-10, 40, 0], "max": [1, 60, 400]}),
    ] {
        let circles = json!([{"entity_id": "one", "radius": 2.5}]);
        assert_eq!(results(&scene, json!({"shape": shape, "circles": circles})).len(), 1, "{shape}");
    }
    // The area a picture is drawn in still has to be on the map.
    let tall =
        |height: i64| json!({"kind": "cylinder", "center": [20, 50, 0], "radius": 20, "height": height});
    assert!(admit_effect_area(&scene, &tall(60)).is_some());
    assert!(admit_effect_area(&scene, &tall(61)).is_none());
}

/// The place a move goes in is inside, and a hair before it is outside, for many slanted moves.
#[test]
fn a_creature_moved_to_where_it_goes_in_stands_inside() {
    let shapes = [
        json!({"kind": "sphere", "center": [50, 50, 8], "radius": 12}),
        json!({"kind": "cylinder", "center": [50, 50, 2], "radius": 12, "height": 9}),
        json!({"kind": "box", "min": [41, 44, 2], "max": [62, 57, 11]}),
    ];
    let mut crossed = 0;
    for index in 0..240 {
        let turn = f64::from(index) * 0.37;
        let start = [50.0 + 40.0 * turn.cos(), 50.0 + 40.0 * turn.sin(), f64::from(index % 7) * 3.0];
        let aside = turn + 0.3 * f64::from(index % 5 - 2);
        let end = [50.0 - 38.0 * aside.cos(), 50.0 - 38.0 * aside.sin(), f64::from(index % 4) * 4.0];
        let shape = &shapes[index as usize % 3];
        let Some((entry, exit)) = crossing(json!([shape]), start, end) else { continue };
        crossed += 1;
        let stands = |t: f64| {
            let at = [0, 1, 2].map(|i| start[i] + t * (end[i] - start[i]));
            crossing(json!([shape]), at, at).is_some()
        };
        assert!(stands(entry) && stands(exit), "{index}: {entry} to {exit}");
        assert!(entry == 0.0 || !stands(entry - 1e-7), "{index}: it was in before {entry}");
        assert!(exit == 1.0 || !stands(exit + 1e-7), "{index}: it is in after {exit}");
    }
    assert!(crossed > 100, "{crossed} of the moves crossed an area");
}

#[test]
fn a_query_that_makes_no_sense_is_refused() {
    let scene = scene(&[("one", [10.0, 10.0, 0.0])]);
    let sphere = json!({"kind": "sphere", "center": [50, 50, 3], "radius": 10});
    let cone =
        json!({"kind": "cone", "apex": [30, 50, 3], "direction": [1, 0, 0], "length": 40, "radius": 20});
    let circle = |more: Json| {
        let mut circle = json!({"entity_id": "one", "radius": 2.5});
        circle.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!([circle])
    };
    let refused = |more: Json, told: &str| {
        let said = refusal(&scene, more);
        assert!(said.contains(told), "{said}");
    };
    refused(json!({}), "closed schema");
    refused(json!({"shape": sphere, "shapes": [sphere]}), "one shape or a list");
    refused(json!({"shape": sphere, "circles": circle(json!({"radius": 0}))}), "positive and bounded");
    refused(json!({"shape": sphere, "circles": circle(json!({"entity_id": "nobody"}))}), "distinct active");
    refused(json!({"shape": sphere, "circles": circle(json!({"start": [1, 1, 0]}))}), "needs a destination");
    refused(
        json!({"shape": cone, "circles": circle(json!({"destination": [50, 50, 0]}))}),
        "a box, a cylinder",
    );
}
