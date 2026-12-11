//! Replay every package mechanic context Python's package-rules tests reach, against the frozen
//! Python's own record of each.
//!
//! Regenerate with `tests/vectors/generate_package_mechanic_runs.py` (needs the snapshot's Python;
//! `--record` reruns the tests). Each case is one distinct context a mechanic received while a
//! test listed in `vectors/package_mechanic_runs.tests.txt` ran, the authority's own calls
//! included, with the test files that reached it. Python ran it on its own in a fresh mechanic,
//! with set iteration sorted and `shuffle` keeping order, as here
//! (`with_identity_shuffle_for_vectors`). Large values are kept once in the file's `shared` table.

mod mechanic_common;

use flate2::read::GzDecoder;
use mechanic_common::{record, Runtimes};
use serde_json::Value as Json;
use std::io::Read;
use std::path::Path;

/// A value with every `{"__shared__": key}` replaced by its shared value, at any depth.
fn expand(value: &Json, shared: &Json) -> Json {
    match value {
        Json::Object(map) if map.len() == 1 && map.contains_key("__shared__") => {
            expand(&shared[map["__shared__"].as_str().unwrap()], shared)
        }
        Json::Object(map) => {
            Json::Object(map.iter().map(|(key, item)| (key.clone(), expand(item, shared))).collect())
        }
        Json::Array(items) => Json::Array(items.iter().map(|item| expand(item, shared)).collect()),
        other => other.clone(),
    }
}

fn known_runtime(digest: &str, catalog: &Json) -> Json {
    let srd = std::fs::read(mechanic_common::shipped::recorded("rulesets/srd-lite/runtime/ruleset.yaml"))
        .expect("SRD Lite's runtime");
    let hex = |bytes: &[u8]| -> String {
        sylvia_base::hash::sha256(bytes).iter().map(|b| format!("{b:02x}")).collect()
    };
    let riichi = mechanic_common::hex(catalog["riichi"]["runtime_hex"].as_str().unwrap());
    let fixture = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rulesets/signal-and-static/runtime/ruleset.yaml"),
    )
    .expect("the conformance fixture");
    if digest == hex(&srd) {
        serde_json::json!({"source": "rulesets/srd-lite/runtime/ruleset.yaml"})
    } else if digest == hex(&riichi) {
        serde_json::json!({"riichi": true})
    } else if digest == hex(&fixture) {
        serde_json::json!({"source": "tests/fixtures/rulesets/signal-and-static/runtime/ruleset.yaml"})
    } else {
        serde_json::json!({"document": digest})
    }
}

#[test]
fn every_recorded_package_mechanic_context_runs_as_python() {
    let mut text = String::new();
    GzDecoder::new(&include_bytes!("vectors/package_mechanic_runs.json.gz")[..])
        .read_to_string(&mut text)
        .expect("a gzip of JSON");
    let vectors: Json = serde_json::from_str(&text).expect("valid JSON");
    let catalog: Json =
        serde_json::from_str(include_str!("vectors/catalog_tool_vectors.json")).expect("valid JSON");
    let runtimes = Runtimes {
        documents: vectors["runtimes"].as_object().unwrap(),
        states: &Json::Null,
        riichi: mechanic_common::hex(catalog["riichi"]["runtime_hex"].as_str().unwrap()),
    };
    let shared = &vectors["shared"];
    let cases = vectors["cases"].as_array().unwrap();
    // The records were made on Windows. Geometry goes through the platform C library in Python as
    // in Rust, so elsewhere the few outcomes that differ are Python's own, recorded on Linux.
    #[cfg(windows)]
    let overrides = Json::Null;
    #[cfg(not(windows))]
    let overrides: Json =
        serde_json::from_str(include_str!("vectors/package_mechanic_runs.linux-overrides.json"))
            .expect("valid JSON");
    // Where the engine now differs from these records on purpose (a port difference row), on every
    // platform.
    let differences: Json =
        serde_json::from_str(include_str!("vectors/package_mechanic_runs.port-differences.json"))
            .expect("valid JSON");
    let mut known = std::collections::HashMap::new();
    let mut failures = Vec::new();
    for case in cases {
        let digest = case["runtime_sha256"].as_str().unwrap();
        let runtime =
            known.entry(digest.to_owned()).or_insert_with(|| known_runtime(digest, &catalog)).clone();
        let mut input = serde_json::Map::new();
        for key in ["package_id", "package_version", "package_sha256"] {
            input.insert(key.into(), case[key].clone());
        }
        input.insert("declaration".into(), expand(&case["declaration"], shared));
        input.insert("runtime".into(), runtime);
        input.insert("context".into(), expand(&case["context"], shared));
        let name = input["declaration"]["name"].clone();
        let actual = record(&Json::Object(input), &runtimes);
        let identity = case["identity"].as_str().unwrap();
        let wanted = differences["records"]
            .get(identity)
            .or_else(|| overrides["records"].get(identity))
            .unwrap_or(&case["record"]);
        let (a, w) = (serde_json::to_string(&actual).unwrap(), serde_json::to_string(wanted).unwrap());
        if a != w {
            failures.push(format!(
                "{} {} (from {})\n  python {w}\n  rust   {a}",
                case["identity"].as_str().unwrap(),
                name,
                case["tests"]
            ));
        }
    }
    assert!(!cases.is_empty());
    assert!(
        failures.is_empty(),
        "{} of {} differ, first: {:#?}",
        failures.len(),
        cases.len(),
        &failures[..failures.len().min(6)]
    );
}
