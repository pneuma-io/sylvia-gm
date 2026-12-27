//! Compare sylvia_engine::ruleset's validators with the frozen Python reference.
//!
//! Regenerate with `tests/vectors/generate_ruleset_validation_vectors.py` (needs the snapshot's
//! Python). Each case is YAML text, loaded here with `sylvia_base::yaml` as PyYAML's
//! `CSafeLoader` loads it in Python; the shipped SRD Lite runtime and the test fixture are read
//! from the repository itself.
//!
//! Two YAML changes of #625 (`docs/rust-port/differences.md`, "YAML") are stated here, not hidden:
//! a document holding binary data, a date, a set, an omap or pairs no longer loads with `load`,
//! as Ruleset sources and package runtimes are read (Sylvia refuses the type with "quote the value
//! to keep it as text"), so the validator never sees it; and `validate_ruleset`'s "YAML syntax
//! error: ..." carries libyaml's wording for a broken document. (`validate_ruleset` itself reads
//! with `safe_load`, which builds those types, as before; only tests call it.)
//!
//! And one more (`differences.md` D47): every YAML failure is one `validate_ruleset` finding in
//! Sylvia's words, "YAML syntax error: ..." or "YAML value error: ...", where 0.4.1 raised a
//! `ValueError` for some (`!!int x`, an impossible date).

use serde_json::{json, Value as Json};
use sha2::{Digest, Sha256};
use sylvia_base::testing::{assert_same_json, json_difference};
use sylvia_base::yaml::{self, Data};
use sylvia_engine::ruleset::authoring_shape::runtime_authoring_shape_errors;
use sylvia_engine::ruleset::authoring_shape::{
    COMPATIBILITY_EFFECT_HANDLERS, EFFECT_BODY_FIELDS, NEUTRAL_EFFECT_HANDLERS, SCALAR_EFFECT_BODIES,
};
use sylvia_engine::ruleset::data_ops::repr;
use sylvia_engine::ruleset::schema_validator::{VALID_EFFECT_KEYS, VALID_PARAM_TYPES, VALID_TRIGGERS};
use sylvia_engine::ruleset::{
    resolve_parameter_declarations, validate_effects, validate_ruleset, validate_ruleset_data,
    RulesetTextError,
};
use sylvia_engine::EngineError;

/// The SRD Lite runtime 0.4.1 shipped, which the record describes (parity on 0.4.1's inputs:
/// docs/rust-port/comparison-tool.md, "Re-recording a behaviour vector").
const SRD_LITE: &str =
    include_str!("../../../tests/fixtures/shipped-0.4.1/rulesets/srd-lite/runtime/ruleset.yaml");
/// The SRD Lite runtime that ships now.
const SHIPPED_SRD_LITE: &str = include_str!("../../../rulesets/srd-lite/runtime/ruleset.yaml");
const FIXTURE: &str = include_str!("../../../tests/fixtures/rulesets/signal-and-static/runtime/ruleset.yaml");

fn vectors() -> Json {
    serde_json::from_str(include_str!("vectors/ruleset_validation_vectors.json")).expect("valid JSON")
}

fn outcome<T: serde::Serialize>(result: Result<T, EngineError>) -> Json {
    match result {
        Ok(value) => json!({"ok": value}),
        Err(error) => json!({"raise": error.kind.name(), "message": error.message}),
    }
}

/// `validate_ruleset(text)` as the vectors record it.
fn text_outcome(text: &str) -> Json {
    match validate_ruleset(text) {
        Ok(errors) => json!({"ok": errors}),
        Err(RulesetTextError::Validation(error)) => {
            json!({"raise": error.kind.name(), "message": error.message})
        }
        Err(RulesetTextError::Recursive) => json!("recursive"),
    }
}

/// The refusal of a YAML type Sylvia does not read (#625).
const REFUSED_TYPE: &str = "quote the value to keep it as text";

/// Whether `actual` is `expected` up to the YAML changes: a refused type (Y2), the wording of
/// a YAML finding, or a YAML `ValueError` 0.4.1 raised that is a finding now (D47).
fn same_but_yaml_wording(actual: &Json, expected: &Json) -> bool {
    let finding = |outcome: &Json| {
        outcome["ok"]
            .as_array()
            .filter(|errors| errors.len() == 1)
            .and_then(|errors| errors[0].as_str())
            .filter(|message| {
                message.starts_with("YAML syntax error: ") || message.starts_with("YAML value error: ")
            })
            .map(str::to_owned)
    };
    match (finding(actual), finding(expected)) {
        (Some(_), Some(_)) => true,
        (Some(message), None) => message.contains(REFUSED_TYPE) || expected["raise"] == "ValueError",
        _ => false,
    }
}

