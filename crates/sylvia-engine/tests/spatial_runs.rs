//! Replay every spatial call Python's tests make, against the frozen Python's own answers.
//!
//! Regenerate with `tests/vectors/generate_spatial_runs.py` (needs the snapshot's Python), on each
//! platform: float geometry goes through the platform C library in Python as in Rust. Each case
//! is one distinct call of `admit_spatial_scene`, `admit_spatial_query`, `admit_spatial_result`,
//! `mutate_spatial_scene` or `SpatialEngine.query` made while a listed test ran, with the test
//! files that made it. A scene argument is its payload, admitted again here (the generator keeps a
//! call only when that gives Python the same scene). Answers compare key-order and number-form
//! exact (`json_difference`).

use flate2::read::GzDecoder;
use serde_json::{json, Value as Json};
use std::io::Read;
use sylvia_base::testing::json_difference;
use sylvia_engine::spatial::{
    admit_spatial_query, admit_spatial_result, admit_spatial_scene, mutate_spatial_scene, SpatialEngine,
    SpatialError,
};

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

fn error(error: &SpatialError) -> Json {
    match error {
        SpatialError::Validation(refusal) => {
            json!({"error": ["SpatialValidationError", refusal.to_string(), refusal.code, refusal.path]})
        }
        SpatialError::Uncaught { error_type, message } => json!({"error": [error_type, message, null, null]}),
    }
}

fn answer<T>(result: Result<T, SpatialError>, payload: impl FnOnce(T) -> sylvia_base::JsonMap) -> Json {
    match result {
        Ok(value) => json!({"ok": Json::Object(payload(value))}),
        Err(refusal) => error(&refusal),
    }
}

/// What Rust answers for one recorded call.
fn run(op: &str, args: &[Json]) -> Json {
    if op == "admit_spatial_scene" {
        return answer(admit_spatial_scene(&args[0]), |scene| scene.as_payload());
    }
    let scene = admit_spatial_scene(&args[0]).expect("the recorded scene admits again, as in Python");
    match op {
        "admit_spatial_query" => answer(admit_spatial_query(&scene, &args[1]), |query| query.as_payload()),
        "admit_spatial_result" => {
            answer(admit_spatial_result(&scene, &args[1]), |result| result.as_payload())
        }
        "mutate_spatial_scene" => {
            answer(mutate_spatial_scene(&scene, &args[1]), |mutation| mutation.as_payload())
        }
        "engine_query" => {
            let mut engine = SpatialEngine::new(&args[0]).expect("an admitted scene starts an engine");
            answer(engine.query(&args[1], None), |result| result.as_payload())
        }
        other => panic!("unknown recorded operation {other}"),
    }
}

fn vectors() -> Json {
    #[cfg(windows)]
    let data = &include_bytes!("vectors/spatial_runs.windows.json.gz")[..];
    #[cfg(not(windows))]
    let data = &include_bytes!("vectors/spatial_runs.linux.json.gz")[..];
    let mut text = String::new();
    GzDecoder::new(data).read_to_string(&mut text).expect("a gzip of JSON");
    serde_json::from_str(&text).expect("valid JSON")
}

#[test]
fn every_recorded_spatial_call_answers_as_python() {
    let vectors = vectors();
    let shared = &vectors["shared"];
    let cases = vectors["cases"].as_array().unwrap();
    let (mut failures, mut not_searched) = (Vec::new(), Vec::new());
    for case in cases {
        let args = expand(&case["args"], shared);
        let wanted = expand(&case["out"], shared);
        let actual = run(case["op"].as_str().unwrap(), args.as_array().unwrap());
        // 0.4.1 searched for a way to a goal nothing can stand on; the engine now says "no way" after
        // the direct leg alone (difference `a-fallen-creature-is-walked-round`).
        if args[1]["kind"] == json!("circle_route") && actual["ok"]["tests"] == json!(1) {
            let mut searched = actual.clone();
            searched["ok"]["tests"] = wanted["ok"]["tests"].clone();
            searched["ok"]["truncated"] = wanted["ok"]["truncated"].clone();
            if actual["ok"]["found"] == json!(false)
                && actual != wanted
                && json_difference(&searched, &wanted).is_none()
            {
                not_searched.push(wanted["ok"]["truncated"].clone());
                continue;
            }
        }
        if let Some(difference) = json_difference(&actual, &wanted) {
            failures.push(format!(
                "{} {} (from {}): {difference}",
                case["op"].as_str().unwrap(),
                case["identity"].as_str().unwrap(),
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
        &failures[..failures.len().min(8)]
    );
    assert_eq!(not_searched, [json!(false)], "searches for such a goal, and whether each ran out");
}
