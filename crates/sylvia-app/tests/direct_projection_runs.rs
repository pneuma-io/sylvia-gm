//! The recorded result cards, activity labels and shot cues 0.4.1's tests projected themselves
//! (`vectors/direct_projection_runs.json.gz`), against sylvia_app::result_cards,
//! sylvia_app::result_card_admission and sylvia_engine::exec::shot_effects. The projections a
//! package mechanic makes are replayed with its whole outcome by `package_mechanic_runs`.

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
                // Recorded with 0.4.1's shipped runtimes and their declarations.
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
        // 0.4.1 refused a card at 17 summary rows. The card's own test below has the limit now.
        if kind == "card" && case["public_context"]["order"].as_array().is_some_and(|rows| rows.len() == 17) {
            continue;
        }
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

/// A card with `count` summary rows of its own, and one that reads as many from its result.
fn summary_of(count: usize) -> [(Json, Json); 2] {
    let rows: Vec<Json> =
        (0..count).map(|at| serde_json::json!({"label": format!("Row {at}"), "value": at})).collect();
    [
        (serde_json::json!({"version": 1, "title": "Tally", "summary": rows}), serde_json::json!({})),
        (
            serde_json::json!({"version": 1, "title": "Tally", "summary": {"path": "context.rows"}}),
            serde_json::json!({"rows": rows}),
        ),
    ]
}

/// The declaration's check and the card shown agree on how many summary rows a card holds.
#[test]
fn a_card_holds_24_summary_rows_and_one_more_is_refused_by_its_count() {
    let none = serde_json::Map::new();
    let shown = |(card, context): &(Json, Json)| {
        project_result_card(Some(card), &none, context.as_object().unwrap())
            .map(|card| card["summary"].as_array().unwrap().len())
    };
    let path = "$.tools.count_the_hold.metadata.result_card";
    for full in &summary_of(24) {
        assert!(validate_result_card_declaration(&full.0, path, None).is_ok());
        assert_eq!(shown(full), Some(24));
    }
    let [written, recorded] = summary_of(25);
    assert_eq!((shown(&written), shown(&recorded)), (None, None));
    let refused = validate_result_card_declaration(&written.0, path, None).unwrap_err();
    assert_eq!(refused.diagnostics.len(), 1);
    assert_eq!(refused.diagnostics[0].path.as_deref(), Some(format!("{path}.summary").as_str()));
    assert_eq!(refused.diagnostics[0].message, "This card has 25 summary rows; a card holds at most 24.");
}
