//! Zones made of grid cells (#934): admission, and the zone queries that read them.

use serde_json::{json, Value as Json};
use sylvia_engine::spatial::{
    admit_spatial_query, admit_spatial_scene, resolve_spatial_query, AdmittedSpatialScene, SpatialError,
};

/// A 50 ft square map of 5 ft cells: a mover in the corner, a three-cell web and a one-cell pit.
fn scene_with(web: Json) -> Json {
    json!({
        "format": 1,
        "map": {"id": "yard", "revision": 1, "bounds": {"min": [0, 0, 0], "max": [50, 50, 20]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 20}]},
        "geometry": [],
        "entities": [{"id": "mover", "map_id": "yard", "position": [2.5, 2.5, 0],
                      "footprint": {"kind": "box", "half_extents": [2.5, 2.5]}, "height": 5,
                      "facing": [1, 0], "active": true, "movement": "blocking", "visibility": "clear",
                      "metadata": {}}],
        "zones": [
            {"id": "web", "map_id": "yard", "shape": web,
             "metadata": {"player": {"label": "Web", "kind": "web"}}},
            {"id": "pit", "map_id": "yard",
             "shape": {"kind": "cells", "cells": [[8, 8]], "elevation": 0, "height": 10}, "metadata": {}},
        ],
        "terrain": [],
    })
}

fn web() -> Json {
    json!({"kind": "cells", "cells": [[3, 3], [3, 2], [2, 2]], "elevation": 0, "height": 10})
}

fn admitted() -> AdmittedSpatialScene {
    admit_spatial_scene(&scene_with(web())).expect("a scene with cell-set zones")
}

fn refusal(shape: Json) -> String {
    match admit_spatial_scene(&scene_with(shape)) {
        Err(SpatialError::Validation(error)) => error.to_string(),
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn resolved(query: Json) -> Json {
    let scene = admitted();
    let query = admit_spatial_query(&scene, &query).expect("an admissible query");
    Json::Object(resolve_spatial_query(&scene, &query).expect("a resolved query"))
}

/// A cell set is admitted with its cells in terrain order (by y, then x).
#[test]
fn a_cell_set_zone_is_admitted_in_terrain_order() {
    let scene = admitted();
    let zones = scene.payload()["zones"].as_array().unwrap();
    let web = zones.iter().find(|zone| zone["id"] == "web").unwrap();
    assert_eq!(
        web["shape"],
        json!({"kind": "cells", "cells": [[2, 2], [3, 2], [3, 3]], "elevation": 0, "height": 10})
    );
}

/// Empty, repeated, outside, too tall or open-shaped sets are refused.
#[test]
fn malformed_cell_sets_are_refused() {
    let shape = |cells: Json, elevation: f64, height: f64| json!({"kind": "cells", "cells": cells, "elevation": elevation, "height": height});
    assert_eq!(
        refusal(shape(json!([]), 0.0, 10.0)),
        "Spatial array length is invalid at $.zones[0].shape.cells"
    );
    assert_eq!(
        refusal(shape(json!([[1, 1], [1, 1]]), 0.0, 10.0)),
        "Zone cells must be unique at $.zones[0].shape.cells[1]"
    );
    assert_eq!(
        refusal(shape(json!([[10, 0]]), 0.0, 10.0)),
        "Zone cell is outside map bounds at $.zones[0].shape.cells[0]"
    );
    assert_eq!(
        refusal(shape(json!([[1, 1]]), 15.0, 10.0)),
        "Cell zone is outside map bounds at $.zones[0].shape"
    );
    assert_eq!(
        refusal(shape(json!([[1, 1]]), 0.0, 0.0)),
        "Spatial number is below its minimum at $.zones[0].shape.height"
    );
    let mut open = shape(json!([[1, 1]]), 0.0, 10.0);
    open["layer"] = json!("ground");
    assert_eq!(refusal(open), "Spatial object uses a closed schema at $.zones[0].shape");
    let too_many: Vec<Json> = (0..1_025).map(|index| json!([index % 10, (index / 10) % 10])).collect();
    assert_eq!(
        refusal(shape(Json::Array(too_many), 0.0, 10.0)),
        "Spatial array length is invalid at $.zones[0].shape.cells"
    );
}

/// An area meeting several of a zone's cells lists the zone once.
#[test]
fn an_area_lists_a_cell_set_zone_once() {
    let result = resolved(json!({
        "kind": "area", "map_id": "yard", "include": ["zones"], "max_results": 10,
        "shape": {"kind": "sphere", "center": [17.5, 15, 1], "radius": 3},
    }));
    let ids: Vec<&str> =
        result["results"].as_array().unwrap().iter().map(|item| item["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["web"]);
    // An area between the cells meets none of them.
    let result = resolved(json!({
        "kind": "area", "map_id": "yard", "include": ["zones"], "max_results": 10,
        "shape": {"kind": "sphere", "center": [7.5, 22.5, 1], "radius": 2},
    }));
    assert_eq!(result["results"], json!([]));
}

/// A path through a cell-set zone crosses it once, where it first meets one of its cells.
#[test]
fn a_path_crosses_a_cell_set_zone_where_it_enters_its_first_cell() {
    let result = resolved(json!({
        "kind": "crossed_zones", "map_id": "yard", "max_crossings": 10,
        "path": [[0, 12.5, 1], [50, 12.5, 1]],
    }));
    let crossings = result["crossings"].as_array().unwrap();
    assert_eq!(crossings.len(), 1, "{crossings:?}");
    assert_eq!(crossings[0]["zone_id"], "web");
    assert_eq!(crossings[0]["distance"], json!(10.0));
    assert_eq!(crossings[0]["point"], json!([10.0, 12.5, 1.0]));
}

/// Placement inside a zone needs one box: a one-cell zone is one, a larger set isn't.
#[test]
fn placement_inside_a_cell_set_zone_needs_a_single_cell() {
    let placement = |zone: &str, origin: Json| {
        resolved(json!({
            "kind": "placement", "map_id": "yard", "moving_entity_id": "mover", "origin": origin,
            "exclude_entity_ids": [], "max_candidates": 50, "containing_zone_id": zone,
            "metadata_filter": {"key": "barrier", "value": "solid", "missing_matches": true},
        }))
    };
    let pit = placement("pit", json!([42.5, 42.5, 0]));
    assert_eq!(pit["supported"], true, "{pit}");
    assert_eq!(pit["found"], true, "{pit}");
    let web = placement("web", json!([12.5, 12.5, 0]));
    assert_eq!(web["supported"], false, "{web}");
    assert_eq!(web["reason"], "unsupported_geometry");
}
