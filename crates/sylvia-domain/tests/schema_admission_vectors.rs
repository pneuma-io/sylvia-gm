//! Compare sylvia_domain::schema_admission and the rejection errors with the frozen Python.
//!
//! Regenerate with `tests/vectors/generate_schema_admission_vectors.py` (needs the snapshot's
//! Python). The shipped schemas are read from the Python owner's startup recording.

use serde_json::json;
use sylvia_base::json;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::schema_admission::{
    validate_json_schema, validate_json_value, validate_parameters, validate_references,
};
use sylvia_domain::{DomainError, DomainResult};

fn vectors() -> Json {
    json::loads(include_str!("vectors/schema_admission_vectors.json")).expect("vector file is valid JSON")
}

/// The generator's `shipped_schemas()` followed by its synthetic list.
fn sources(vectors: &Json) -> Vec<Json> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/shipped-0.4.1/recordings/windows/startup.recording.json"
    );
    let recording = json::loads(&std::fs::read_to_string(path).unwrap()).unwrap();
    let tables = &recording["database"]["tables"];
    let mut schemas: Vec<Json> = tables["package_tools"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["input_schema_json"]["$json"].clone())
        .collect();
    for row in tables["package_manifests"]["rows"].as_array().unwrap() {
        let record = &row["canonical_json"]["$json"];
        for artifact in record.get("participant_artifacts").and_then(Json::as_array).into_iter().flatten() {
            schemas.push(artifact["schema"].clone());
        }
        for state in record.get("state_schemas").and_then(Json::as_array).into_iter().flatten() {
            schemas.push(state["schema"].clone());
        }
    }
    schemas.extend(vectors["synthetic"].as_array().unwrap().iter().cloned());
    schemas
}

fn outcome(result: DomainResult<()>) -> Json {
    match result {
        Ok(()) => json!(["ok"]),
        Err(error) => {
            let mut row = vec![
                Json::from(error.python_class()),
                error.code().map(Json::from).unwrap_or(Json::Null),
                Json::from(error.message()),
                Json::Array(error.diagnostics().iter().map(|d| Json::Object(d.as_payload())).collect()),
            ];
            if let DomainError::Rejected { mechanics: Some(details), .. } = &error {
                row.push(json!({
                    "field_paths": details.field_paths,
                    "validation_issues": details.validation_issues.iter().map(|i| Json::Object(i.as_payload())).collect::<Vec<_>>(),
                    "state_changed": details.state_changed,
                    "refusal_reasons": details.refusal_reasons,
                }));
            }
            Json::Array(row)
        }
    }
}

fn step<'v>(node: &'v mut Json, part: &Json) -> &'v mut Json {
    match part {
        Json::String(key) => &mut node[key.as_str()],
        Json::Number(index) => &mut node[index.as_u64().unwrap() as usize],
        other => panic!("bad path part {other}"),
    }
}

fn apply(base: &Json, edits: &[Json]) -> Json {
    let mut document = base.clone();
    for edit in edits {
        let (op, path, value) = (edit[0].as_str().unwrap(), edit[1].as_array().unwrap(), &edit[2]);
        let Some((last, parents)) = path.split_last() else {
            document = value.clone();
            continue;
        };
        let mut parent = &mut document;
        for part in parents {
            parent = step(parent, part);
        }
        match (op, parent) {
            ("delete", Json::Object(map)) => {
                map.shift_remove(last.as_str().unwrap());
            }
            ("delete", Json::Array(items)) => {
                items.remove(last.as_u64().unwrap() as usize);
            }
            ("set", Json::Object(map)) => {
                map.insert(last.as_str().unwrap().to_owned(), value.clone());
            }
            ("set", Json::Array(items)) => items[last.as_u64().unwrap() as usize] = value.clone(),
            (other, _) => panic!("bad edit {other}"),
        }
    }
    document
}

#[test]
fn schema_admission_matches_python() {
    let vectors = vectors();
    let sources = sources(&vectors);
    let cases = vectors["cases"].as_array().unwrap();
    assert!(cases.len() > 500);
    let mut failures = Vec::new();
    let mut checks = 0;
    let participants = ["p-1", "p-2"];
    for case in cases {
        let schema =
            apply(&sources[case["source"].as_u64().unwrap() as usize], case["edits"].as_array().unwrap());
        let schema: &JsonMap = schema.as_object().expect("the generator keeps object schemas");
        let admitted = outcome(validate_json_schema(schema, "Schema"));
        if admitted != case["admission"] {
            failures.push(format!(
                "admission {} {}: python {}, rust {admitted}",
                case["source"], case["edits"], case["admission"]
            ));
            continue;
        }
        for check in case.get("checks").and_then(Json::as_array).into_iter().flatten() {
            checks += 1;
            let value = check["value"].as_object().unwrap();
            for (field, actual) in [
                ("parameters", outcome(validate_parameters(value, schema))),
                ("json_value", outcome(validate_json_value(&check["value"], schema, "Value"))),
                ("references", outcome(validate_references(value, schema, &participants))),
            ] {
                if actual != check[field] {
                    failures.push(format!(
                        "{field} {} on {}: python {}, rust {actual}",
                        case["source"], check["value"], check[field]
                    ));
                }
            }
        }
    }
    assert!(checks > 1000, "expected the full value corpus, got {checks}");
    assert!(
        failures.is_empty(),
        "{} differ, first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(3)]
    );
}

