//! Typed reads of JSON values: a record parser takes each value as the JSON type it must have,
//! never coerced (`str()` of anything, a string iterated as characters, a mapping as its keys,
//! `True == 1`).
//!
//! A value of the wrong type is a damaged record. It fails as the same kind of error the
//! coercing read failed with, so whoever caught it before catches it now and whatever let it
//! through as an internal fault still does: a missing member is a `KeyError`, a value of the
//! wrong type a `TypeError`. Only the text is Sylvia's (`differences.md`, "Value parsing", `VD*`).

use crate::error::{DomainError, DomainResult};
use sylvia_base::{Json, JsonMap};

/// The object a `json!({...})` literal built.
pub(crate) fn into_object(value: Json) -> JsonMap {
    let Json::Object(map) = value else { unreachable!("built as an object") };
    map
}

/// The JSON type of a value, for messages.
pub fn json_type(value: &Json) -> &'static str {
    match value {
        Json::Null => "null",
        Json::Bool(_) => "boolean",
        Json::Number(_) => "number",
        Json::String(_) => "string",
        Json::Array(_) => "array",
        Json::Object(_) => "object",
    }
}

fn wrong_type(value: &Json, wanted: &str) -> DomainError {
    DomainError::uncaught("TypeError", format!("JSON {} is not {wanted}", json_type(value)))
}

/// `value[key]` of a JSON object. A missing member is a `KeyError` and a value that is not an
/// object a `TypeError`.
pub fn member<'a>(value: &'a Json, key: &str) -> DomainResult<&'a Json> {
    optional_member(value, key)?
        .ok_or_else(|| DomainError::uncaught("KeyError", format!("JSON object has no member {key:?}")))
}

/// `value.get(key)` of a JSON object; a value that is not an object is a `TypeError`.
pub fn optional_member<'a>(value: &'a Json, key: &str) -> DomainResult<Option<&'a Json>> {
    match value {
        Json::Object(map) => Ok(map.get(key)),
        other => Err(wrong_type(other, "an object")),
    }
}

/// A JSON string's text; any other value is a `TypeError`.
pub fn text(value: &Json) -> DomainResult<&str> {
    value.as_str().ok_or_else(|| wrong_type(value, "text"))
}

/// A JSON string's text, owned.
pub fn owned_text(value: &Json) -> DomainResult<String> {
    text(value).map(str::to_owned)
}

/// A JSON array's items; any other value is a `TypeError`.
pub fn list(value: &Json) -> DomainResult<&[Json]> {
    match value {
        Json::Array(items) => Ok(items),
        other => Err(wrong_type(other, "a list")),
    }
}

/// The text Sylvia has always shown or hashed for a value: text as written, anything else in
/// the notation 0.4.1 used (`None`, `True`, `1.5`, `['a']`). It is kept, not refused, where that
/// text is itself the contract: what the model reads, and what the context ledger hashes and
/// measures (`differences.md` VA2). Reading an identity or a key uses [`text`] instead.
pub fn python_text(value: &Json) -> String {
    match value {
        Json::String(text) => text.clone(),
        other => sylvia_base::text::repr_json(other),
    }
}

/// Whether two values are the same data: JSON equality, except that numbers compare by value, so
/// `10` and `10.0` are the same number (Sylvia's own records hold a whole number either way). A
/// boolean is never a number (`true` is not `1`). Used where Sylvia compares a value with another
/// copy of it, such as what the model already holds against the current state (VA4).
pub fn same_value(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Number(x), Json::Number(y)) => match (x.as_i64(), y.as_i64(), x.as_u64(), y.as_u64()) {
            (Some(x), Some(y), _, _) => x == y,
            (_, _, Some(x), Some(y)) => x == y,
            _ => match (x.as_f64(), y.as_f64()) {
                (Some(p), Some(q)) => number_eq(x, p, y, q),
                _ => false,
            },
        },
        (Json::Array(x), Json::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same_value(p, q))
        }
        (Json::Object(x), Json::Object(y)) => same_object(x, y),
        _ => a == b,
    }
}

/// [`same_value`] for two objects.
pub fn same_object(a: &JsonMap, b: &JsonMap) -> bool {
    a.len() == b.len()
        && a.iter().all(|(key, value)| b.get(key).is_some_and(|other| same_value(value, other)))
}

/// [`same_object`] for two objects that may each be absent.
pub fn same_optional_object(a: Option<&JsonMap>, b: Option<&JsonMap>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => same_object(a, b),
        _ => false,
    }
}

/// An integer and a float are the same number only when the float is exactly that integer.
fn number_eq(x: &serde_json::Number, p: f64, y: &serde_json::Number, q: f64) -> bool {
    let integer = |n: &serde_json::Number| n.as_i64().map(i128::from).or_else(|| n.as_u64().map(i128::from));
    match (integer(x), integer(y)) {
        (Some(i), None) => q.fract() == 0.0 && q.abs() < 2f64.powi(100) && q as i128 == i,
        (None, Some(i)) => p.fract() == 0.0 && p.abs() < 2f64.powi(100) && p as i128 == i,
        _ => p == q,
    }
}

/// A JSON array's items, owned; any other value is a `TypeError`.
pub fn list_items(value: &Json) -> DomainResult<Vec<Json>> {
    list(value).map(<[Json]>::to_vec)
}

