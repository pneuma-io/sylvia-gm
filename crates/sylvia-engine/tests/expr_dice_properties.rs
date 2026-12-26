//! Properties of the dice-expression readers and the expression language's function calls
//! (rewritten in #744): they never panic, round-trip, and give what the code they replaced gave
//! on generated input. `before` holds that code, unchanged except for its imports.

use proptest::prelude::*;
use sylvia_engine::dice_expr::{parse_dice_expr, roll_initiative_expr};
use sylvia_engine::expr::{
    evaluate_expression, parse_expression, BinaryOp, Dict, EvalContext, Function, Literal, Node, UnaryOp,
    Value,
};
use sylvia_engine::{Dice, DiceStream, EngineResult};

mod before {
    use sylvia_base::text::{strip, IntParseError};
    use sylvia_base::Json;
    use sylvia_engine::error::{int_range_error, EngineError, EngineResult};
    use sylvia_engine::Dice;

    fn lower(text: &str) -> String {
        text.to_lowercase()
    }

    fn int_value(text: &str) -> Result<i64, IntParseError> {
        sylvia_base::text::parse_int(text)
    }

    fn int_bound(text: &str) -> EngineResult<i64> {
        match sylvia_base::text::parse_int(text) {
            Ok(value) => Ok(value),
            Err(error) => error.bound_for_comparison().map_err(|e| EngineError::value(e.message)),
        }
    }

    fn negated_int(text: &str) -> Result<i64, IntParseError> {
        match int_value(text) {
            Ok(value) => value.checked_neg().ok_or(IntParseError::OutOfRange { negative: false }),
            Err(IntParseError::OutOfRange { negative: false }) => {
                let negated = match text.strip_prefix('+') {
                    Some(rest) => format!("-{rest}"),
                    None => format!("-{text}"),
                };
                int_value(&negated)
            }
            Err(IntParseError::OutOfRange { negative: true }) => {
                Err(IntParseError::OutOfRange { negative: false })
            }
            Err(invalid) => Err(invalid),
        }
    }

    fn bound_or(text: &str, fallback: i64) -> i64 {
        int_bound(text).unwrap_or(fallback)
    }

    fn value_or(parsed: Result<i64, IntParseError>, fallback: i64) -> Option<i64> {
        match parsed {
            Ok(value) => Some(value),
            Err(IntParseError::Invalid(_)) => Some(fallback),
            Err(IntParseError::OutOfRange { .. }) => None,
        }
    }

    /// `(count, sides, modifier_delta)`.
    pub fn parse_dice_expr(expr: &str) -> (i64, i64, Option<i64>) {
        let lowered = lower(strip(expr));
        let mut expr = lowered.as_str();
        let mut modifier_delta = Some(0);
        if let Some((left, right)) = expr.split_once('+') {
            expr = strip(left);
            modifier_delta = value_or(int_value(strip(right)), 0);
        } else if let Some((left, right)) = expr.split_once(" - ") {
            expr = strip(left);
            modifier_delta = value_or(negated_int(strip(right)), 0);
        }
        let (count, sides_text) = if let Some(rest) = expr.strip_prefix('d') {
            (1, rest)
        } else if let Some((count_text, sides_text)) = expr.split_once('d') {
            (bound_or(count_text, 1), sides_text)
        } else {
            (1, "20")
        };
        let sides = bound_or(sides_text, 20);
        (count.max(1), sides.max(2), modifier_delta)
    }

    pub fn roll_initiative_expr(dice: &mut Dice, expr: &str) -> EngineResult<(i64, Option<Json>)> {
        let mut expr = strip(expr);
        let mut modifier = 0;
        if let Some((left, right)) = expr.rsplit_once('+') {
            expr = strip(left);
            modifier = value_or(int_value(strip(right)), 0).ok_or_else(int_range_error)?;
        }
        let expr_lower = lower(expr);
        let (count, sides) = if let Some(rest) = expr_lower.strip_prefix('d') {
            (1, if rest.is_empty() { 20 } else { int_bound(rest)? })
        } else if let Some((count_text, sides_text)) = expr_lower.split_once('d') {
            let count = if count_text.is_empty() { 1 } else { int_bound(count_text)? };
            let sides = if sides_text.is_empty() { 20 } else { int_bound(sides_text)? };
            (count, sides)
        } else {
            return match int_value(expr) {
                Ok(value) => Ok((value.checked_add(modifier).ok_or_else(int_range_error)?, None)),
                Err(IntParseError::Invalid(_)) => Ok((modifier, None)),
                Err(IntParseError::OutOfRange { .. }) => Err(int_range_error()),
            };
        };
        let result = dice.roll(sides, count, modifier)?;
        let total = result.total.checked_add(result.modifier).ok_or_else(int_range_error)?;
        Ok((total, Some(result.to_dict())))
    }

