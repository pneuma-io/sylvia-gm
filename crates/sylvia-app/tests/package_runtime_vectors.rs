//! Compare sylvia_app::package_runtime::validate_package_runtime with the frozen Python.
//!
//! Regenerate with `tests/vectors/generate_package_runtime_vectors.py` (needs the snapshot's
//! Python). The SRD Lite runtime is 0.4.1's, as recorded (the frozen copy in
//! `tests/fixtures/shipped-0.4.1`); the signal-and-static fixture is read from the repository.

mod intended;

use serde_json::{json, Value as Json};
use sylvia_app::package_runtime::{
    package_tool_description, validate_package_runtime, PackageRuntimeFailure, PACKAGE_RUNTIME_BYTE_LIMIT,
};
use sylvia_app::player_actions::parse_player_controls;
use sylvia_base::testing::{assert_same_json, json_difference};
use sylvia_base::yaml::{self, Data};
use sylvia_domain::package_library::ToolDeclaration;
use sylvia_engine::ruleset::model::{
    check_ruleset_file, coerce_bool, coerce_int, coerce_int_or_float_or_none, coerce_str, ModelRefusal,
};
use sylvia_engine::ruleset::parameter_declarations::resolve_parameter_declarations;
use sylvia_engine::ruleset::runtime_tables::load_runtime_tables;

const SRD_LITE: &[u8] =
    include_bytes!("../../../tests/fixtures/shipped-0.4.1/rulesets/srd-lite/runtime/ruleset.yaml");
const FIXTURE: &[u8] =
    include_bytes!("../../../tests/fixtures/rulesets/signal-and-static/runtime/ruleset.yaml");

fn vectors() -> Json {
    serde_json::from_str(include_str!("vectors/package_runtime_vectors.json")).expect("valid JSON")
}

fn declarations(list: &Json) -> Vec<ToolDeclaration> {
    let strings =
        |value: &Json| value.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_owned()).collect();
    list.as_array()
        .unwrap()
        .iter()
        .map(|item| ToolDeclaration {
            name: item["name"].as_str().unwrap().to_owned(),
            capability: item["capability"].as_str().unwrap().to_owned(),
            input_schema: item["input_schema"].as_object().unwrap().clone(),
            state_predicates: Vec::new(),
            turn_statuses: strings(&item["turn_statuses"]),
            writers: strings(&item["writers"]),
        })
        .collect()
}

fn outcome(package_id: &str, declarations: &[ToolDeclaration], runtime: &[u8]) -> Json {
    match validate_package_runtime(package_id, declarations, runtime) {
        Ok(()) => json!({"ok": true}),
        Err(PackageRuntimeFailure::Rejected(error)) => json!({
            "raise": "PackageRuntimeError",
            "message": error.message,
            "diagnostics": error.diagnostics.iter().map(|item| Json::Object(item.as_payload())).collect::<Vec<_>>(),
        }),
        Err(PackageRuntimeFailure::Uncaught { class, message }) => {
            json!({"raise": class, "message": message, "diagnostics": []})
        }
    }
}

/// The execution parse, through `package_tool_description` (`_parse_runtime(authoring=False)`,
/// then the declaration check).
fn execution(package_id: &str, declaration: &ToolDeclaration, runtime: &[u8]) -> Json {
    match package_tool_description(package_id, declaration, runtime) {
        Ok(text) => json!({"ok": text}),
        Err(PackageRuntimeFailure::Rejected(error)) => json!({
            "raise": "PackageRuntimeError",
            "message": error.message,
            "diagnostics": error.diagnostics.iter().map(|item| Json::Object(item.as_payload())).collect::<Vec<_>>(),
        }),
        Err(PackageRuntimeFailure::Uncaught { class, message }) => {
            json!({"raise": class, "message": message, "diagnostics": []})
        }
    }
}

