//! What an expression that fails at run time gives: its own text in compatibility mode
//! (`ExpressionFailure::KeepText`, how the engine always ran), a refused call in
//! `ExpressionFailure::Refuse`. A failure is a value that doesn't parse, a value whose first name
//! is nothing the call has, or a `{path}` placeholder in text with no value. Also: expressions and
//! their string literals have no length limit.

use serde_json::{json, Value as Json};
use std::collections::HashMap;
use sylvia_engine::exec::context::NestedMode;
use sylvia_engine::exec::{execute_tool, Combat, ExecTool, ExpressionFailure, ToolHost, ToolResult};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::Dice;

struct Host {
    tools: HashMap<String, ExecTool>,
    nothing: Value,
    failure: ExpressionFailure,
}

impl ToolHost for Host {
    fn tool(&self, name: &str) -> Option<&ExecTool> {
        self.tools.get(name)
    }
    fn ruleset_config(&self) -> &Value {
        &self.nothing
    }
    fn definitions(&self) -> &Value {
        &self.nothing
    }
    fn expression_failure(&self) -> ExpressionFailure {
        self.failure
    }
}

/// Runs a tool of `effects` and `pre_conditions` with one declared parameter, `mood`, given as
/// "calm".
fn run_with(failure: ExpressionFailure, pre_conditions: Json, effects: Json) -> ToolResult {
    let tool = ExecTool {
        name: "probe".into(),
        parameters: Vec::new(),
        pre_conditions: Value::from_json(&pre_conditions),
        effects: Value::from_json(&effects),
        range: Value::None,
        spends: None,
    };
    let host = Host { tools: HashMap::from([("probe".to_owned(), tool)]), nothing: Value::None, failure };
    let mut params = Dict::new();
    params.insert("mood".into(), Value::str("calm"));
    execute_tool(
        "probe",
        &params,
        &host,
        None,
        Combat::own(Dict::new()),
        None,
        &mut Dice::new(),
        None,
        None,
        NestedMode::Package,
    )
    .expect("the tool runs to a result")
}

fn run(failure: ExpressionFailure, effects: Json) -> ToolResult {
    run_with(failure, Json::Null, effects)
}

/// The value the tool stored as its output.
fn out(result: &ToolResult) -> Value {
    assert!(result.success, "the call succeeds: {:?}", result.error);
    result.context.get("_out").cloned().unwrap_or(Value::None)
}

fn refused(result: &ToolResult, words: &str) {
    assert!(!result.success, "the call is refused: {result:?}");
    let error = result.error.as_deref().unwrap_or_default();
    assert!(error.contains(words), "{error:?} says {words:?}");
}

fn set(value: &str) -> Json {
    json!([{"set": {"field": "_out", "value": value}}])
}

#[test]
fn a_bare_word_is_its_own_text_in_compatibility_mode_and_refused_in_strict_mode() {
    assert_eq!(out(&run(ExpressionFailure::KeepText, set("hostile"))), Value::str("hostile"));
    refused(&run(ExpressionFailure::Refuse, set("hostile")), "'hostile' is no parameter, variable or entity");
}

#[test]
fn a_value_that_doesnt_parse_is_its_own_text_in_compatibility_mode_and_refused_in_strict_mode() {
    assert_eq!(out(&run(ExpressionFailure::KeepText, set("two words"))), Value::str("two words"));
    refused(&run(ExpressionFailure::Refuse, set("two words")), "doesn't parse as an expression");
}

#[test]
fn quoted_text_parameters_and_variables_resolve_in_both_modes() {
    for failure in [ExpressionFailure::KeepText, ExpressionFailure::Refuse] {
        assert_eq!(out(&run(failure, set("'hostile'"))), Value::str("hostile"));
        assert_eq!(out(&run(failure, set("mood"))), Value::str("calm"));
        let effects = json!([
            {"set": {"field": "_first", "value": "mood"}},
            {"set": {"field": "_out", "value": "_first"}},
        ]);
        assert_eq!(out(&run(failure, effects)), Value::str("calm"));
    }
}

#[test]
fn a_function_that_comes_to_nothing_gives_nothing_in_both_modes() {
    for failure in [ExpressionFailure::KeepText, ExpressionFailure::Refuse] {
        assert_eq!(out(&run(failure, set("if(mood == 'calm', null, mood)"))), Value::None);
        assert_eq!(out(&run(failure, set("if(mood == 'angry', null, mood)"))), Value::str("calm"));
    }
}

#[test]
fn a_placeholder_with_no_value_stays_in_the_text_in_compatibility_mode_and_is_refused_in_strict_mode() {
    let effects = json!([{"log": {"message": "The {mood} guard sees {nobody}."}}]);
    assert!(run(ExpressionFailure::KeepText, effects.clone()).success);
    refused(&run(ExpressionFailure::Refuse, effects), "{nobody} has no value");
    let filled = json!([{"log": {"message": "The {mood} guard."}}]);
    assert!(run(ExpressionFailure::Refuse, filled).success);
}

#[test]
fn a_refusal_whose_text_has_a_placeholder_with_no_value_is_a_ruleset_mistake_in_strict_mode() {
    let conditions = json!([{"condition": "mood == 'angry'", "error": "Not while {nobody} watches."}]);
    let kept = run_with(ExpressionFailure::KeepText, conditions.clone(), json!([]));
    assert_eq!(kept.failure_kind.as_deref(), Some("precondition"));
    assert_eq!(kept.error.as_deref(), Some("Not while {nobody} watches."));
    let strict = run_with(ExpressionFailure::Refuse, conditions, json!([]));
    assert_eq!(strict.failure_kind.as_deref(), Some("precondition_evaluation"));
    refused(&strict, "{nobody} has no value");
}

#[test]
fn an_expression_and_a_string_have_no_length_limit() {
    let sum = vec!["1"; 400].join(" + ");
    assert!(sum.chars().count() > 500);
    for failure in [ExpressionFailure::KeepText, ExpressionFailure::Refuse] {
        assert_eq!(out(&run(failure, set(&sum))), Value::Int(400));
        let long = "a".repeat(300);
        assert_eq!(out(&run(failure, set(&format!("'{long}'")))), Value::str(long.as_str()));
    }
}
