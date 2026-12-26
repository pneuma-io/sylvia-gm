//! Compare sylvia_engine::expr's tokenizer and parser with the frozen Python reference.
//!
//! Regenerate with `tests/vectors/generate_expression_parse_vectors.py` (needs the snapshot's
//! Python). Each case is a text and Python's AST (or the SHA-256 of its canonical JSON, for the
//! two large groups) or Python's `ExpressionError` message. Where the parser now differs on purpose
//! (a port difference row), `expression_parse_vectors.port-differences.json` holds the outcome it
//! gives instead, by `<group>:<index>`.

use serde_json::{json, Value};
use sylvia_base::hash::sha256_hex;
use sylvia_base::json::{self, float_repr};
use sylvia_base::testing::json_difference;
use sylvia_engine::expr::{parse_expression, Literal, Node, UnaryOp};

fn vectors() -> Value {
    serde_json::from_str(include_str!("vectors/expression_parse_vectors.json")).expect("valid JSON")
}

fn differences() -> Value {
    serde_json::from_str(include_str!("vectors/expression_parse_vectors.port-differences.json"))
        .expect("valid JSON")
}

/// The generator's compact dump of an AST.
fn dump(node: &Node) -> Value {
    match node {
        Node::Literal(Literal::None) => json!(["n"]),
        Node::Literal(Literal::Bool(flag)) => json!(["b", flag]),
        Node::Literal(Literal::Int(literal)) => json!(["i", literal.repr()]),
        Node::Literal(Literal::Float(value)) => json!(["f", float_repr(*value)]),
        Node::Literal(Literal::Str(text)) => json!(["s", text]),
        Node::Field(segments) => {
            let mut out = vec![json!("F")];
            for (name, index) in segments {
                out.push(json!([name, index.as_ref().map_or(Value::Null, |node| dump(node))]));
            }
            Value::Array(out)
        }
        Node::Unary(op, operand) => {
            let symbol = match op {
                UnaryOp::Neg => "-",
                UnaryOp::Not => "not",
            };
            json!(["U", symbol, dump(operand)])
        }
        Node::Binary(op, left, right) => json!(["B", op.symbol(), dump(left), dump(right)]),
        Node::Call(function, args) => {
            json!(["C", function.name(), args.iter().map(dump).collect::<Vec<_>>()])
        }
    }
}

/// The recorded case, with its outcome replaced by `difference`'s where there is one.
fn expected(case: &Value, difference: Option<&Value>) -> Value {
    let Some(Value::Object(outcome)) = difference else { return case.clone() };
    let mut expected = case.clone();
    let fields = expected.as_object_mut().unwrap();
    fields.retain(|key, _| key == "text");
    fields.extend(outcome.clone());
    expected
}

/// How the unknown-function message's list begins now.
const LISTED_NOW: &str = "Available: abs, ceil, completions, floor, folded, if, ";

fn check_case(case: &Value) -> Option<String> {
    let text = case["text"].as_str().unwrap();
    let actual = parse_expression(text);
    let same = match (&actual, case.get("error")) {
        (Ok(node), None) => {
            let tree = dump(node);
            match case.get("ast_sha256").and_then(Value::as_str) {
                Some(digest) => sha256_hex(json::canonical_bytes(&tree))[..16] == *digest,
                None => json_difference(&tree, &case["ast"]).is_none(),
            }
        }
        (Err(error), Some(expected)) => {
            // The generator writes `'<text>'` inside a message as `'\0'`.
            let expected = expected.as_str().unwrap().replace("'\\0'", &format!("'{text}'"));
            // The language has gained `if` (D229), `lookup` (D243), `value_or` and `folded` since, and the
            // message lists them.
            let expected = expected.replace("Available: abs, ceil, completions, floor, ", LISTED_NOW);
            let expected = expected.replace(", len, max, ", ", len, lookup, max, ");
            let expected = expected.replace(", total, without", ", total, value_or, without");
            error.message == expected && error.class_name() == case["class"].as_str().unwrap()
        }
        _ => false,
    };
    (!same).then(|| format!("{text:?}: python {case}, rust {actual:?}"))
}

#[test]
fn every_group_parses_as_python_does() {
    let vectors = vectors();
    let groups = vectors["groups"].as_object().unwrap();
    let differences = differences();
    let records = differences["records"].as_object().unwrap();
    for key in records.keys() {
        let (name, index) = key.split_once(':').unwrap();
        assert!(groups[name].get(index.parse::<usize>().unwrap()).is_some(), "{key}: no such recorded case");
    }
    for (name, minimum) in [("validated", 9000), ("ruleset_strings", 50000), ("edges", 120), ("soup", 5000)] {
        let cases = groups[name].as_array().unwrap();
        assert!(cases.len() >= minimum, "{name}: expected the full corpus, got {}", cases.len());
        let failures: Vec<String> = cases
            .iter()
            .enumerate()
            .filter_map(|(index, case)| check_case(&expected(case, records.get(&format!("{name}:{index}")))))
            .collect();
        assert!(
            failures.is_empty(),
            "{name}: {} of {} differ, first: {:?}",
            failures.len(),
            cases.len(),
            &failures[..failures.len().min(5)]
        );
    }
}