fn runtime_bytes(case: &Json) -> Vec<u8> {
    match case.get("runtime_hex").and_then(Json::as_str) {
        Some(hex) => {
            (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
        }
        None => case["runtime"].as_str().unwrap().as_bytes().to_vec(),
    }
}

#[test]
fn shipped_runtimes_validate_as_python() {
    let vectors = vectors();
    for case in vectors["shipped"].as_array().unwrap() {
        let bytes = match case.get("source").and_then(Json::as_str) {
            Some("rulesets/srd-lite/runtime/ruleset.yaml") => SRD_LITE.to_vec(),
            Some("tests/fixtures/rulesets/signal-and-static/runtime/ruleset.yaml") => FIXTURE.to_vec(),
            Some(other) => panic!("unknown source {other}"),
            None => runtime_bytes(case),
        };
        let package_id = case["package_id"].as_str().unwrap();
        assert_same_json(
            &outcome(package_id, &declarations(&case["declarations"]), &bytes),
            &case["result"],
            package_id,
        );
    }
}

/// Whether the runtime holds a YAML type Sylvia refuses at load (#625, differences.md row Y2:
/// a date, binary data, a set, an omap or pairs). 0.4.1 refused such a runtime as "contains a
/// non-JSON value"; the loader now refuses it first, as invalid YAML.
fn holds_refused_yaml_type(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else { return false };
    sylvia_base::yaml::load(text, sylvia_base::yaml::Options::default())
        .is_err_and(|error| error.to_string().contains("quote the value to keep it as text"))
}

/// Whether the runtime holds a YAML value the reader can't build (D47): a wrongly spelled
/// `!!bool`, `!!int` or `!!float`, or an integer outside i64.
fn holds_unbuildable_yaml_value(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else { return false };
    let Ok(document) = sylvia_base::yaml::parse(text) else { return false };
    matches!(
        document.construct(sylvia_base::yaml::Options::default()),
        Err(sylvia_base::yaml::YamlError::Value(_))
    )
}

#[test]
fn every_case_validates_as_python() {
    let vectors = vectors();
    let package_id = vectors["package_id"].as_str().unwrap();
    let sets: Vec<Vec<ToolDeclaration>> =
        vectors["declarations"].as_array().unwrap().iter().map(declarations).collect();
    let cases = vectors["cases"].as_array().unwrap();
    assert!(cases.len() > 1900, "expected the full corpus");
    let mut failures = Vec::new();
    let mut refused_types = 0;
    let mut unbuilt_values = 0;
    for (index, case) in cases.iter().enumerate() {
        let set = &sets[case["declarations"].as_u64().unwrap() as usize];
        let actual = outcome(package_id, set, &runtime_bytes(case));
        let refused_type = holds_refused_yaml_type(&runtime_bytes(case));
        refused_types += usize::from(refused_type);
        // 0.4.1 refused every other such runtime itself (a graph limit first, or invalid YAML).
        let unbuilt = holds_unbuildable_yaml_value(&runtime_bytes(case))
            && !refused_type
            && case["result"]["raise"] != "PackageRuntimeError";
        unbuilt_values += usize::from(unbuilt && case.get("wide_int") != Some(&json!(true)));
        let invalid = json!({"raise": "PackageRuntimeError", "message": "Package runtime YAML is invalid", "diagnostics": []});
        // `differences.md` row 5: the YAML loader refuses an integer outside i64; row Y2: and the
        // YAML types Sylvia does not read; D47: and a value it can't build, which 0.4.1 let escape
        // as an internal error (`!!bool maybe`, a `KeyError`).
        let wanted = if case.get("wide_int") == Some(&json!(true)) || refused_type || unbuilt {
            invalid
        } else {
            case["result"].clone()
        };
        // Changed on purpose since values are read by type (#628): a runtime Python's validator
        // crashed on (`unhashable type`) is refused as an invalid executable layer (VE1), one whose
        // tool's `metadata.category` is `false` or `[]` is refused (VE2), and a runtime `format`
        // that is not the integer 1 does not match its manifest (VP1).
        let wanted = intended::expected("package_runtime", &format!("{index} result"), &actual, &wanted);
        if json_difference(&actual, &wanted).is_some() {
            failures.push(format!("case {index}: python {wanted}\n  rust {actual}"));
        }
        if let Some(python) = case.get("execution") {
            let actual = execution(package_id, &sets[0][0], &runtime_bytes(case));
            let wanted = if case.get("wide_int") == Some(&json!(true)) || refused_type || unbuilt {
                wanted
            } else {
                python.clone()
            };
            let wanted =
                intended::expected("package_runtime", &format!("{index} execution"), &actual, &wanted);
            if json_difference(&actual, &wanted).is_some() {
                failures.push(format!("case {index} execution: python {wanted}\n  rust {actual}"));
            }
        }
    }
    // A date (case 64), binary data (65) and a set (66), which 0.4.1 refused as non-JSON, and an
    // impossible `!!timestamp` (70), which it already refused as invalid YAML.
    assert_eq!(refused_types, 4, "runtimes holding a YAML type Sylvia refuses");
    // Case 76's `!!bool maybe`.
    assert_eq!(unbuilt_values, 1, "runtimes holding a YAML value Sylvia can't build");
    intended::assert_all_met("package_runtime", 0);
    assert!(
        failures.is_empty(),
        "{} of {} differ, first: {:#?}",
        failures.len(),
        cases.len(),
        &failures[..failures.len().min(6)]
    );
}

#[test]
fn pydantic_conversions_match_python() {
    let vectors = vectors();
    let values = vectors["coercion"]["values"].as_array().unwrap();
    let fields = &vectors["coercion"]["fields"];
    let mut failures = Vec::new();
    for (index, value) in values.iter().enumerate() {
        let wanted = |field: &str| &fields[field][index];
        let checks = [
            (
                "str",
                coerce_str(value).map_or(json!({"ok": false}), |text| json!({"ok": true, "value": text})),
            ),
            (
                "bool",
                coerce_bool(value).map_or(json!({"ok": false}), |flag| json!({"ok": true, "value": flag})),
            ),
            (
                "int",
                coerce_int(value)
                    .map_or(json!({"ok": false}), |int| json!({"ok": true, "value": int.to_string()})),
            ),
            ("number", json!({"ok": coerce_int_or_float_or_none(value)})),
            (
                "str_list",
                match value {
                    Json::Array(items) if items.iter().all(Json::is_string) => {
                        json!({"ok": true, "value": value})
                    }
                    _ => json!({"ok": false}),
                },
            ),
        ];
        for (field, actual) in checks {
            if json_difference(&actual, wanted(field)).is_some() {
                failures.push(format!("{field} {value}: python {} rust {actual}", wanted(field)));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn ruleset_file_model_matches_python() {
    let vectors = vectors();
    let cases = vectors["models"].as_array().unwrap();
    assert!(cases.len() >= 1500);
    let mut failures = Vec::new();
    for case in cases {
        let actual = match check_ruleset_file(&case["document"]) {
            Ok(()) => "ok",
            Err(ModelRefusal::Invalid) => "invalid",
            Err(ModelRefusal::CrossReference) => "cross_reference",
        };
        if actual != case["result"] {
            failures.push(format!("python {} rust {actual}: {}", case["result"], case["document"]));
        }
    }
    let kinds = |kind: &str| cases.iter().filter(|case| case["result"] == kind).count();
    assert!(kinds("ok") > 100 && kinds("invalid") > 100 && kinds("cross_reference") > 5);
    assert!(
        failures.is_empty(),
        "{} differ, first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(6)]
    );
}

#[test]
fn player_controls_parse_as_python() {
    let vectors = vectors();
    let cases = vectors["controls"].as_array().unwrap();
    assert!(cases.len() >= 800);
    let object =
        |value: &Option<serde_json::Map<String, Json>>| value.clone().map_or(Json::Null, Json::Object);
    let list = |items: &[serde_json::Map<String, Json>]| {
        Json::Array(items.iter().cloned().map(Json::Object).collect())
    };
    let mut failures = Vec::new();
    for case in cases {
        let value = &case["value"];
        let policy = parse_player_controls(if value.is_null() { None } else { Some(value) });
        let actual = json!({
            "confirmation": policy.confirmation, "response": policy.response, "preview": object(&policy.preview),
            "actor_parameter": policy.actor_parameter, "checks": list(&policy.checks), "queries": list(&policy.queries),
            "calculations": list(&policy.calculations), "map_preview": object(&policy.map_preview),
            "available": policy.available, "preflight": policy.preflight, "preflight_path": object(&policy.preflight_path),
        });
        if json_difference(&actual, &case["result"]).is_some() {
            failures.push(format!("{value}\n  python {}\n  rust {actual}", case["result"]));
        }
    }
    assert!(
        failures.is_empty(),
        "{} differ, first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(4)]
    );
}

#[test]
fn permanently_refused_tools_match_python() {
    let vectors = vectors();
    for case in vectors["tables"].as_array().unwrap() {
        let text = serde_json::to_string(&case["document"]).unwrap();
        let data = sylvia_base::yaml::load(&text, sylvia_base::yaml::Options::default())
            .unwrap()
            .to_data()
            .unwrap()
            .unwrap();
        let tables = load_runtime_tables(data.as_dict().unwrap()).unwrap();
        let mut refused: Vec<String> =
            tables.permanently_refused.iter().map(|name| name.as_str().unwrap().to_owned()).collect();
        refused.sort();
        assert_eq!(json!(refused), case["refused"], "{}", case["document"]["tools"]);
    }
}

/// The byte limit is checked first, so a runtime one byte over refuses without being read.
#[test]
fn oversized_runtime_is_refused_before_parsing() {
    let bytes = vec![b'#'; PACKAGE_RUNTIME_BYTE_LIMIT + 1];
    assert_eq!(
        outcome("x", &[], &bytes),
        json!({"raise": "PackageRuntimeError", "message": "Package runtime exceeds the byte limit", "diagnostics": []})
    );
}

/// The package runtime's node cap (`differences.md` D34, `ledger/port-differences.md` row 76):
/// admission counts the nodes of the runtime with its parameter declarations resolved, and
/// admits at most 600,000 (0.4.1 admitted at most 501,000). The signal-and-static fixture is
/// padded with a `narrative` list to exactly the cap, then to one node more.
#[test]
fn a_runtime_at_the_node_cap_is_admitted_and_one_node_more_is_refused() {
    const CAP: usize = 600_000;
    let vectors = vectors();
    let fixture = vectors["shipped"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["source"] == "tests/fixtures/rulesets/signal-and-static/runtime/ruleset.yaml")
        .expect("the fixture's recorded declarations");
    let package_id = fixture["package_id"].as_str().unwrap();
    let set = declarations(&fixture["declarations"]);
    let text = std::str::from_utf8(FIXTURE).unwrap();
    assert_eq!(text.matches("\nnarrative: {}\n").count(), 1, "the fixture's empty narrative");
    let padded = |items: usize| {
        let list = vec!["1"; items].join(", ");
        text.replace("\nnarrative: {}\n", &format!("\nnarrative:\n  filler: [{list}]\n")).into_bytes()
    };
    // Counted as admission counts: every value once, mapping keys not at all.
    fn count(value: &Data) -> usize {
        1 + match value {
            Data::Dict(pairs) => pairs.iter().map(|(_, child)| count(child)).sum(),
            Data::List(items) | Data::Tuple(items) => items.iter().map(count).sum(),
            _ => 0,
        }
    }
    let resolved_nodes = |bytes: &[u8]| {
        let text = std::str::from_utf8(bytes).unwrap();
        let loaded = yaml::load(text, yaml::Options::default()).expect("valid YAML");
        let Some(Data::Dict(pairs)) = loaded.to_data().expect("a tree") else { panic!("a mapping") };
        count(&Data::Dict(resolve_parameter_declarations(&pairs).expect("valid declarations")))
    };
    let empty = resolved_nodes(&padded(0));
    let at_cap = padded(CAP - empty);
    assert_eq!(resolved_nodes(&at_cap), CAP);
    assert_eq!(outcome(package_id, &set, &at_cap), json!({"ok": true}));
    // The fixture declares no parameters, so its source graph has as many nodes as the resolved
    // runtime, and the source graph check (the same cap, before construction) refuses it first.
    let over = padded(CAP - empty + 1);
    assert_eq!(resolved_nodes(&over), CAP + 1);
    assert_eq!(
        outcome(package_id, &set, &over),
        json!({"raise": "PackageRuntimeError", "message": "YAML expansion exceeds the supported node limit", "diagnostics": []})
    );
}