/// Everything the vectors record for one document. `None` also for a document that holds a
/// type Sylvia refuses (#625); [`every_mutated_ruleset_validates_as_python`] counts those.
/// The outcomes of one mutated document, with the keys `expected` records; `None` for a document
/// Sylvia refuses to load (#625).
fn actual_outcome(text: &str, expected: &Json) -> Option<Json> {
    let loaded = match yaml::load(text, yaml::Options::default()) {
        Ok(loaded) => loaded,
        Err(error) if error.to_string().contains(REFUSED_TYPE) => return None,
        Err(error) => panic!("the generator wrote loadable YAML: {error:?}"),
    };
    let data = loaded.to_data().expect("not recursive").unwrap_or(Data::None);
    let mut actual = json!({
        "validate": outcome(validate_ruleset_data(&data)),
        "shape": outcome(runtime_authoring_shape_errors(&data)
            .map(|pairs| pairs.into_iter().map(|(path, message)| vec![path, message]).collect::<Vec<_>>())),
    });
    let effects = match &data {
        Data::Dict(_) => match data.get_str("tools") {
            Some(Data::Dict(tools)) => {
                tools.iter().find_map(|(_, tool)| match (tool, tool.get_str("effects")) {
                    (Data::Dict(_), Some(Data::List(effects))) => Some(effects.clone()),
                    _ => None,
                })
            }
            _ => None,
        },
        _ => None,
    };
    if let Some(effects) = effects {
        actual["character_effects"] = outcome(validate_effects("character_validation", &effects));
    }
    if let Data::Dict(pairs) = &data {
        if data.get_str("parameter_declarations").is_some() {
            actual["resolved"] = match resolve_parameter_declarations(pairs) {
                Ok(resolved) => json!({"ok": hex::encode(Sha256::digest(repr(&Data::Dict(resolved))))}),
                Err(error) => json!({"raise": "ParameterDeclarationError", "message": error.message}),
            };
        }
    }
    if expected.get("validate_text").is_some() {
        actual["validate_text"] = text_outcome(text);
    }
    Some(actual)
}

/// The cases whose outcome changed on purpose since the validator reads authored values by type
/// (#628, `differences.md` rows VE1 and VE2): `vectors/intended_628.json`, each entry
/// `{"case": index, "row": "VE…", "now": {outcome key: outcome}}`. The recorded vectors stay
/// Python's.
fn intended() -> Vec<(usize, Json)> {
    let entries: Json = serde_json::from_str(include_str!("vectors/intended_628.json")).unwrap();
    entries
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            assert!(entry["row"].as_str().unwrap().starts_with("VE"), "a sylvia-engine row");
            (entry["case"].as_u64().unwrap() as usize, entry["now"].clone())
        })
        .collect()
}

fn check(text: &str, expected: &Json) -> Option<String> {
    let actual = actual_outcome(text, expected)?;
    let mut wanted = expected.clone();
    for key in ["text", "source", "tests"] {
        wanted.as_object_mut().unwrap().shift_remove(key);
    }
    json_difference(&actual, &wanted)
        .map(|difference| format!("{difference}\n  python {wanted}\n  rust {actual}"))
}

#[test]
fn shipped_rulesets_validate_as_python() {
    let vectors = vectors();
    for case in vectors["shipped"].as_array().unwrap() {
        let text = match case.get("source").and_then(Json::as_str) {
            Some("rulesets/srd-lite/runtime/ruleset.yaml") => SRD_LITE,
            Some("tests/fixtures/rulesets/signal-and-static/runtime/ruleset.yaml") => FIXTURE,
            Some(other) => panic!("unknown source {other}"),
            None => case["text"].as_str().unwrap(),
        };
        if let Some(failure) = check(text, case) {
            panic!("{}: {failure}", case.get("source").and_then(Json::as_str).unwrap_or("riichi"));
        }
    }
}

