//! Compare sylvia-app::tactical_grid's projections and selection binding, sylvia-app::piece_table
//! and sylvia-app::map_segment_preview with 0.4.1's recorded answers.

use serde_json::{json, Value as Json};
use std::collections::BTreeSet;
use std::io::Read;
use sylvia_app::map_segment_preview::segment_preview;
use sylvia_app::piece_table::{project_piece_table, resolve_piece_action_parameters};
use sylvia_app::result_cards::project_result_card;
use sylvia_app::tactical_grid::{
    coordinate_actor_reference, project_coordinate_map, project_tactical_grid,
    resolve_tactical_action_parameters, StatePaths,
};
use sylvia_base::testing::json_difference;

const VECTORS: &str = include_str!("vectors/tactical_surface_vectors.json");

/// A stored value with each `{"$doc": digest}` reference, at any depth, replaced by its document.
fn loaded(value: &Json, documents: &Json) -> Json {
    match value {
        Json::Object(map) if map.len() == 1 && map.contains_key("$doc") => {
            loaded(&documents[map["$doc"].as_str().unwrap()], documents)
        }
        Json::Object(map) => {
            Json::Object(map.iter().map(|(key, item)| (key.clone(), loaded(item, documents))).collect())
        }
        Json::Array(items) => Json::Array(items.iter().map(|item| loaded(item, documents)).collect()),
        other => other.clone(),
    }
}

fn ok<T: Into<Json>>(value: T) -> Json {
    json!({"ok": value.into()})
}

/// A case's `state_paths`: where its value holds the campaign's frozen state.
fn state_paths(value: &Json) -> StatePaths {
    let path =
        |path: &Json| path.as_array().unwrap().iter().map(|key| key.as_str().unwrap().to_owned()).collect();
    StatePaths::from_paths(value.as_array().unwrap().iter().map(path).collect())
}

fn ids(value: &Json) -> BTreeSet<String> {
    value.as_array().unwrap().iter().map(|item| item.as_str().unwrap().to_owned()).collect()
}

fn run(case: &Json, documents: &Json) -> Json {
    let arguments: serde_json::Map<String, Json> = case["arguments"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(key, value)| (key.clone(), loaded(value, documents)))
        .collect();
    let null = Json::Null;
    let arg = |name: &str| arguments.get(name).unwrap_or(&null);
    let object = |name: &str| arg(name).as_object().expect("an object argument");
    let error = |class: &str, message: String| json!({"error": [class, message]});
    match case["function"].as_str().unwrap() {
        "grid" => match project_tactical_grid(arg("value")) {
            Ok(value) => ok(value),
            Err(e) => error(e.python_class(), e.to_string()),
        },
        "coordinate" => match project_coordinate_map(
            arg("value"),
            arg("actor_reference").as_str(),
            &state_paths(arg("state_paths")),
        ) {
            Ok(value) => ok(value),
            Err(e) => error(e.python_class(), e.to_string()),
        },
        "actor_reference" => match coordinate_actor_reference(arg("actions")) {
            Ok(value) => ok(value),
            Err(e) => error(e.python_class(), e.to_string()),
        },
        "tactical" => {
            let scene = arg("authoritative_scene");
            match resolve_tactical_action_parameters(
                object("action"),
                arg("selection"),
                object("projection"),
                Some(scene),
            ) {
                Ok(value) => ok(value),
                Err(e) => error(e.python_class(), e.to_string()),
            }
        }
        "piece_table" => {
            match project_piece_table(arg("value"), &ids(arg("viewer_ids")), &ids(arg("action_ids"))) {
                Ok(value) => ok(value),
                Err(e) => error(e.python_class(), e.to_string()),
            }
        }
        "piece_action" => {
            match resolve_piece_action_parameters(
                object("action"),
                arg("selection"),
                object("projected_table"),
            ) {
                Ok(value) => ok(value),
                Err(e) => error(e.python_class(), e.to_string()),
            }
        }
        "segment" => match segment_preview(object("surface"), arg("data"), arg("selection")) {
            Ok(value) => ok(value),
            Err(e) => error(e.python_class(), e.to_string()),
        },
        other => panic!("unknown function {other}"),
    }
}

