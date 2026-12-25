//! Compare sylvia_engine::expr's evaluator with the frozen Python reference over a generated
//! corpus in one rich context.
//!
//! Regenerate with `tests/vectors/generate_expression_eval_vectors.py` (needs the snapshot's
//! Python).

#[path = "common/tagged.rs"]
mod tagged;

use sylvia_base::testing::json_difference;

use serde_json::{json, Value as Json};
use sylvia_engine::expr::{evaluate_expression, EvalContext, EvalError, ExecutionBudget, Value};

fn vectors() -> Json {
    serde_json::from_str(include_str!("vectors/expression_eval_vectors.json")).expect("valid JSON")
}

/// The declared refusals (`differences.md`): an integer beyond `i64`, a complex result.
fn refusal(kind: &str) -> Json {
    let message = match kind {
        "int_range" => sylvia_base::text::INT_RANGE_MESSAGE,
        "complex" => "complex results are not supported",
        other => panic!("unknown refusal {other}"),
    };
    json!({"error": message, "class": "ValueError"})
}

pub fn outcome(result: &Result<Value, EvalError>) -> Json {
    match result {
        Ok(value) => json!({"result": tagged::encode(value)}),
        Err(error) => json!({"error": error.message(), "class": error.class_name()}),
    }
}

/// VE7: `lookup`. Each expression with its value, or the message it is refused with.
#[test]
fn a_record_is_looked_up_in_a_list() {
    let crew = json!({
        "crew": [{"id": "cook", "rank": 1}, "a stowaway", {"id": "mate", "rank": 3, "ship": null},
                 {"id": "mate", "rank": 9}, {"rank": 5}],
        "nobody": [], "absent": null, "chart": {"id": "mate", "rank": 3}, "many": vec![json!({"id": 1}); 1025]
    });
    let not_a_list = "Error calling lookup(): A bounded sequence is required";
    let not_text = "Error calling lookup(): A record's key and field are named by text";
    let cases = [
        ("lookup(crew, 'id', 'cook', 'rank', 0)", Ok(json!(1))),
        ("lookup(crew, 'id', 'mate', 'rank', 0)", Ok(json!(3))),
        ("lookup(crew, 'id', 'mate', 'rank', 0) >= 2", Ok(json!(true))),
        ("lookup(crew, 'rank', 5, 'id', 'nameless')", Ok(json!("nameless"))),
        ("lookup(crew, 'id', 'mate', 'ship', 'none')", Ok(json!(null))),
        ("lookup(crew, 'id', 'mate', 'cabin', 7)", Ok(json!(7))),
        ("lookup(crew, 'id', 'pilot', 'rank', 0)", Ok(json!(0))),
        ("lookup(crew, 'id', null, 'rank', 0)", Ok(json!(0))),
        ("lookup(nobody, 'id', 'cook', 'rank', 0)", Ok(json!(0))),
        ("lookup(absent, 'id', 'cook', 'rank', 0)", Ok(json!(0))),
        ("lookup(never_named, 'id', 'cook', 'rank', 0)", Ok(json!(0))),
        ("lookup(chart, 'id', 'mate', 'rank', 0)", Err(not_a_list)),
        ("lookup('crew', 'id', 'mate', 'rank', 0)", Err(not_a_list)),
        ("lookup(3, 'id', 'mate', 'rank', 0)", Err(not_a_list)),
        ("lookup(many, 'id', 1, 'id', 0)", Err(not_a_list)),
        ("lookup(crew, 1, 'mate', 'rank', 0)", Err(not_text)),
        ("lookup(crew, 'id', 'mate', null, 0)", Err(not_text)),
        (
            "lookup(crew, 'id', 'mate', 'rank')",
            Err("Error calling lookup(): lookup() missing 1 required positional argument: 'default'"),
        ),
    ];
    each_gives(&crew, &cases);
}

