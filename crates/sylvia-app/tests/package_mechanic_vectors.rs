//! Compare sylvia-app::package_mechanic (`materialize_package_mechanic` and its mechanic) and
//! sylvia-app::result_cards with the frozen Python.
//!
//! Regenerate with `tests/vectors/generate_package_mechanic_vectors.py` (needs the snapshot's
//! Python). A `pending` record is where Python reached a spatial effect: the port must stop there
//! with `MechanicFailure::PortPending` naming that effect, through every nested call, procedure
//! and catch-all.

mod mechanic_common;

use mechanic_common::{hex, record, Runtimes};
use serde_json::Value as Json;
use std::path::Path;

fn compare(name: &str, actual: &Json, wanted: &Json, failures: &mut Vec<String>) {
    let mut wanted = wanted.clone();
    for key in
        ["name", "package_id", "package_version", "package_sha256", "declaration", "runtime", "context"]
    {
        wanted.as_object_mut().unwrap().shift_remove(key);
    }
    if let (Some(effect), Some(message)) =
        (wanted.get("pending").and_then(Json::as_str), actual.get("pending").and_then(Json::as_str))
    {
        if message != format!("not yet ported: the '{effect}' effect (lane 2's spatial effect handlers)") {
            failures.push(format!("{name}: python reached '{effect}', rust {message}"));
        }
        return;
    }
    let (a, w) = (serde_json::to_string(actual).unwrap(), serde_json::to_string(&wanted).unwrap());
    if a != w {
        failures.push(format!("{name}\n  python {w}\n  rust   {a}"));
    }
}

#[test]
fn package_mechanics_run_as_python() {
    let vectors: Json =
        serde_json::from_str(include_str!("vectors/package_mechanic_vectors.json")).expect("valid JSON");
    let catalog: Json =
        serde_json::from_str(include_str!("vectors/catalog_tool_vectors.json")).expect("valid JSON");
    let runtimes = Runtimes {
        documents: vectors["documents"].as_object().unwrap(),
        states: &vectors["states"],
        riichi: hex(catalog["riichi"]["runtime_hex"].as_str().unwrap()),
        root: Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
    };
    let mut failures = Vec::new();
    let cases = vectors["cases"].as_array().unwrap();
    for case in cases {
        compare(case["name"].as_str().unwrap(), &record(case, &runtimes), case, &mut failures);
    }
    let inputs = vectors["recorded_inputs"].as_array().unwrap();
    let recorded = vectors["recorded"].as_array().unwrap();
    assert_eq!(inputs.len(), recorded.len());
    for (index, (input, wanted)) in inputs.iter().zip(recorded).enumerate() {
        let name = format!(
            "recorded {index} {} {}",
            input["package_id"].as_str().unwrap(),
            input["declaration"]["name"]
        );
        compare(&name, &record(input, &runtimes), wanted, &mut failures);
    }
    assert!(cases.len() > 100);
    assert!(
        failures.is_empty(),
        "{} of {} differ, first: {:#?}",
        failures.len(),
        cases.len() + inputs.len(),
        &failures[..failures.len().min(6)]
    );
}
