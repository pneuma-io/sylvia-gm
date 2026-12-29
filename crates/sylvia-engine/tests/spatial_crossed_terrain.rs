//! `crossed_terrain`: a straight line cut where the cost of the ground under it changes.

use serde_json::{json, Value as Json};
use sylvia_engine::spatial::{
    admit_spatial_query, admit_spatial_scene, resolve_spatial_query, AdmittedSpatialScene,
};

/// A 40 by 40 ft map of 5 ft squares with a hall over a cellar; `squares` have a cost, in the cellar.
fn scene(squares: &[([i64; 2], f64)]) -> AdmittedSpatialScene {
    let terrain: Vec<Json> = squares
        .iter()
        .map(|(cell, cost)| json!({"cell": cell, "layer_id": "cellar", "cost": cost}))
        .collect();
    admit_spatial_scene(&json!({
        "format": 1,
        "map": {"id": "field", "revision": 1, "bounds": {"min": [0, 0, 0], "max": [40, 40, 30]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "cellar", "min_elevation": 0, "max_elevation": 10},
                           {"id": "hall", "min_elevation": 10, "max_elevation": 30}]},
        "geometry": [], "entities": [], "zones": [], "terrain": terrain
    }))
    .expect("an admissible scene")
}

/// The pieces of the line as (entry, exit, cost).
fn pieces(scene: &AdmittedSpatialScene, start: [f64; 3], end: [f64; 3]) -> Vec<(f64, f64, f64)> {
    let asked = json!({"kind": "crossed_terrain", "map_id": "field", "start": start, "end": end});
    let query = admit_spatial_query(scene, &asked).expect("an admissible query");
    let answer = resolve_spatial_query(scene, &query).expect("a resolved query");
    let part = |piece: &Json, name: &str| piece[name].as_f64().expect("a number");
    answer["pieces"]
        .as_array()
        .expect("pieces")
        .iter()
        .map(|piece| (part(piece, "entry"), part(piece, "exit"), part(piece, "cost")))
        .collect()
}

#[test]
fn a_line_through_a_run_of_squares_is_inside_from_the_first_edge_to_the_last() {
    let scene = scene(&[([2, 0], 2.0), ([3, 0], 2.0), ([6, 0], 2.0)]);
    let found = pieces(&scene, [0.0, 2.5, 0.0], [40.0, 2.5, 0.0]);
    assert_eq!(
        found,
        vec![(0.0, 0.25, 1.0), (0.25, 0.5, 2.0), (0.5, 0.75, 1.0), (0.75, 0.875, 2.0), (0.875, 1.0, 1.0)]
    );
}

#[test]
fn going_back_finds_the_same_squares_the_other_way_round() {
    let scene = scene(&[([2, 0], 2.0)]);
    let found = pieces(&scene, [40.0, 2.5, 0.0], [0.0, 2.5, 0.0]);
    assert_eq!(found, vec![(0.0, 0.625, 1.0), (0.625, 0.75, 2.0), (0.75, 1.0, 1.0)]);
}

#[test]
fn a_diagonal_is_inside_from_corner_to_corner_and_only_touching_a_corner_is_not_inside() {
    let scene = scene(&[([1, 1], 2.0), ([3, 2], 2.0)]);
    let found = pieces(&scene, [0.0, 0.0, 0.0], [20.0, 20.0, 0.0]);
    assert_eq!(found, vec![(0.0, 0.25, 1.0), (0.25, 0.5, 2.0), (0.5, 1.0, 1.0)]);
}

#[test]
fn a_line_along_an_edge_is_inside_and_the_dearer_of_two_squares_counts() {
    let scene = scene(&[([1, 0], 2.0), ([1, 1], 3.0), ([2, 0], 2.0)]);
    let found = pieces(&scene, [0.0, 5.0, 0.0], [20.0, 5.0, 0.0]);
    assert_eq!(found, vec![(0.0, 0.25, 1.0), (0.25, 0.5, 3.0), (0.5, 0.75, 2.0), (0.75, 1.0, 1.0)]);
}

#[test]
fn a_line_that_starts_and_ends_inside_or_misses_every_square() {
    let scene = scene(&[([1, 0], 2.0)]);
    assert_eq!(pieces(&scene, [6.0, 2.5, 0.0], [9.0, 2.5, 0.0]), vec![(0.0, 1.0, 2.0)]);
    assert_eq!(pieces(&scene, [0.0, 12.5, 0.0], [40.0, 12.5, 0.0]), vec![(0.0, 1.0, 1.0)]);
}

#[test]
fn a_square_counts_on_its_own_floor_only() {
    let scene = scene(&[([1, 0], 2.0)]);
    assert_eq!(pieces(&scene, [0.0, 2.5, 10.0], [20.0, 2.5, 10.0]), vec![(0.0, 1.0, 1.0)]);
    assert_eq!(pieces(&scene, [7.5, 2.5, 5.0], [7.5, 2.5, 15.0]), vec![(0.0, 0.5, 2.0), (0.5, 1.0, 1.0)]);
}

#[test]
fn a_line_that_leaves_the_map_is_refused() {
    let scene = scene(&[]);
    let asked = json!({"kind": "crossed_terrain", "map_id": "field", "start": [0, 0, 0], "end": [41, 0, 0]});
    assert!(admit_spatial_query(&scene, &asked).is_err());
}
