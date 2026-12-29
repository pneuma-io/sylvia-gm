//! The preview box on a Combat map gives the distance the rules and the line beside it use: from the edge
//! of one creature's circle to the edge of the other's, or to a place, to a tenth.

use serde_json::{json, Value as Json};
use sylvia_app::map_segment_preview::{bodies_with_circles, segment_preview};
use sylvia_app::tactical_grid::{project_coordinate_map, StatePaths};

fn body(id: &str, at: [f64; 3]) -> Json {
    json!({
        "id": id, "map_id": "field", "position": at, "footprint": {"kind": "box", "half_extents": [0.4, 0.4]},
        "height": 6, "facing": [1, 0], "active": true, "movement": "blocking", "visibility": "opaque",
        "metadata": {"participant_ref": id, "player": {"label": id, "kind": "creature"}}
    })
}

/// What the box says of `selection` for an action with `bindings` and `cost`. `sizes` gives the size of each
/// creature whose circle the rules declare, by its place among widths of 5 and 10 ft.
fn distance(sizes: Json, wolf: [f64; 3], bindings: Json, cost: Json, selection: Json) -> String {
    let data = json!({
        "scene": {
            "format": 1,
            "map": {
                "id": "field", "revision": 1, "bounds": {"min": [-60, -60, 0], "max": [60, 60, 40]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [-60, -60]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 40}]
            },
            "entities": [body("hero", [0.0; 3]), body("wolf", wolf)],
            "geometry": [], "zones": [], "terrain": []
        },
        "occupied_space": {
            "declaration": {"convention": "A circle by size", "widths": [5, 10], "category_field": "size"},
            "actors": sizes
        }
    });
    let map = project_coordinate_map(&data, Some("participant_ref"), &StatePaths::none()).unwrap();
    let surface = json!({"renderer": "coordinate_map", "action": {
        "id": "any", "spatial_preview": "segment", "bindings": bindings, "cost": cost
    }});
    let shown = segment_preview(
        surface.as_object().unwrap(),
        &data,
        &selection,
        &bodies_with_circles(&map["entities"]),
    )
    .unwrap();
    let card = shown.unwrap()["preview"].clone();
    assert_eq!(card["summary"][0]["label"], "Distance");
    card["summary"][0]["value"].as_str().unwrap().to_owned()
}

#[test]
fn the_box_measures_from_circle_to_circle() {
    let both = || json!({"hero": {"size": 0}, "wolf": {"size": 0}});
    let large = || json!({"hero": {"size": 0}, "wolf": {"size": 1}});
    let to = |sizes: Json, wolf| {
        let bindings = json!({"actor": "actor", "target": "target"});
        distance(
            sizes,
            wolf,
            bindings,
            json!({"economy": "action"}),
            json!({"actor": "hero", "target": "wolf"}),
        )
    };
    assert_eq!(to(both(), [6.0, 8.1, 0.0]), "5.1 ft");
    assert_eq!(to(both(), [4.0, 3.0, 0.0]), "0 ft", "side by side");
    assert_eq!(to(large(), [17.0, 0.0, 0.0]), "9.5 ft");
    assert_eq!(to(both(), [0.0, 0.0, 9.0]), "3 ft", "the height between them");
    // Without a circle for both, it is the straight line it was.
    assert_eq!(to(json!({"hero": {"size": 0}}), [6.0, 8.1, 0.0]), "10.08 ft");
}

#[test]
fn a_place_is_measured_from_the_edge_and_a_move_from_the_middle() {
    let to = |economy: &str, point: [f64; 3]| {
        let bindings = json!({"actor": "actor", "destination": "aim_point"});
        let selection = json!({"actor": "hero", "aim_point": point});
        distance(
            json!({"hero": {"size": 0}}),
            [40.0, 0.0, 0.0],
            bindings,
            json!({"economy": economy}),
            selection,
        )
    };
    assert_eq!(to("action", [24.0, 7.0, 0.0]), "22.5 ft");
    assert_eq!(to("action", [1.0, 1.0, 0.0]), "0 ft", "inside its own circle");
    assert_eq!(to("action", [0.0, 0.0, 10.0]), "4 ft", "over its head");
    assert_eq!(to("movement", [3.0, 4.1, 0.0]), "5.1 ft");
}
