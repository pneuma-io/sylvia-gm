//! A sweep from a given point: a later stretch of a way through the air can be looked at before the body
//! has moved at all.

use serde_json::{json, Value as Json};
use sylvia_engine::spatial::{
    admit_spatial_query, admit_spatial_result, admit_spatial_scene, resolve_spatial_query,
    AdmittedSpatialScene,
};

/// One body at `position`, and a table 1.5 ft high from x 10 to 11.
fn scene(position: [f64; 3]) -> AdmittedSpatialScene {
    admit_spatial_scene(&json!({
        "format": 1,
        "map": {"id": "field", "revision": 1, "bounds": {"min": [0, 0, 0], "max": [100, 100, 30]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 30}]},
        "geometry": [{"id": "table", "map_id": "field", "active": true, "movement": "blocking",
                      "visibility": "opaque", "volume": {"kind": "box", "min": [10, 0, 0], "max": [11, 20, 1.5]},
                      "destroyed": {"active": false, "movement": "passable", "visibility": "clear"},
                      "metadata": {}}],
        "entities": [{"id": "mover", "map_id": "field", "position": position,
                      "footprint": {"kind": "circle", "radius": 2.5}, "height": 5.5, "facing": [1, 0],
                      "active": true, "movement": "blocking", "visibility": "opaque", "metadata": {}}],
        "zones": [], "terrain": []
    }))
    .expect("an admissible scene")
}

fn sweep(scene: &AdmittedSpatialScene, start: Option<[f64; 3]>, end: [f64; 3]) -> Json {
    let mut query = json!({"kind": "sweep", "map_id": "field", "moving_entity_id": "mover",
                           "destination": end, "include_entities": false});
    if let Some(start) = start {
        query["start"] = json!(start);
    }
    let query = admit_spatial_query(scene, &query).expect("an admissible query");
    let result = Json::Object(resolve_spatial_query(scene, &query).expect("a resolved query"));
    admit_spatial_result(scene, &result).expect("the result admits");
    result
}

#[test]
fn a_sweep_from_a_given_point_answers_as_if_the_body_stood_there() {
    let on_the_ground = scene([5.0, 10.0, 0.0]);
    for (from, to) in [([5.0, 10.0, 2.0], [16.0, 10.0, 2.0]), ([5.0, 10.0, 1.0], [16.0, 10.0, 1.0])] {
        let asked = sweep(&on_the_ground, Some(from), to);
        let there = sweep(&scene(from), None, to);
        for key in ["supported", "clear", "distance", "blockers", "reason"] {
            assert_eq!(asked[key], there[key], "{from:?}: {key}");
        }
    }
    // Over the table at 2 ft, into it at 1 ft.
    assert_eq!(sweep(&on_the_ground, Some([5.0, 10.0, 2.0]), [16.0, 10.0, 2.0])["clear"], json!(true));
    assert_eq!(sweep(&on_the_ground, Some([5.0, 10.0, 1.0]), [16.0, 10.0, 1.0])["reason"], json!("blocked"));
    // Without a start it still begins where the body is.
    assert_eq!(sweep(&on_the_ground, None, [16.0, 10.0, 0.0])["reason"], json!("blocked"));
}

#[test]
fn a_sweep_that_starts_off_the_map_is_not_clear() {
    let result = sweep(&scene([5.0, 10.0, 0.0]), Some([5.0, 10.0, 40.0]), [16.0, 10.0, 2.0]);
    assert_eq!((&result["clear"], &result["reason"]), (&json!(false), &json!("out_of_bounds")), "{result}");
}

/// The Ruleset check of a sweep whose `start` is `value` (YAML).
fn findings(start: &str) -> Vec<String> {
    let text = format!(
        "- spatial_query:\n    scene: state.spatial_scene\n    operation: sweep\n    query:\n      \
         map_id: '{{map}}'\n      moving_entity_id: '{{mover}}'\n      destination: '{{destination}}'\n      \
         include_entities: false{start}\n  store_as: _way\n"
    );
    let effects = sylvia_base::yaml::load(&text, sylvia_base::yaml::Options::default())
        .expect("YAML")
        .to_data()
        .expect("not recursive")
        .expect("a list");
    let sylvia_base::yaml::Data::List(effects) = effects else { panic!("a list") };
    sylvia_engine::ruleset::validate_effects("leap", &effects).expect("checked").into_iter().collect()
}

#[test]
fn a_ruleset_may_give_a_sweep_its_starting_point() {
    assert_eq!(findings(""), Vec::<String>::new());
    assert_eq!(findings("\n      start: '{above}'"), Vec::<String>::new());
    assert_eq!(
        findings("\n      start: here"),
        ["Tool 'leap': effect 0 spatial_query start must contain three coordinates"]
    );
}
