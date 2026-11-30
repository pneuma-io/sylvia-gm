//! Python test assertions the test audit (`docs/rust-port/test-audit/lane-2.md`) checks here
//! directly, where a recorded vector does not fit: each test names the Python test it answers,
//! and asserts what that test asserts.

use sylvia_base::pyyaml::{self, Data};
use sylvia_engine::ruleset::runtime_tables::load_runtime_tables;

fn text(value: &str) -> Data {
    Data::Str(value.into())
}

fn loaded(yaml: &str) -> Vec<(Data, Data)> {
    match pyyaml::load(yaml, pyyaml::Loader::C, pyyaml::Hooks::default()).unwrap().to_data().unwrap() {
        Some(Data::Dict(pairs)) => pairs,
        other => panic!("not a mapping: {other:?}"),
    }
}

/// `tests/test_runtime_content_definitions.py::test_authored_range_and_procedure_details_survive_runtime_loading`.
#[test]
fn authored_range_and_procedure_details_survive_runtime_loading() {
    let tables = load_runtime_tables(&loaded(
        "sylvia_gm_runtime: {format: 1, state_namespace: example.rules}
tools:
  reach: {range: {type: band, value: close}}
procedures:
  ready:
    trigger: on_ready
    description: Prepare play.
    narrative: {template: Ready.}
    steps: []
",
    ))
    .unwrap();
    let reach = &tables.tools.iter().find(|(name, _)| *name == text("reach")).unwrap().1;
    assert_eq!(reach.range, Data::Dict(vec![(text("type"), text("band")), (text("value"), text("close"))]));
    let ready = &tables.procedures.iter().find(|(name, _)| *name == text("ready")).unwrap().1;
    assert_eq!(ready.description, text("Prepare play."));
    assert_eq!(ready.narrative, Data::Dict(vec![(text("template"), text("Ready."))]));
}

/// `tests/test_result_presentation_completion.py`: a `default: null` and an empty `parameters` list
/// may be omitted (as `scripts/srd_runtime_defaults.py` compacts them) and the loaded tools are the
/// same.
#[test]
fn omitted_null_defaults_and_empty_parameter_lists_load_the_same_tools() {
    let tools = |yaml: &str| load_runtime_tables(&loaded(yaml)).unwrap().tools;
    assert_eq!(
        tools(
            "parameter_declarations:
  shared: {name: value, required: false, default: null}
tools:
  example:
    parameters: [shared, {name: other, required: false, default: null}]
    effects: []
"
        ),
        tools(
            "parameter_declarations:
  shared: {name: value, required: false}
tools:
  example:
    parameters: [shared, {name: other, required: false}]
    effects: []
"
        )
    );
    assert_eq!(
        tools("tools:\n  example:\n    parameters: []\n    effects: []\n"),
        tools("tools:\n  example:\n    effects: []\n")
    );
}

/// `tests/test_spatial_interface.py::test_shared_contract_contains_no_ruleset_specific_vocabulary`,
/// over the Rust spatial module: none of the words Python forbids, as whole words, any case.
#[test]
fn spatial_contract_contains_no_ruleset_specific_vocabulary() {
    const FORBIDDEN: [&str; 10] = [
        "firearm",
        "firearms",
        "dnd",
        "d20",
        "armor",
        "hit point",
        "hit points",
        "damage",
        "suppression",
        "hacking",
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/spatial");
    let mut source = String::new();
    for entry in std::fs::read_dir(&root).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "rs") {
            source.push_str(&std::fs::read_to_string(&path).unwrap().to_lowercase());
            source.push('\n');
        }
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    for word in FORBIDDEN {
        for (at, _) in source.match_indices(word) {
            let before = source[..at].chars().next_back();
            let after = source[at + word.len()..].chars().next();
            assert!(
                before.is_some_and(is_word) || after.is_some_and(is_word),
                "{word:?} in the spatial module near {:?}",
                &source[at.saturating_sub(40)..(at + word.len() + 40).min(source.len())]
            );
        }
    }
}

/// `tests/test_spatial_engine.py::test_ray_ending_on_a_negative_axis_corner_completes`, which runs
/// its query in a child process (so the recording cannot see it): both rays complete, quickly,
/// with Python's cells and no intersections. The scene and queries are the test's own.
#[test]
fn ray_ending_on_a_negative_axis_corner_completes() {
    let scene = serde_json::json!({"format": 1, "map": {"id": "spatial-fixture", "revision": 0,
        "bounds": {"min": [0, 0, 0], "max": [12, 8, 4]}, "grid": {"cell_size": 1, "unit": "m", "origin": [0, 0]},
        "layers": [{"id": "floor", "min_elevation": 0, "max_elevation": 4}]},
        "geometry": [], "entities": [], "zones": [], "terrain": []});
    for (origin, destination, cells) in [
        ([0, 1, 1], [2, 0, 1], serde_json::json!([[0, 1], [0, 0], [1, 0], [2, 0]])),
        ([2, 0, 1], [0, 1, 1], serde_json::json!([[2, 0], [1, 0], [0, 0], [0, 1]])),
    ] {
        let query = serde_json::json!({"kind": "ray", "map_id": "spatial-fixture", "origin": origin,
            "destination": destination, "include": ["geometry", "entities"], "max_intersections": 32});
        let mut engine = sylvia_engine::spatial::SpatialEngine::new(&scene).unwrap();
        let started = std::time::Instant::now();
        let payload = engine.query(&query, None).unwrap().as_payload();
        assert!(started.elapsed().as_secs_f64() < 2.0);
        assert_eq!(payload["cells"], cells);
        assert_eq!(payload["intersections"], serde_json::json!([]));
    }
}

/// `tests/test_spatial_engine.py::test_representative_tactical_map_path_query_stays_practical`: the
/// answer is in `spatial_runs`; this keeps the test's time bound (two seconds, a release-mode
/// query takes milliseconds) on its 100 by 100 map.
#[test]
fn representative_tactical_map_path_query_stays_practical() {
    let scene = serde_json::json!({"format": 1, "map": {"id": "spatial-fixture", "revision": 0,
        "bounds": {"min": [0, 0, 0], "max": [100, 100, 4]}, "grid": {"cell_size": 1, "unit": "m", "origin": [0, 0]},
        "layers": [{"id": "floor", "min_elevation": 0, "max_elevation": 4}]},
        "geometry": [], "entities": [], "zones": [], "terrain": []});
    let query = serde_json::json!({"kind": "path", "map_id": "spatial-fixture", "start": [0, 0], "goal": [99, 99],
        "allow_diagonal": true, "corner_policy": "forbid_cutting", "include_entities": false, "max_steps": 20000});
    let mut engine = sylvia_engine::spatial::SpatialEngine::new(&scene).unwrap();
    let started = std::time::Instant::now();
    let payload = engine.query(&query, None).unwrap().as_payload();
    assert!(started.elapsed().as_secs_f64() < 2.0);
    assert_eq!(payload["found"], serde_json::json!(true));
    assert_eq!(payload["cells"].as_array().unwrap().len(), 100);
}