/// A value used as a key or an id must be a scalar: a list or mapping is a `TypeError`, as it
/// was when hashing failed (only the text is Sylvia's).
pub fn scalar(value: &Json) -> DomainResult<()> {
    match value {
        Json::Array(_) | Json::Object(_) => Err(wrong_type(value, "a key")),
        _ => Ok(()),
    }
}

/// Whether `container` holds `item`: one of a list's items (compared with [`same_value`]), one of
/// a mapping's keys (a key is text; a list or mapping as the key is a `TypeError`), or, for text,
/// a part of it (the item must be text too). Any other container is a `TypeError`.
pub fn holds(item: &Json, container: &Json) -> DomainResult<bool> {
    match container {
        Json::Array(items) => Ok(items.iter().any(|member| same_value(member, item))),
        Json::Object(map) => {
            scalar(item)?;
            Ok(item.as_str().is_some_and(|key| map.contains_key(key)))
        }
        Json::String(whole) => Ok(whole.contains(text(item)?)),
        other => Err(wrong_type(other, "a list, mapping or text")),
    }
}

/// Whether `value` is a JSON object whose members are exactly `names` (in any order).
pub fn has_exact_keys(value: &Json, names: &[&str]) -> bool {
    matches!(value, Json::Object(map)
        if map.len() == names.len() && names.iter().all(|name| map.contains_key(*name)))
}

/// Whether a flag is set: only `true` sets it; absent, `null` and `false` do not.
pub fn is_true(value: Option<&Json>) -> bool {
    value == Some(&Json::Bool(true))
}

/// Whether a value is set: anything but `null`, `false`, empty text, an empty list or an empty
/// mapping. A number is always set, `0` included (VA3).
pub fn is_set(value: &Json) -> bool {
    match value {
        Json::Null | Json::Bool(false) => false,
        Json::String(text) => !text.is_empty(),
        Json::Array(items) => !items.is_empty(),
        Json::Object(map) => !map.is_empty(),
        _ => true,
    }
}

/// Whether a list or mapping has members.
pub fn has_items(value: &Json) -> bool {
    match value {
        Json::Array(items) => !items.is_empty(),
        Json::Object(map) => !map.is_empty(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn raised<T: std::fmt::Debug>(result: DomainResult<T>) -> (&'static str, String) {
        let error = result.expect_err("a refusal");
        (error.python_class(), error.message().to_owned())
    }

    #[test]
    fn reads_refuse_the_wrong_type_as_the_same_kind_of_error() {
        assert_eq!(member(&json!({"a": 1}), "a").unwrap(), &json!(1));
        assert_eq!(raised(member(&json!({}), "a")), ("KeyError", "JSON object has no member \"a\"".into()));
        assert_eq!(raised(member(&json!([]), "a")), ("TypeError", "JSON array is not an object".into()));
        assert_eq!(optional_member(&json!({}), "a").unwrap(), None);
        assert_eq!(
            raised(optional_member(&json!("x"), "a")),
            ("TypeError", "JSON string is not an object".into())
        );
        assert_eq!(text(&json!("x")).unwrap(), "x");
        assert_eq!(raised(text(&json!(5))), ("TypeError", "JSON number is not text".into()));
        assert_eq!(list(&json!([1])).unwrap(), &[json!(1)]);
        assert_eq!(raised(list(&json!("ab"))), ("TypeError", "JSON string is not a list".into()));
        assert_eq!(raised(list(&json!({"k": 1}))), ("TypeError", "JSON object is not a list".into()));
    }

    #[test]
    fn shapes_and_flags_are_typed() {
        assert!(has_exact_keys(&json!({"key": 1, "namespace": 2}), &["namespace", "key"]));
        assert!(!has_exact_keys(&json!(["namespace", "key"]), &["namespace", "key"]));
        assert!(!has_exact_keys(&json!({"key": 1}), &["namespace", "key"]));
        assert!(is_true(Some(&json!(true))));
        assert!(!is_true(Some(&json!(1))) && !is_true(Some(&json!("yes"))) && !is_true(None));
        assert!(has_items(&json!([0])) && has_items(&json!({"a": null})));
        assert!(!has_items(&json!([])) && !has_items(&json!("text")) && !has_items(&json!(1)));
        assert!(same_value(&json!({"hp": 10, "x": [1.5]}), &json!({"x": [1.5], "hp": 10.0})));
        assert!(!same_value(&json!(true), &json!(1)) && !same_value(&json!(1), &json!(1.5)));
        assert!(same_value(&json!(9007199254740992_i64), &json!(9007199254740992.0)));
        assert!(!same_value(&json!(9007199254740993_i64), &json!(9007199254740992.0)));
        assert!(is_set(&json!(0)) && is_set(&json!("x")) && is_set(&json!([0])));
        assert!(
            !is_set(&json!(null)) && !is_set(&json!(false)) && !is_set(&json!("")) && !is_set(&json!({}))
        );
        assert_eq!(python_text(&json!("x")), "x");
        assert_eq!(python_text(&json!(null)), "None");
        assert_eq!(python_text(&json!([1, true, 1.5])), "[1, True, 1.5]");
    }
}