    pub const COLLECTION_FUNCTIONS: [&str; 12] = [
        "indices",
        "portion",
        "joined",
        "replaced",
        "without",
        "occurrences",
        "text",
        "total",
        "partitions",
        "one",
        "ordered",
        "completions",
    ];

    /// 0.4.1's functions, and those the language has gained since: `if` (D229), `lookup` (D243), `value_or` and
    /// `lookup_all`.
    pub fn function_whitelist() -> Vec<&'static str> {
        let mut names: Vec<&'static str> =
            ["max", "min", "abs", "floor", "ceil", "len", "lookup", "lookup_all", "merge", "if", "value_or"]
                .into_iter()
                .chain(COLLECTION_FUNCTIONS)
                .collect();
        names.sort_unstable();
        names
    }
}

/// Text near the dice grammar: digits (some beyond `i64`, some non-ASCII), `d`, signs, spaces
/// and underscores.
fn dice_text() -> impl Strategy<Value = String> {
    prop_oneof![
        "[0-9dD+\\- _]{0,16}",
        "[ \u{a0}]?[0-9]{0,22}[dD]?[0-9]{0,22} ?[+\\-]? ?[+\\-]?[0-9_]{0,22}",
        "[0-9٣]{0,3}d[0-9٣]{0,3}( \\+ | - )-?[0-9]{0,20}",
        any::<String>(),
    ]
}