/// The SRD Lite that ships now validates with no errors, its action guarantees included. The
/// record above is about 0.4.1's runtime; this is the check on the current one.
#[test]
fn the_shipped_srd_lite_validates_cleanly() {
    let errors = validate_ruleset(SHIPPED_SRD_LITE).expect("the shipped runtime loads");
    assert!(errors.is_empty(), "{errors:#?}");
}

/// Ruleset steps added since 0.4.1 (`ledger/port-differences.md` row VE5): the recorded
/// declarations are 0.4.1's, so the comparison leaves these out after checking they are declared.
const ADDED_STEPS: [&str; 5] = ["dry_run", "feature", "moment", "period", "play_effect"];

fn without_added<'a>(items: &[&'a str]) -> Vec<&'a str> {
    for added in ADDED_STEPS {
        assert!(items.contains(&added), "{added} is declared");
    }
    items.iter().copied().filter(|item| !ADDED_STEPS.contains(item)).collect()
}

/// Fields added to existing steps since 0.4.1 (row VE6): a step's kind of entity, a loop that prices or
/// walks a route (`differences/a-crowd-is-walked-through.md`), an offer's option that means "no"
/// (`differences/question-set-aside.md`), and that a name in a `set` may never have been set. The
/// comparison leaves each out after checking it is the step's last field.
const ADDED_FIELDS: [(&str, &str); 4] = [
    ("create_entity", "kind"),
    ("for_each", "along_route"),
    ("request_choice", "decline"),
    ("set", "unset_names"),
];

fn without_added_fields<'a>(step: &str, fields: &[&'a str]) -> Vec<&'a str> {
    let mut fields = fields.to_vec();
    for (added_to, added) in ADDED_FIELDS {
        if added_to == step {
            assert_eq!(fields.pop(), Some(added), "{step} declares {added} last");
        }
    }
    fields
}

#[test]
fn declarations_match_python() {
    let vectors = vectors();
    let wanted = &vectors["declarations"];
    let sorted = |items: &[&str]| {
        let mut items = items.to_vec();
        items.sort_unstable();
        json!(items)
    };
    assert_same_json(&sorted(VALID_PARAM_TYPES), &wanted["VALID_PARAM_TYPES"], "VALID_PARAM_TYPES");
    assert_same_json(
        &json!(without_added(VALID_EFFECT_KEYS)),
        &wanted["VALID_EFFECT_KEYS"],
        "VALID_EFFECT_KEYS, kept in sorted order",
    );
    assert_same_json(&sorted(VALID_TRIGGERS), &wanted["VALID_TRIGGERS"], "VALID_TRIGGERS");
    assert_same_json(&sorted(SCALAR_EFFECT_BODIES), &wanted["SCALAR_EFFECT_BODIES"], "SCALAR_EFFECT_BODIES");
    assert_same_json(
        &json!(without_added(NEUTRAL_EFFECT_HANDLERS)),
        &wanted["NEUTRAL_EFFECT_HANDLERS"],
        "NEUTRAL_EFFECT_HANDLERS",
    );
    assert_same_json(
        &json!(COMPATIBILITY_EFFECT_HANDLERS),
        &wanted["COMPATIBILITY_EFFECT_HANDLERS"],
        "COMPATIBILITY_EFFECT_HANDLERS",
    );
    let handlers: Vec<&str> = EFFECT_BODY_FIELDS.iter().map(|(name, _)| *name).collect();
    without_added(&handlers);
    let fields: serde_json::Map<String, Json> = EFFECT_BODY_FIELDS
        .iter()
        .filter(|(name, _)| !ADDED_STEPS.contains(name))
        .map(|(name, fields)| ((*name).to_owned(), json!(without_added_fields(name, fields))))
        .collect();
    assert_same_json(
        &Json::Object(fields),
        &wanted["EFFECT_BODY_FIELDS"],
        "EFFECT_BODY_FIELDS: same handlers, fields in the same order",
    );
}

