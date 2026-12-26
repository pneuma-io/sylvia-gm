//! `{field.path}` interpolation against the context.

use super::context::ExecutionContext;
use crate::expr::value::{Dict, Value};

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
    fill(template, |path, out| out.push_str(&filled(path, context)))
}

/// What a template shows for `{path}`.
fn filled(path: &str, context: &ExecutionContext<'_>) -> String {
    match context.resolve_field(path) {
        Value::None => {
            context.record_failed_value(&format!("{{{path}}}"), "it has no value");
            String::new()
        }
        value => shown(&value),
    }
}

/// The steps of a written field's path, each `{name}` filled in from the context.
pub fn resolve_steps(template: &str, context: &ExecutionContext<'_>) -> Vec<String> {
    path_steps_with(template, |path| filled(path, context))
}

/// The steps of the path `template` with `value` at each `{path}`. The path is divided at the full
/// stops the rule wrote, before its values are filled in, so a filled-in value is part of one step
/// whatever is in it.
pub fn path_steps_with(template: &str, mut value: impl FnMut(&str) -> String) -> Vec<String> {
    let mut steps = Vec::new();
    let mut step = String::new();
    for piece in pieces(template) {
        match piece {
            Piece::Name(path) => step.push_str(&value(path)),
            Piece::Text(text) => {
                for (index, part) in text.split('.').enumerate() {
                    if index > 0 {
                        steps.push(std::mem::take(&mut step));
                    }
                    step.push_str(part);
                }
            }
        }
    }
    steps.push(step);
    steps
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

/// `template` with `write` called at each `{path}`.
fn fill(template: &str, mut write: impl FnMut(&str, &mut String)) -> String {
    let mut out = String::with_capacity(template.len());
    for piece in pieces(template) {
        match piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Name(path) => write(path, &mut out),
        }
    }
    out
}

/// A part of a template: its own text, or the path in a `{path}`.
enum Piece<'t> {
    Text(&'t str),
    Name(&'t str),
}

/// A template's parts in order. Matches are found left to right without overlaps, so a `{` that
/// opens no valid placeholder is text, and is skipped one character at a time.
fn pieces(template: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        match after.find('}').filter(|&close| placeholder_path(&after[..close])) {
            Some(close) => {
                pieces.push(Piece::Text(&rest[..open]));
                pieces.push(Piece::Name(&after[..close]));
                rest = &after[close + 1..];
            }
            None => {
                pieces.push(Piece::Text(&rest[..=open]));
                rest = after;
            }
        }
    }
    pieces.push(Piece::Text(rest));
    pieces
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