fn outcome<T: std::fmt::Debug>(result: EngineResult<T>) -> String {
    match result {
        Ok(value) => format!("{value:?}"),
        Err(error) => format!("{:?}: {}", error.kind, error.message),
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2_000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn dice_expressions_read_as_before(text in dice_text(), seed in any::<u64>()) {
        let parts = parse_dice_expr(&text);
        let modifier = parts.modifier_delta().ok();
        prop_assert_eq!((parts.count, parts.sides, modifier), before::parse_dice_expr(&text));

        let mut ours = Dice::with_default(DiceStream::from_u64(seed));
        let mut theirs = Dice::with_default(DiceStream::from_u64(seed));
        prop_assert_eq!(
            outcome(roll_initiative_expr(&mut ours, &text)),
            outcome(before::roll_initiative_expr(&mut theirs, &text))
        );
    }

    #[test]
    fn dice_expressions_round_trip(count in 1i64.., sides in 2i64.., modifier in any::<i64>(), minus in any::<bool>()) {
        let text = if minus {
            format!("{count}D{sides} - {}", -i128::from(modifier))
        } else {
            format!("{count}d{sides} + {modifier}")
        };
        let parts = parse_dice_expr(&text);
        prop_assert_eq!((parts.count, parts.sides, parts.modifier_delta().ok()), (count, sides, Some(modifier)));
    }

    #[test]
    fn function_names_are_read_as_before(name in "[a-z_][a-z_0-9]{0,11}") {
        let whitelist = before::function_whitelist();
        match parse_expression(&format!("{name}()")) {
            Ok(Node::Call(function, args)) => {
                prop_assert!(args.is_empty());
                prop_assert_eq!(function.name(), name.as_str());
                prop_assert!(whitelist.contains(&name.as_str()));
            }
            Ok(other) => prop_assert!(false, "{name}() parsed as {other:?}"),
            Err(error) => {
                let unknown = format!("'{name}' is not an available function. Available: {}.", whitelist.join(", "));
                if !whitelist.contains(&name.as_str()) && error.message.starts_with('\'') {
                    prop_assert_eq!(error.message, unknown);
                } else if name == "if" {
                    // The one function that counts its values as it is read.
                    prop_assert!(error.message.starts_with("if() takes exactly three arguments"), "{}", error.message);
                } else {
                    // Keywords (`in`, `not`, `true`, ...) and forbidden names fail before the call.
                    prop_assert!(!whitelist.contains(&name.as_str()), "{name}: {}", error.message);
                }
            }
        }
    }

    #[test]
    fn expressions_never_panic(text in expression_text()) {
        let (empty, none) = (Dict::new(), Value::None);
        let mut vars = Dict::new();
        vars.insert("xs".into(), Value::list(vec![Value::Int(3), Value::str("a"), Value::Float(1.5)]));
        vars.insert("n".into(), Value::Int(i64::MAX));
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
        let _ = evaluate_expression(&text, &ctx);
    }

    #[test]
    fn expressions_round_trip(text in expression_text()) {
        let Ok(tree) = parse_expression(&text) else { return Ok(()) };
        let printed = print(&tree);
        // A literal of hundreds of digits reads as an infinite float, which has no literal.
        prop_assume!(!printed.contains("inf"));
        match parse_expression(&printed) {
            Ok(again) => prop_assert_eq!(again, tree, "{} printed as {}", text, printed),
            // Printing adds parentheses, which can pass the length or nesting bound.
            Err(error) => prop_assert!(
                error.message.contains("limit") || error.message.contains("nesting"),
                "{printed}: {}", error.message
            ),
        }
    }
}

/// Function calls over a few kinds of argument, with known and unknown names.
fn expression_text() -> impl Strategy<Value = String> {
    let names = prop::sample::select(
        Function::ALL.iter().map(|function| function.name()).chain(["sum", "pow", "Len"]).collect::<Vec<_>>(),
    );
    let leaf = prop_oneof![
        any::<i64>().prop_map(|n| n.unsigned_abs().to_string()),
        "[0-9]{1,3}\\.[0-9]{1,3}",
        "'[a-z ]{0,6}'",
        Just("[]".to_owned()),
        Just("null".to_owned()),
        Just("true".to_owned()),
        Just("xs".to_owned()),
        Just("n".to_owned()),
        Just("xs[1]".to_owned()),
        Just("xs.count".to_owned()),
    ];
    let argument = leaf.prop_recursive(3, 24, 4, move |inner| {
        prop_oneof![
            (names.clone(), prop::collection::vec(inner.clone(), 0..5))
                .prop_map(|(name, args)| format!("{name}({})", args.join(", "))),
            (
                inner.clone(),
                prop::sample::select(vec!["+", "-", "*", "//", "%", "**", "==", "<", "in", "and"]),
                inner.clone()
            )
                .prop_map(|(left, op, right)| format!("({left} {op} {right})")),
            inner.clone().prop_map(|value| format!("-{value}")),
            prop::collection::vec(inner, 0..4).prop_map(|items| format!("[{}]", items.join(", "))),
        ]
    });
    prop_oneof![9 => argument, 1 => any::<String>()]
}

fn print(node: &Node) -> String {
    match node {
        Node::Literal(literal) => match literal {
            Literal::None => "null".to_owned(),
            Literal::Bool(flag) => flag.to_string(),
            Literal::Int(int) => int.digits.clone(),
            Literal::Float(float) => {
                let text = float.to_string();
                if text.contains('.') {
                    text
                } else {
                    format!("{text}.0")
                }
            }
            Literal::Str(text) => {
                let quote = if text.contains('\'') { '"' } else { '\'' };
                format!("{quote}{text}{quote}")
            }
        },
        Node::Field(segments) => segments
            .iter()
            .map(|(name, index)| match index {
                Some(index) => format!("{name}[{}]", print(index)),
                None => name.clone(),
            })
            .collect::<Vec<_>>()
            .join("."),
        Node::Unary(UnaryOp::Neg, operand) => format!("(-{})", print(operand)),
        Node::Unary(UnaryOp::Not, operand) => format!("(not {})", print(operand)),
        Node::Binary(op, left, right) => {
            let symbol = if *op == BinaryOp::NotIn { "not in" } else { op.symbol() };
            format!("({} {symbol} {})", print(left), print(right))
        }
        Node::Call(function, args) => {
            format!("{}({})", function.name(), args.iter().map(print).collect::<Vec<_>>().join(", "))
        }
    }
}
