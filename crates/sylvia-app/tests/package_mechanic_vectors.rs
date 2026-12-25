//! Compare sylvia-app::package_mechanic (`materialize_package_mechanic` and its mechanic) and
//! sylvia-app::result_cards with 0.4.1's recorded answers.

mod mechanic_common;

use mechanic_common::{hex, record, Runtimes};
use serde_json::Value as Json;

fn compare(name: &str, actual: &Json, wanted: &Json, failures: &mut Vec<String>) {
    let mut wanted = wanted.clone();
    for key in
        ["name", "package_id", "package_version", "package_sha256", "declaration", "runtime", "context"]
    {
        wanted.as_object_mut().unwrap().shift_remove(key);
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
    };
    // Where the engine now differs from these records on purpose (a port difference row), by
    // `case <index>` or `recorded <index>`.
    let differences: Json =
        serde_json::from_str(include_str!("vectors/package_mechanic_vectors.port-differences.json"))
            .expect("valid JSON");
    let mut failures = Vec::new();
    let cases = vectors["cases"].as_array().unwrap();
    let inputs = vectors["recorded_inputs"].as_array().unwrap();
    for key in differences["records"].as_object().unwrap().keys() {
        let named = |prefix: &str, count: usize| {
            key.strip_prefix(prefix)
                .and_then(|index| index.parse::<usize>().ok())
                .is_some_and(|index| index < count)
        };
        assert!(named("case ", cases.len()) || named("recorded ", inputs.len()), "{key} names no case");
    }
    for (index, case) in cases.iter().enumerate() {
        let wanted = differences["records"].get(format!("case {index}")).unwrap_or(case);
        compare(case["name"].as_str().unwrap(), &record(case, &runtimes), wanted, &mut failures);
    }
    let recorded = vectors["recorded"].as_array().unwrap();
    assert_eq!(inputs.len(), recorded.len());
    for (index, (input, wanted)) in inputs.iter().zip(recorded).enumerate() {
        let name = format!(
            "recorded {index} {} {}",
            input["package_id"].as_str().unwrap(),
            input["declaration"]["name"]
        );
        let wanted = differences["records"].get(format!("recorded {index}")).unwrap_or(wanted);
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