/// Each expression, with `vars` to read, with its value or the message it is refused with.
fn each_gives(vars: &Json, cases: &[(&str, Result<Json, &str>)]) {
    let vars = tagged::decode_dict(vars);
    let (empty, none) = (tagged::decode_dict(&json!({})), Value::None);
    for (text, expected) in cases {
        let ctx = EvalContext {
            params: &empty,
            vars: &vars,
            entities: &empty,
            combat_state: &none,
            ruleset_config: &none,
            definitions: &none,
            budget: None,
            required_inputs: false,
        };
        let answer = evaluate_expression(text, &ctx);
        match expected {
            Ok(value) => assert_eq!(&tagged::encode(&answer.unwrap()), value, "{text}"),
            Err(message) => assert_eq!(&answer.unwrap_err().message(), message, "{text}"),
        }
    }
}

/// `keys`: an object's field names, in one order however the object was written.
#[test]
fn an_objects_field_names_are_listed() {
    let holds = json!({
        "cargo": {"tar": 2, "+1 Anchor": 1, "Rope": 0}, "same": {"Rope": 0, "tar": 2, "+1 Anchor": 1},
        "bare": {}, "absent": null, "crew": ["cook"],
        "many": (0..1025).map(|n| (n.to_string(), json!(n))).collect::<serde_json::Map<_, _>>()
    });
    let not_an_object = "Error calling keys(): A bounded object is required";
    let cases = [
        ("keys(cargo)", Ok(json!(["+1 Anchor", "Rope", "tar"]))),
        ("keys(cargo) == keys(same)", Ok(json!(true))),
        ("keys(bare)", Ok(json!([]))),
        ("keys(absent)", Ok(json!([]))),
        ("keys(crew)", Err(not_an_object)),
        ("keys('cargo')", Err(not_an_object)),
        ("keys(3)", Err(not_an_object)),
        ("keys(many)", Err(not_an_object)),
        ("keys()", Err("Error calling keys(): keys() missing 1 required positional argument: 'object'")),
    ];
    each_gives(&holds, &cases);
}

/// The first failure for each expression prefix, so one bug does not hide the others.
fn one_per_kind(failures: &[String]) -> Vec<&String> {
    let mut seen: Vec<&String> = Vec::new();
    for failure in failures {
        let key: String = failure.chars().take(12).collect();
        if !seen.iter().any(|kept| kept.starts_with(&key)) {
            seen.push(failure);
        }
    }
    seen.truncate(20);
    seen
}

#[test]
fn every_generated_expression_evaluates_as_python_does() {
    let vectors = vectors();
    let context = &vectors["context"];
    let params = tagged::decode_dict(&context["params"]);
    let vars = tagged::decode_dict(&context["vars"]);
    let entities = tagged::decode_dict(&context["entities"]);
    let combat_state = tagged::decode(&context["combat_state"]);
    let ruleset_config = tagged::decode(&context["ruleset_config"]);
    let definitions = tagged::decode(&context["definitions"]);
    let max_operations = context["max_operations"].as_u64().unwrap();
    let cases = vectors["cases"].as_array().unwrap();
    assert!(cases.len() > 25_000, "expected the full corpus");
    let (mut failures, mut refused, mut skipped) = (Vec::new(), 0, 0);
    for case in cases {
        if case.get("nondeterministic").is_some() {
            skipped += 1;
            continue;
        }
        let text = case["text"].as_str().unwrap();
        let budget = ExecutionBudget { max_operations, ..ExecutionBudget::default() };
        let ctx = EvalContext {
            params: &params,
            vars: &vars,
            entities: &entities,
            combat_state: &combat_state,
            ruleset_config: &ruleset_config,
            definitions: &definitions,
            budget: Some(&budget),
            required_inputs: false,
        };
        let actual = outcome(&evaluate_expression(text, &ctx));
        let expected = match case.get("refuse").and_then(Json::as_str) {
            Some(kind) => {
                refused += 1;
                refusal(kind)
            }
            None => {
                let mut expected = case.clone();
                expected.as_object_mut().unwrap().shift_remove("text");
                expected
            }
        };
        if json_difference(&actual, &expected).is_some() {
            failures.push(format!("{text}: python {expected}, rust {actual}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} differ, one per kind: {:#?}",
        failures.len(),
        cases.len(),
        one_per_kind(&failures)
    );
    assert!(refused > 100 && skipped <= 2, "refused {refused}, skipped {skipped}");
}
