//! Compare sylvia_domain::yaml_bounds with the frozen Python's `validate_yaml_graph`, on graphs
//! parsed by `sylvia_base::yaml`, and before construction.
//!
//! Regenerate with `tests/vectors/generate_yaml_bounds_vectors.py` (needs the snapshot's Python).
//! 0.4.1 recorded each outcome for its two loaders, which agree; one reader answers both. A text
//! 0.4.1 could not compose is a syntax error here, whatever error class 0.4.1 named.

use serde_json::json;
use sylvia_base::json::{self, Dump};
use sylvia_base::yaml::{self, Options, YamlError};
use sylvia_base::Json;
use sylvia_domain::yaml_bounds::{validate_yaml_graph, YamlGraphLimits};

fn vectors() -> Json {
    json::loads(include_str!("vectors/yaml_bounds_vectors.json")).expect("vector file is valid JSON")
}

fn limits(spec: &Json) -> YamlGraphLimits {
    YamlGraphLimits {
        maximum_depth: spec["maximum_depth"].as_u64().unwrap() as usize,
        maximum_nodes: spec["maximum_nodes"].as_u64().unwrap() as usize,
        maximum_object_members: spec["maximum_object_members"].as_u64().map(|value| value as usize),
        count_mapping_keys: spec["count_mapping_keys"].as_bool().unwrap(),
    }
}

fn check(text: &str, limits: YamlGraphLimits) -> Json {
    let document = match yaml::parse(text) {
        Ok(document) => document,
        Err(YamlError::Syntax(_)) => return json!(["compose"]),
        Err(error) => panic!("{text:?}: {error}"),
    };
    let Some(root) = document.root else { return json!(["empty"]) };
    match validate_yaml_graph(&document.graph, root, limits) {
        Ok(()) => json!(["ok"]),
        Err(error) => json!(["YamlShapeError", error.0]),
    }
}

/// The generator's `BoundedLoader`: the "small-values" limits, then the base construction.
const SMALL_VALUES: YamlGraphLimits = YamlGraphLimits {
    maximum_depth: 4,
    maximum_nodes: 20,
    maximum_object_members: Some(3),
    count_mapping_keys: false,
};

/// The generator's `BoundedLoader`: the "small-values" limits, then the base construction.
fn load(text: &str) -> Json {
    let document = match yaml::parse(text) {
        Ok(document) => document,
        Err(YamlError::Syntax(_)) => return json!(["compose"]),
        Err(error) => panic!("{text:?}: {error}"),
    };
    if let Some(root) = document.root {
        if let Err(error) = validate_yaml_graph(&document.graph, root, SMALL_VALUES) {
            return json!(["YamlShapeError", error.0]);
        }
    }
    match document.construct(Options::default()) {
        Ok(loaded) => match loaded.to_json() {
            Ok(value) => json!(["ok", json::dumps(&value, Dump::DEFAULT)]),
            Err(_) => json!(["not JSON"]),
        },
        Err(error) => panic!("{text:?}: {error}"),
    }
}

/// 0.4.1's record with a compose failure's error class dropped.
fn without_class(record: &Json) -> Json {
    match record[0].as_str() {
        Some("compose" | "ParserError" | "ScannerError" | "ComposerError") => json!(["compose"]),
        _ => record.clone(),
    }
}

#[test]
fn yaml_graphs_are_bounded_like_python() {
    let vectors = vectors();
    let cases = vectors["cases"].as_array().unwrap();
    assert!(cases.len() > 150);
    let mut failures = Vec::new();
    let mut checked = 0;
    for case in cases {
        let text = case["text"].as_str().unwrap();
        for (key, expected) in case["outcomes"].as_object().unwrap() {
            let (_, name) = key.split_once('/').unwrap();
            let actual = check(text, limits(&vectors["limits"][name]));
            checked += 1;
            if actual != without_class(expected) {
                failures.push(format!("{key} {text:?}: python {expected}, rust {actual}"));
            }
        }
        if let Some(expected) = case.get("load") {
            let actual = load(text);
            checked += 1;
            if actual != without_class(expected) {
                failures.push(format!("load {text:?}: python {expected}, rust {actual}"));
            }
        }
    }
    let shown: Vec<String> = failures.iter().take(6).map(|f| f.chars().take(600).collect()).collect();
    assert!(failures.is_empty(), "{} of {checked} differ: {:#?}", failures.len(), shown);
}
