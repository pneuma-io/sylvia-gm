//! An area that starts on the map may reach past its edge; what is on the map is found.

use serde_json::{json, Value as Json};
use sylvia_engine::spatial::{
    admit_effect_area, admit_spatial_query, admit_spatial_scene, resolve_spatial_query, AdmittedSpatialScene,
};

/// Two bodies, `near` 3 ft and `far` 15 ft from the east edge of a 100 by 100 ft map.
fn scene(zones: Json) -> Result<AdmittedSpatialScene, String> {
    let body = |id: &str, x: f64| {
        json!({"id": id, "map_id": "field", "position": [x, 50, 0],
               "footprint": {"kind": "circle", "radius": 2.5}, "height": 5.5, "facing": [1, 0],
               "active": true, "movement": "blocking", "visibility": "opaque", "metadata": {}})
    };
    admit_spatial_scene(&json!({
        "format": 1,
        "map": {"id": "field", "revision": 1, "bounds": {"min": [0, 0, 0], "max": [100, 100, 30]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 30}]},
        "geometry": [], "entities": [body("near", 97.0), body("far", 85.0)], "zones": zones, "terrain": []
    }))
    .map_err(|error| format!("{error:?}"))
}

fn area(shape: Json) -> Json {
    json!({"kind": "area", "map_id": "field", "shape": shape, "include": ["entities"], "max_results": 16})
}

#[test]
fn a_cylinder_may_reach_past_the_edge() {
    let scene = scene(json!([])).unwrap();
    let query = area(json!({"kind": "cylinder", "center": [99, 50, 0], "radius": 5, "height": 40}));
    let admitted = admit_spatial_query(&scene, &query).expect("an area that starts on the map");
    let found = Json::Object(resolve_spatial_query(&scene, &admitted).unwrap());
    let ids: Vec<&Json> = found["results"].as_array().unwrap().iter().map(|row| &row["id"]).collect();
    assert_eq!(ids, [&json!("near")], "{found}");
}

#[test]
fn a_cylinder_that_starts_off_the_map_is_refused() {
    let scene = scene(json!([])).unwrap();
    for center in [json!([101, 50, 0]), json!([50, 50, 31])] {
        let query = area(json!({"kind": "cylinder", "center": center, "radius": 5, "height": 5}));
        assert!(admit_spatial_query(&scene, &query).is_err(), "{query}");
    }
}

#[test]
fn a_saved_zone_still_has_to_fit_the_map() {
    let zone = json!([{"id": "storm", "map_id": "field", "metadata": {},
        "shape": {"kind": "cylinder", "center": [99, 50, 0], "radius": 5, "height": 10}}]);
    let error = scene(zone).err().expect("a zone past the edge is refused");
    assert!(error.contains("Cylinder is outside map bounds"), "{error}");
}

/// What the map draws for a spell is held to the same edge as what the spell finds.
#[test]
fn the_area_drawn_for_a_spell_may_reach_past_the_edge() {
    let scene = scene(json!([])).unwrap();
    let storm = json!({"kind": "cylinder", "center": [99, 50, 0], "radius": 5, "height": 40});
    assert_eq!(admit_effect_area(&scene, &storm), Some(storm));
    for undrawn in [
        json!({"kind": "cylinder", "center": [101, 50, 0], "radius": 5, "height": 5}),
        json!({"kind": "box", "min": [95, 45, 0], "max": [105, 55, 10]}),
    ] {
        assert_eq!(admit_effect_area(&scene, &undrawn), None, "{undrawn}");
    }
}
