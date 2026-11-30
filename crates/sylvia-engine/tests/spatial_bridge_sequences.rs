//! The spatial evidence tests of Python's `tests/test_spatial_runtime.py` (repeated reads, the
//! evidence limit, snapshot references, circle-overlap reuse), replayed step by step on
//! `MemoryStateBridge`: every answer, refusal and evidence count must be Python's.
//!
//! Regenerate with `tests/vectors/generate_spatial_bridge_sequences.py` (needs the snapshot's
//! Python).

use flate2::read::GzDecoder;
use serde_json::{json, Value as Json};
use std::io::Read;
use sylvia_engine::exec::bridge::json_safe;
use sylvia_engine::exec::{MemoryStateBridge, StateBridge};
use sylvia_engine::expr::value::Value;

fn dict(json: &Json) -> sylvia_engine::expr::value::Dict {
    match Value::from_json(json) {
        Value::Dict(map) => (*map).clone(),
        other => panic!("not a mapping: {other:?}"),
    }
}

#[test]
fn spatial_bridge_sequences_answer_as_python() {
    let mut text = String::new();
    GzDecoder::new(&include_bytes!("vectors/spatial_bridge_sequences.json.gz")[..])
        .read_to_string(&mut text)
        .unwrap();
    let vectors: Json = serde_json::from_str(&text).unwrap();
    let cases = vectors["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 5);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let mut bridge =
            MemoryStateBridge::new(case["namespace"].as_str().unwrap(), &dict(&case["values"]), None)
                .unwrap();
        let mut answers: Vec<Value> = Vec::new();
        for (index, (step, wanted)) in
            case["steps"].as_array().unwrap().iter().zip(case["records"].as_array().unwrap()).enumerate()
        {
            let scene = step["scene"].as_str().unwrap_or_default();
            let outcome = match step["op"].as_str().unwrap() {
                "query" => {
                    let snapshot = match step.get("snapshot") {
                        Some(reference) if reference.get("step").is_some() => {
                            answers[reference["step"].as_u64().unwrap() as usize].clone()
                        }
                        Some(other) => Value::from_json(other),
                        None => Value::None,
                    };
                    bridge.spatial_query(
                        scene,
                        step["operation"].as_str().unwrap(),
                        &Value::from_json(&step["query"]),
                        &snapshot,
                    )
                }
                "snapshot" => bridge.spatial_snapshot(scene),
                _ => bridge
                    .write_field("state", step["field"].as_str().unwrap(), Value::from_json(&step["value"]))
                    .map(|()| Value::None),
            };
            let mut record = match &outcome {
                Ok(answer) => json!({"answer": json_safe(answer).unwrap()}),
                Err(error) => json!({"raise": [error.class_name(), error.message()]}),
            };
            record["evidence"] = json!(bridge.spatial().evidence().len());
            assert_eq!(&record, wanted, "{name}, step {index}");
            answers.push(outcome.unwrap_or(Value::None));
        }
    }
}