/// The generator's `EXPLICIT` schemas: listed values from the Python tests (duplicate items in a
/// bounded unique list; the schema-subset example; an undeclared keyword; a non-text description).
#[test]
fn explicit_schemas_match_python() {
    let vectors = vectors();
    let participants = ["p-1", "p-2"];
    let mut failures = Vec::new();
    let mut issues = Vec::new();
    for case in vectors["explicit"].as_array().unwrap() {
        let schema = case["schema"].as_object().unwrap();
        let admitted = outcome(validate_json_schema(schema, "Schema"));
        if admitted != case["admission"] {
            failures
                .push(format!("admission {}: python {}, rust {admitted}", case["schema"], case["admission"]));
            continue;
        }
        for check in case["checks"].as_array().unwrap() {
            let value = check["value"].as_object().unwrap();
            for (field, actual) in [
                ("parameters", outcome(validate_parameters(value, schema))),
                ("json_value", outcome(validate_json_value(&check["value"], schema, "Value"))),
                ("references", outcome(validate_references(value, schema, &participants))),
            ] {
                if actual != check[field] {
                    failures.push(format!(
                        "{field} on {}: python {}, rust {actual}",
                        check["value"], check[field]
                    ));
                }
                for issue in
                    actual.get(4).and_then(|row| row["validation_issues"].as_array()).into_iter().flatten()
                {
                    issues.push(issue["kind"].as_str().unwrap_or_default().to_owned());
                }
            }
        }
    }
    assert_eq!(vectors["explicit"].as_array().unwrap().len(), 5);
    assert!(failures.is_empty(), "{} differ: {failures:#?}", failures.len());
    for kind in ["too_few_items", "duplicate_items", "too_many_items"] {
        assert!(issues.iter().any(|issue| issue == kind), "no {kind} issue recorded");
    }
}

/// 0.4.1's word characters (Python's `str.isalnum()` or `_`), from the vectors' blocker list.
fn python_word(vectors: &Json, character: char) -> bool {
    let code = u32::from(character);
    vectors["named_input_blockers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|range| (range[0].as_u64().unwrap() as u32..=range[1].as_u64().unwrap() as u32).contains(&code))
}

/// Sylvia's word characters since #629 (`char::is_alphanumeric` or `_`): it also counts combining
/// marks with `Other_Alphabetic` (Indic vowel signs) and letters newer than Unicode 15.0
/// (`docs/rust-port/differences.md`, "Text and numbers").
fn sylvia_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// Whether `text` puts a character the two rules disagree on right before "input" or "Input".
fn changed_boundary(vectors: &Json, text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    chars.windows(2).any(|pair| {
        (pair[1] == 'i' || pair[1] == 'I') && python_word(vectors, pair[0]) != sylvia_word(pair[0])
    })
}

#[test]
fn rejection_constructors_match_python() {
    let vectors = vectors();
    let mut changed = 0;
    let strings =
        |v: &Json| v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_owned()).collect::<Vec<_>>();
    for case in vectors["rejections"].as_array().unwrap() {
        let built = if let Some(safe) = case.get("safe_reason") {
            DomainError::ruleset_precondition_rejected(safe.as_str().unwrap(), &strings(&case["reasons"]))
        } else {
            DomainError::mechanics_rejected(
                "m",
                "c",
                sylvia_domain::error::MechanicsDetails {
                    refusal_reasons: strings(&case["refusal_reasons"]),
                    ..Default::default()
                },
            )
        };
        // Python raises the rejection (or the ValueError from constructing it).
        let actual = outcome(Err(built.unwrap_or_else(|error| error)));
        let reasons = case.get("reasons").or(case.get("refusal_reasons")).map(strings).unwrap_or_default();
        if actual != case["outcome"] && reasons.iter().any(|reason| changed_boundary(&vectors, reason)) {
            changed += 1;
            continue;
        }
        assert_eq!(actual, case["outcome"], "{case}");
    }
    assert_eq!(changed, CHANGED_REJECTIONS, "rejections whose field paths follow the new word rule");
}

/// How many recorded cases and code points #629's word rule changes.
const CHANGED_REJECTIONS: usize = 1;
const CHANGED_NAMED_INPUTS: usize = 1;
// All gained (none lost): letters added after Unicode 15.0 (CJK extensions, Egyptian hieroglyphs,
// Tangut) and Other_Alphabetic marks.
const RECLASSIFIED: usize = 24_004;

#[test]
fn named_inputs_match_python_findall() {
    let vectors = vectors();
    let mut changed = 0;
    for case in vectors["named_inputs"].as_array().unwrap() {
        let text = case[0].as_str().unwrap();
        let actual = Json::from(sylvia_domain::error::named_inputs(text));
        if actual != case[1] && changed_boundary(&vectors, text) {
            changed += 1;
            continue;
        }
        assert_eq!(actual, case[1], "{case}");
    }
    assert_eq!(changed, CHANGED_NAMED_INPUTS, "texts whose names follow the new word rule");
    // Every code point before "input 'x'": Python's `\b` blocks the match exactly after a word
    // character (`str.isalnum()` or `_`). Surrogates are not characters in Rust.
    let blockers: Vec<(u32, u32)> = vectors["named_input_blockers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|range| (range[0].as_u64().unwrap() as u32, range[1].as_u64().unwrap() as u32))
        .collect();
    let mut differ = Vec::new();
    let mut reclassified = 0;
    for code in 0..=0x10FFFFu32 {
        let Some(c) = char::from_u32(code) else { continue };
        let python = blockers.iter().any(|(start, end)| (*start..=*end).contains(&code));
        reclassified += usize::from(python != sylvia_word(c));
        let blocked = sylvia_domain::error::named_inputs(&format!("{c}input 'x'")).is_empty();
        if blocked != sylvia_word(c) {
            differ.push(code);
        }
    }
    assert_eq!(reclassified, RECLASSIFIED, "code points whose word class changed in #629");
    assert!(
        differ.is_empty(),
        "{} code points differ, first {:x?}",
        differ.len(),
        &differ[..differ.len().min(8)]
    );
}
