//! The test audit's recording of the result cards, activity labels and shot cues Python's tests
//! project themselves (`vectors/direct_projection_runs.json.gz`), against sylvia_app::result_cards,
//! sylvia_app::result_card_admission and sylvia_engine::exec::shot_effects.
//!
//! Regenerate with `tests/vectors/generate_direct_projection_runs.py --record` (needs the snapshot's
//! Python). The projections a package mechanic makes are replayed with its whole outcome by
//! `package_mechanic_runs`.

mod shipped;

use flate2::read::GzDecoder;
use serde_json::Value as Json;
use shipped::recorded;
use std::io::Read;
use sylvia_app::package_runtime::{validate_package_runtime, PackageRuntimeFailure};
use sylvia_app::result_card_admission::{validate_activity_label, validate_result_card_declaration};
use sylvia_app::result_cards::{project_activity_label, project_result_card};
use sylvia_domain::content::ContentShapeError;
use sylvia_engine::exec::shot_effects::project_shot_effect;

fn hex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

fn strings(value: &Json) -> Vec<String> {
    value.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_owned()).collect()
}

/// A recorded package admission: `validate_package_runtime` as the generator's `package_outcome`.
fn admission(case: &Json) -> Json {
    let data = match case.get("runtime_hex").and_then(Json::as_str) {
        Some(text) => hex(text),
        None => {
            let reference = &case["runtime"];
            if reference.get("riichi").is_some() {
                let catalog: Json =
                    serde_json::from_str(include_str!("vectors/catalog_tool_vectors.json")).unwrap();
                hex(catalog["riichi"]["runtime_hex"].as_str().unwrap())
            } else {
                // Python recorded these with 0.4.1's shipped runtimes and their declarations.
                std::fs::read(recorded(reference["source"].as_str().unwrap())).unwrap()
            }
        }
    };
    let declarations: Vec<sylvia_domain::package_library::ToolDeclaration> = case["declarations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| sylvia_domain::package_library::ToolDeclaration {
            name: value["name"].as_str().unwrap().into(),
            capability: value["capability"].as_str().unwrap().into(),
            input_schema: value["input_schema"].as_object().unwrap().clone(),
            state_predicates: Vec::new(),
            turn_statuses: strings(&value["turn_statuses"]),
            writers: strings(&value["writers"]),
        })
        .collect();
    match validate_package_runtime(case["package_id"].as_str().unwrap(), &declarations, &data[..]) {
        Ok(()) => serde_json::json!({"ok": true}),
        Err(PackageRuntimeFailure::Rejected(error)) => serde_json::json!({
            "raise": "PackageRuntimeError",
            "message": error.message,
            "diagnostics": error.diagnostics.iter().map(|item| Json::Object(item.as_payload())).collect::<Vec<_>>(),
        }),
        Err(PackageRuntimeFailure::Uncaught { class, message }) => {
            serde_json::json!({"raise": class, "message": message, "diagnostics": []})
        }
    }
}

/// An admission check's outcome as the generator records it.
fn admitted(result: Result<(), ContentShapeError>) -> Json {
    match result {
        Ok(()) => serde_json::json!({"ok": true}),
        Err(error) => serde_json::json!({"diagnostics": error.diagnostics.iter()
            .map(|item| Json::Object(item.as_payload())).collect::<Vec<_>>()}),
    }
}

#[test]
fn recorded_test_projections_match_python() {
    let mut text = String::new();
    GzDecoder::new(&include_bytes!("vectors/direct_projection_runs.json.gz")[..])
        .read_to_string(&mut text)
        .unwrap();
    let vectors: Json = serde_json::from_str(&text).unwrap();
    let cases = vectors["cases"].as_array().unwrap();
    assert!(cases.len() > 50);
    let mut failures = Vec::new();
    for case in cases {
        let kind = case["kind"].as_str().unwrap();
        let actual = if kind == "admission" {
            admission(case)
        } else if kind == "shot" {
            match case["request"].as_object() {
                Some(request) => {
                    project_shot_effect(request, &case["scene"]).map_or(Json::Null, Json::Object)
                }
                None => Json::Null,
            }
        } else if kind == "card" || kind == "label" {
            let declaration = match &case["declaration"] {
                Json::Null => None,
                other => Some(other),
            };
            let parameters = case["parameters"].as_object().unwrap();
            let context = case["public_context"].as_object().unwrap();
            if kind == "card" {
                project_result_card(declaration, parameters, context).map_or(Json::Null, Json::Object)
            } else {
                project_activity_label(declaration, parameters, context).map_or(Json::Null, Json::String)
            }
        } else {
            let path = case["path"].as_str().unwrap();
            if kind == "validate_card" {
                let names: Option<Vec<&str>> = case["tool_names"]
                    .as_array()
                    .map(|names| names.iter().map(|name| name.as_str().unwrap()).collect());
                admitted(validate_result_card_declaration(&case["value"], path, names.as_deref()))
            } else {
                admitted(validate_activity_label(&case["value"], path))
            }
        };
        let (a, w) =
            (serde_json::to_string(&actual).unwrap(), serde_json::to_string(&case["result"]).unwrap());
        if a != w {
            failures.push(format!("{} {}\n  python {w}\n  rust   {a}", case["kind"], case["tests"]));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} differ, first: {:#?}",
        failures.len(),
        cases.len(),
        &failures[..failures.len().min(6)]
    );
}