fn unpacked(recording: &[u8]) -> Json {
    let mut text = String::new();
    flate2::read::GzDecoder::new(recording).read_to_string(&mut text).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// What a case should answer now: 0.4.1's recording, except that a segment preview's card has the parts
/// the page asks of every card, reads a whole distance as a whole number and says the distance alone,
/// without the action's name or a bare count of contacts
/// (`docs/rust-port/differences/distance-shows-before-queue.md`).
fn wanted(case: &Json) -> Json {
    let mut expected = case["expected"].clone();
    if case["function"] != "segment" {
        return expected;
    }
    if let Some(card) = expected.pointer_mut("/ok/preview").filter(|card| !card.is_null()) {
        assert_eq!(card["summary"][0]["label"], "Distance");
        let recorded = card["summary"][0]["value"].as_str().unwrap().to_owned();
        let distance = recorded.replace(".0 ", " ");
        *card = json!({
            "version": 1, "summary": [{"label": "Distance", "value": distance, "emphasis": false}],
            "details": [], "footprint": "compact", "actions": [],
        });
    }
    expected
}

#[test]
fn tactical_surfaces_match_python() {
    let vectors: Json = serde_json::from_str(VECTORS).unwrap();
    let documents = &vectors["documents"];
    let cases = vectors["cases"].as_array().unwrap();
    assert!(cases.len() > 1500, "the vector file is complete");
    assert!(
        cases.iter().any(|case| case["label"].as_str().unwrap().starts_with("recorded ")),
        "recorded calls are kept"
    );
    let mut failures = Vec::new();
    for case in cases {
        let actual = run(case, documents);
        if let Some(at) = json_difference(&actual, &wanted(case)) {
            failures.push(format!("{}: {at}", case["label"]));
        }
    }
    let shown: Vec<String> =
        failures.iter().take(25).map(|failure| failure.chars().take(1500).collect()).collect();
    assert!(failures.is_empty(), "{} of {} cases differ:\n{}", failures.len(), cases.len(), shown.join("\n"));
}

/// The test audit's recording (`tactical_surface_runs.json.gz`): every distinct call 0.4.1's tests
/// made of these functions, with the tests that made it.
#[test]
fn recorded_test_calls_match_python() {
    let vectors = unpacked(include_bytes!("vectors/tactical_surface_runs.json.gz"));
    let documents = &vectors["documents"];
    let cases = vectors["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    let mut failures = Vec::new();
    for case in cases {
        let actual = run(case, documents);
        if let Some(at) = json_difference(&actual, &wanted(case)) {
            failures.push(format!("{} ({}): {at}", case["label"], case["tests"]));
        }
    }
    let shown: Vec<String> =
        failures.iter().take(25).map(|failure| failure.chars().take(1500).collect()).collect();
    assert!(failures.is_empty(), "{} of {} cases differ:\n{}", failures.len(), cases.len(), shown.join("\n"));
}

/// The cards `tests/frontend_preview_cards.test.cjs` puts to the page's own check. The app makes a
/// preview card in two ways, a map's segment preview and a declared card, so the file holds both: what
/// each makes now of every recorded call. `SYLVIA_WRITE_PREVIEW_CARDS=1` writes the file instead.
#[test]
fn the_page_test_reads_the_cards_the_app_makes() {
    let tactical: Json = serde_json::from_str(VECTORS).unwrap();
    let recorded = unpacked(include_bytes!("vectors/tactical_surface_runs.json.gz"));
    let declared = unpacked(include_bytes!("vectors/direct_projection_runs.json.gz"));
    let mut segment = BTreeSet::new();
    for vectors in [&tactical, &recorded] {
        for case in vectors["cases"].as_array().unwrap().iter().filter(|case| case["function"] == "segment") {
            if let Some(card) = run(case, &vectors["documents"]).pointer("/ok/preview") {
                segment.insert(card.to_string());
            }
        }
    }
    let cards = declared["cases"].as_array().unwrap().iter().filter(|case| case["kind"] == "card");
    let declared: BTreeSet<String> = cards
        .filter_map(|case| {
            let object = |name: &str| case[name].as_object().unwrap();
            project_result_card(Some(&case["declaration"]), object("parameters"), object("public_context"))
        })
        .map(|card| Json::Object(card).to_string())
        .collect();
    assert!(!segment.is_empty() && !declared.is_empty());
    let lines = |cards: BTreeSet<String>| cards.into_iter().collect::<Vec<_>>().join(",\n");
    let made = format!("{{\"segment\":[\n{}\n],\n\"declared\":[\n{}\n]}}\n", lines(segment), lines(declared));
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/preview_cards.json");
    if std::env::var_os("SYLVIA_WRITE_PREVIEW_CARDS").is_some() {
        std::fs::write(path, made).unwrap();
        return;
    }
    let kept = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    assert!(
        kept == made,
        "the app's preview cards changed: run this test with SYLVIA_WRITE_PREVIEW_CARDS=1, then the page test"
    );
}

/// The player is told that an area they see is difficult terrain, and nothing else its rules hold.
#[test]
fn a_displayed_area_says_that_it_is_difficult_terrain() {
    let zone = |id: &str, metadata: Json| {
        json!({"id": id, "map_id": "yard", "metadata": metadata,
               "shape": {"kind": "box", "min": [0, 0, 0], "max": [10, 10, 5]}})
    };
    let player = json!({"label": "Mud", "kind": "terrain"});
    let scene = json!({
        "format": 1,
        "map": {"id": "yard", "revision": 0, "bounds": {"min": [0, 0, 0], "max": [50, 50, 20]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 20}]},
        "geometry": [], "entities": [], "terrain": [],
        "zones": [zone("mud", json!({"difficult": true, "source_spell": "secret", "player": player})),
                  zone("mist", json!({"player": player})),
                  zone("unseen", json!({"difficult": true}))],
    });
    let shown = project_tactical_grid(&json!({"scene": scene})).unwrap();
    let zones = shown["zones"].as_array().unwrap();
    let facts: Vec<_> = zones.iter().map(|zone| (zone["id"].as_str().unwrap(), &zone["difficult"])).collect();
    assert_eq!(facts, [("mud", &Json::Bool(true)), ("mist", &Json::Null)]);
    assert!(zones.iter().all(|zone| zone.get("metadata").is_none()));
}
