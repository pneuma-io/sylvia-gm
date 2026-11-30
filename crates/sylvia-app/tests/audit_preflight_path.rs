//! `spatial_preview::project_preflight_path` against Python (lane 1 test audit, P10:
//! `tests/vectors/audit_preflight_path_vectors.json`, written by
//! `generate_audit_preflight_path_vectors.py` from `tests/test_srd_movement_preview_route.py`'s
//! own routes): a route at the 1,024-point bound keeps only the drawing's closed public fields;
//! 1,025 points, a non-finite or out-of-bounds point, a truncated or unfound route and an invalid
//! cost are refused. Python's `ValueError` is Rust's `Unavailable`.
//!
//! A non-finite number (`{"$float": ...}` in the vectors) cannot be a JSON value in Rust, so it
//! reaches `project_preflight_path` as what the owner would hold for it: no number (`null`).

use sylvia_app::spatial_preview::project_preflight_path;
use sylvia_base::{pyjson, Json};

fn vectors() -> Json {
    pyjson::loads(include_str!("vectors/audit_preflight_path_vectors.json"))
        .expect("vector file is valid JSON")
}

fn rust_value(value: &Json) -> Json {
    match value {
        Json::Object(map) if map.len() == 1 && map.contains_key("$float") => Json::Null,
        Json::Object(map) => {
            Json::Object(map.iter().map(|(key, item)| (key.clone(), rust_value(item))).collect())
        }
        Json::Array(items) => Json::Array(items.iter().map(rust_value).collect()),
        other => other.clone(),
    }
}

#[test]
fn preflight_drawings_match_python() {
    let vectors = vectors();
    let cases = vectors["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 12);
    let mut failures = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let route = rust_value(&case["route"]);
        let cost = rust_value(&case["cost"]);
        let scene = case["scene"].as_object().unwrap();
        let cost = match &cost {
            Json::Number(_) => Some(&cost),
            Json::Bool(_) | Json::Null => None,
            other => panic!("unexpected cost {other}"),
        };
        let actual = match project_preflight_path(route.as_object(), cost, scene) {
            Ok(drawing) => serde_json::json!(["ok", Json::Object(drawing)]),
            Err(_) => serde_json::json!(["ValueError"]),
        };
        let expected = match case["outcome"][0].as_str().unwrap() {
            "ok" => case["outcome"].clone(),
            class => serde_json::json!([class]),
        };
        if actual != expected {
            failures.push(format!("case {index}: python {expected}, rust {actual}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
