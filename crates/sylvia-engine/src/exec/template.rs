//! What an effect's written values come to against the context: formulas, and `{field.path}` in text.

use super::context::{deep_copy, ExecutionContext};
use super::error::ExecError;
use crate::expr::eval::parsed;
use crate::expr::value::{Dict, Value};
use crate::expr::{evaluate, EvalError};
use std::collections::BTreeMap;

/// Mappings and lists recursively, `"true"`/`"false"`/`"null"`, other text evaluated, and typed
/// YAML literals as they are. Text that isn't a formula ([`ExecutionContext::is_plain_text`])
/// is its own text. A formula that fails, or that names something never set, is `None` and is recorded.
pub(crate) fn resolve_value(expr: &Value, ctx: &ExecutionContext<'_>) -> Result<Value, ExecError> {
    resolve_saying(expr, ctx, false)
}

/// [`resolve_value`]; with `may_be_unset`, a name that was never set is empty on purpose.
pub(crate) fn resolve_saying(
    expr: &Value,
    ctx: &ExecutionContext<'_>,
    may_be_unset: bool,
) -> Result<Value, ExecError> {
    match expr {
        Value::Dict(map) => {
            let mut out = Dict::new();
            for (key, item) in map.iter() {
                out.insert(key.clone(), resolve_saying(item, ctx, may_be_unset)?);
            }
            Ok(Value::dict(out))
        }
        Value::List(items) => {
            let items = items.iter().map(|item| resolve_saying(item, ctx, may_be_unset));
            Ok(Value::list(items.collect::<Result<_, _>>()?))
        }
        Value::Str(text) => {
            match &**text {
                "true" => return Ok(Value::Bool(true)),
                "false" => return Ok(Value::Bool(false)),
                "null" => return Ok(Value::None),
                _ => {}
            }
            // Text that is no expression is text too.
            let Ok(node) = parsed(text) else { return Ok(expr.clone()) };
            if ctx.is_plain_text(text, &node) {
                return Ok(expr.clone());
            }
            match ctx.with_eval(|eval| evaluate(&node, eval)) {
                Err(EvalError::Expression(error)) => {
                    ctx.record_failed_value(text, error.message);
                    Ok(ctx.stands_as(text))
                }
                Err(error) => Err(error.into()),
                Ok(value) => {
                    // A formula may give null; a name by itself that was never set is a mistake.
                    if let (false, Value::None, Some(name)) = (may_be_unset, &value, ctx.unset_name(&node)) {
                        ctx.record_failed_value(text, format!("'{name}' was never set"));
                    }
                    Ok(value)
                }
            }
        }
        other => Ok(deep_copy(other)),
    }
}

/// A placeholder's path, `[a-zA-Z_][a-zA-Z0-9_]*(?:\.[a-zA-Z_][a-zA-Z0-9_]*)*`, if `text` is
/// exactly one.
fn placeholder_path(text: &str) -> bool {
    !text.is_empty()
        && text.split('.').all(|part| {
            let mut chars = part.chars();
            chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// A value as a template shows it: scalar sequences as comma-separated text (`"none"` when
/// empty), everything else as its display text.
fn shown(value: &Value) -> String {
    if let Some(items) = value.sequence() {
        if items.iter().all(|item| {
            matches!(item, Value::None | Value::Str(_) | Value::Bool(_) | Value::Int(_) | Value::Float(_))
        }) {
            let joined = items.iter().map(Value::to_str).collect::<Vec<_>>().join(", ");
            return if joined.is_empty() { "none".into() } else { joined };
        }
    }
    value.to_str()
}

/// Each `{path}` replaced by its value, by nothing when the value is `None` (which is recorded).
pub fn resolve_template(template: &str, context: &ExecutionContext<'_>) -> String {
    fill(template, |path, out| match context.resolve_field(path) {
        Value::None => context.record_failed_value(&format!("{{{path}}}"), "it has no value"),
        value => out.push_str(&shown(&value)),
    })
}

/// [`resolve_template`] for words someone reads: a log line, a narration, a question. A blank in them is
/// recorded and told like any other, but a tool that declares `failed_values: refuse` isn't refused for
/// it, because nothing but the wording is wrong.
pub(crate) fn resolve_wording(text: &str, context: &ExecutionContext<'_>) -> String {
    let failures = context.budget.failures.get();
    let filled = resolve_template(text, context);
    context.budget.failures.set(failures);
    filled
}

/// `text` with each `{path}` it still holds taken out.
pub(crate) fn without_placeholders(text: &str) -> String {
    fill(text, |_, _| {})
}

/// `template` with `write` called at each `{path}`. Matches are found left to right without
/// overlaps, so a `{` that opens no valid placeholder is skipped one character at a time.
fn fill(template: &str, mut write: impl FnMut(&str, &mut String)) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}').filter(|&close| placeholder_path(&after[..close])) {
            Some(close) => {
                write(&after[..close], &mut out);
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The parameters of `params` that are one of the calling rule's own inputs, or a part of one that is an
/// object, passed on unchanged; and what a refusal calls that input.
pub(crate) fn passed_inputs(params: &Dict, context: &ExecutionContext<'_>) -> BTreeMap<String, String> {
    let mut names = BTreeMap::new();
    for (parameter, value) in params.iter() {
        let Value::Str(text) = value else { continue };
        let Some(path) = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) else { continue };
        let (input, part) = path.split_once('.').map_or((path, None), |(input, part)| (input, Some(part)));
        // A name the rule has set itself holds its own value, not the input.
        if !placeholder_path(path) || context.vars.contains_key(input) {
            continue;
        }
        let name = context.budget.input_name(input);
        match (context.params.get(input), part) {
            (Some(_), None) => names.insert(parameter.clone(), name),
            (Some(Value::Dict(_)), Some(part)) => names.insert(parameter.clone(), format!("{name}.{part}")),
            _ => None,
        };
    }
    names
}

/// An exact `{path}` keeps the value's type, other text is interpolated, and non-text values
/// pass through.
pub fn resolve_params(params: &Dict, context: &ExecutionContext<'_>) -> Dict {
    params
        .iter()
        .map(|(key, value)| {
            let resolved = match value {
                Value::Str(text) => match text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
                    Some(path) if placeholder_path(path) => context.resolve_field(path),
                    _ => Value::str(resolve_template(text, context)),
                },
                other => other.clone(),
            };
            (key.clone(), resolved)
        })
        .collect()
}