#[test]
fn yaml_text_validates_as_python() {
    let vectors = vectors();
    let texts = vectors["texts"].as_array().unwrap();
    assert!(texts.len() >= 30);
    let mut reworded = 0;
    for case in texts {
        let text = case["text"].as_str().unwrap();
        let actual = text_outcome(text);
        if actual != case["validate_text"] && same_but_yaml_wording(&actual, &case["validate_text"]) {
            reworded += 1;
            continue;
        }
        assert_same_json(&actual, &case["validate_text"], format!("{text:?}"));
    }
    // 15 YAML findings reworded, and 3 YAML `ValueError`s that are findings now (D47).
    assert_eq!(reworded, 18, "texts that differ only in YAML wording");
    let checked =
        vectors["cases"].as_array().unwrap().iter().filter(|case| case.get("validate_text").is_some());
    assert!(checked.count() > 2000, "the small mutated documents also go through the text entry point");
}

/// `differences.md` row 24: a handler body's branch that is a YAML alias of its effect's own
/// branch validates exactly as a written-out copy would.
#[test]
fn aliased_branches_validate_as_copies() {
    let errors = |text: &str| {
        let data = yaml::load(text, yaml::Options::default()).unwrap().to_data().unwrap().unwrap();
        validate_ruleset_data(&data).unwrap()
    };
    let aliased = "meta: {id: ok}\ntools:\n  t:\n    effects:\n      - do: &b [{bogus: 1}]\n        for_each: {do: *b}\n";
    let copied = "meta: {id: ok}\ntools:\n  t:\n    effects:\n      - do: [{bogus: 1}]\n        for_each: {do: [{bogus: 1}]}\n";
    let found = errors(aliased);
    assert_eq!(found, errors(copied));
    // Python skips the aliased list and reports one error; the copy reports two.
    assert_eq!(found.len(), 2, "{found:?}");
}

#[test]
fn every_mutated_ruleset_validates_as_python() {
    let vectors = vectors();
    let cases = vectors["cases"].as_array().unwrap();
    assert!(cases.len() > 3000, "expected the full corpus");
    let mut failures = Vec::new();
    let mut refused = 0;
    let intended = intended();
    let mut met = 0;
    for (index, case) in cases.iter().enumerate() {
        let mut case = case.clone();
        if let Some((_, now)) = intended.iter().find(|(at, _)| *at == index) {
            for (key, outcome) in now.as_object().unwrap() {
                case[key.as_str()] = outcome.clone();
            }
            met += 1;
        }
        let case = &case;
        let text = case["text"].as_str().unwrap();
        let loads = yaml::load(text, yaml::Options::default()).is_ok();
        if !loads {
            refused += 1;
            if let Some(expected) = case.get("validate_text") {
                let actual = text_outcome(text);
                if actual != *expected && !same_but_yaml_wording(&actual, expected) {
                    failures.push(format!("case {index}: text {actual} against {expected}"));
                }
            }
        }
        if let Some(failure) = check(text, case) {
            if let Some(path) = std::env::var_os("SYLVIA_VECTOR_DIFFS") {
                use std::io::Write;
                let actual = actual_outcome(text, case);
                let line = json!({"case": index, "actual": actual, "python": case});
                let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
                writeln!(file, "{line}").unwrap();
            }
            failures.push(format!("case {index}: {failure}"));
        }
    }
    assert_eq!(met, intended.len(), "every intended_628.json entry names a case");
    // Mutations that put a set (58), binary data (50), a date (47) or a date and time (58) in a
    // Ruleset (#625).
    assert_eq!(refused, 213, "documents that hold a type Sylvia refuses");
    assert!(
        failures.is_empty(),
        "{} of {} differ, first: {:#?}",
        failures.len(),
        cases.len(),
        &failures[..failures.len().min(6)]
    );
}

/// The test audit's recording (`ruleset_validation_runs.json.gz`): every distinct document
/// Python's tests handed `validate_ruleset`, `validate_ruleset_data` or
/// `runtime_authoring_shape_errors` themselves, with the tests that did.
#[test]
fn recorded_test_documents_validate_as_python() {
    use std::io::Read;
    let mut text = String::new();
    flate2::read::GzDecoder::new(&include_bytes!("vectors/ruleset_validation_runs.json.gz")[..])
        .read_to_string(&mut text)
        .unwrap();
    let vectors: Json = serde_json::from_str(&text).unwrap();
    let cases = vectors["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    let mut failures = Vec::new();
    for case in cases {
        if let Some(failure) = check(case["text"].as_str().unwrap(), case) {
            failures.push(format!("{}: {failure}", case["tests"]));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} differ, first: {:#?}",
        failures.len(),
        cases.len(),
        &failures[..failures.len().min(6)]
    );
}
