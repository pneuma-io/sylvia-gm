//! Compare sylvia_app::ruleset_source with 0.4.1's `compile_ruleset_source`.
//!
//! The Riichi Mahjong source is the one 0.4.1 shipped, read from its frozen copy.

use serde_json::json;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_base::hash::sha256_hex;
use sylvia_base::json::{self, Dump};
use sylvia_base::{yaml, Json};
use sylvia_domain::error::DomainError;
use sylvia_domain::package_library::canonical_json_bytes;

mod shipped;
use shipped::recorded;

const VECTORS: &str = include_str!("vectors/ruleset_source_vectors.json");

fn step<'a>(value: &'a mut Json, part: &Json) -> &'a mut Json {
    match part {
        Json::String(key) => value.get_mut(key.as_str()).unwrap(),
        index => value.get_mut(index.as_u64().unwrap() as usize).unwrap(),
    }
}

/// The generator's `apply(document, edits)`.
fn apply(document: &Json, edits: &Json) -> Json {
    let mut document = document.clone();
    for edit in edits.as_array().into_iter().flatten() {
        let (op, path, value) = (edit[0].as_str().unwrap(), edit[1].as_array().unwrap(), &edit[2]);
        let mut parent = &mut document;
        for part in &path[..path.len() - 1] {
            parent = step(parent, part);
        }
        let last = &path[path.len() - 1];
        match (op, last) {
            ("delete", Json::String(key)) => {
                parent.as_object_mut().unwrap().shift_remove(key.as_str());
            }
            ("delete", index) => {
                parent.as_array_mut().unwrap().remove(index.as_u64().unwrap() as usize);
            }
            ("append", _) => step(parent, last).as_array_mut().unwrap().push(value.clone()),
            (_, Json::String(key)) => {
                parent.as_object_mut().unwrap().insert(key.clone(), value.clone());
            }
            (_, index) => *step(parent, index) = value.clone(),
        }
    }
    document
}

fn key_order(value: &Json) -> Json {
    let mut order = Vec::new();
    let mut pending = vec![value];
    while let Some(item) = pending.pop() {
        match item {
            Json::Object(map) => {
                order.push(Json::Array(map.keys().map(|key| Json::from(key.as_str())).collect()));
                pending.extend(map.values().rev());
            }
            Json::Array(items) => pending.extend(items.iter().rev()),
            _ => {}
        }
    }
    Json::Array(order)
}

fn error_outcome(error: &DomainError) -> Json {
    let diagnostics: Vec<Json> =
        error.diagnostics().iter().map(|item| Json::Object(item.as_payload())).collect();
    json!([error.python_class(), error.message(), diagnostics, error.code()])
}

/// How a Ruleset makes and levels characters is written in its source as in its runtime.
#[test]
fn character_building_reaches_the_runtime_as_written() {
    let mut source = json::loads(VECTORS).unwrap()["small"].clone();
    let building = serde_json::json!({
        "participant_kind": "sailor",
        "creation": {"choices": [{"id": "name", "label": "Name", "pick": "text", "into": "name"}], "apply": "sign_on"},
    });
    source["character_building"] = building.clone();
    let compiled = compile_ruleset_source(json::dumps(&source, Dump::DEFAULT).as_bytes()).unwrap();
    let mut payloads = compiled.draft.payloads.iter();
    let (_, runtime) = payloads.find(|(path, _)| path == "runtime/ruleset.yaml").unwrap();
    let runtime = yaml::safe_load(std::str::from_utf8(runtime).unwrap()).unwrap().to_json().unwrap();
    assert_eq!(runtime["character_building"], building);
}

/// An author never writes the feature: a source with the section compiles to a package that
/// requires it, and one without the section to a package that doesn't.
#[test]
fn a_source_that_builds_characters_requires_the_feature() {
    let requires = |source: &Json| {
        let compiled = compile_ruleset_source(json::dumps(source, Dump::DEFAULT).as_bytes()).unwrap();
        let features = compiled.draft.record["compatibility"]["requires"].as_array().unwrap().clone();
        features.contains(&Json::from("character_building.v1"))
    };
    let mut source = json::loads(VECTORS).unwrap()["small"].clone();
    assert!(!requires(&source));
    source["character_building"] =
        serde_json::json!({"participant_kind": "sailor", "creation": {"choices": [], "apply": "sign_on"}});
    assert!(requires(&source));
}

#[test]
fn ruleset_source_matches_python() {
    let vectors = json::loads(VECTORS).unwrap();
    let riichi_bytes = std::fs::read(recorded(vectors["riichi"].as_str().unwrap())).unwrap();
    let riichi = yaml::safe_load(std::str::from_utf8(&riichi_bytes).unwrap()).unwrap().to_json().unwrap();
    let small = &vectors["small"];
    let mut failures = Vec::new();
    let cases = vectors["cases"].as_array().unwrap();
    for case in cases {
        let spec = &case["source"];
        let source: Vec<u8> = if spec.get("riichi").is_some() {
            riichi_bytes.clone()
        } else if let Some(edits) = spec.get("riichi_edits") {
            json::dumps(&apply(&riichi, edits), Dump::DEFAULT).into_bytes()
        } else if let Some(edits) = spec.get("small_edits") {
            json::dumps(&apply(small, edits), Dump::DEFAULT).into_bytes()
        } else if let Some(text) = spec.get("latin1") {
            text.as_str().unwrap().chars().map(|c| u8::try_from(u32::from(c)).unwrap()).collect()
        } else {
            spec["text"].as_str().unwrap().as_bytes().to_vec()
        };
        let result = compile_ruleset_source(&source);
        if case.get("row").is_some() {
            // An integer beyond i64 is refused while the YAML is read (`differences.md`).
            let refused = matches!(&result, Err(error)
                if error.diagnostics().first().is_some_and(|item| item.code == "ruleset_source_yaml_invalid"));
            if !refused {
                failures.push(format!("row 5 {spec}: rust {result:?}"));
            }
            continue;
        }
        let actual = match result {
            Ok(compiled) => {
                let draft = compiled.draft;
                let record = Json::Object(draft.record);
                let payloads: Vec<Json> = draft
                    .payloads
                    .iter()
                    .map(|(path, data)| json!([path, sha256_hex(data), data.len()]))
                    .collect();
                let mut result = json!({
                    "record": sha256_hex(canonical_json_bytes(&record)),
                    "record_order": sha256_hex(canonical_json_bytes(&key_order(&record))),
                    "payloads": payloads,
                    "features": compiled.required_engine_features,
                    "format_version": draft.format_version,
                });
                if spec.get("show").is_some_and(|show| show == &Json::Bool(true)) {
                    let runtime =
                        &draft.payloads.iter().find(|(path, _)| path == "runtime/ruleset.yaml").unwrap().1;
                    result["runtime_yaml"] = Json::from(String::from_utf8(runtime.clone()).unwrap());
                }
                json!(["ok", result])
            }
            Err(error) => error_outcome(&error),
        };
        if actual != case["outcome"] {
            let shown = spec.to_string();
            failures.push(format!(
                "{}: python {}, rust {actual}",
                &shown[..shown.len().min(160)],
                case["outcome"]
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} differ: {:#?}",
        failures.len(),
        cases.len(),
        &failures[..failures.len().min(6)]
    );
}
