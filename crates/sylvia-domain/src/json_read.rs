//! Typed reads of JSON values (#628): a record parser takes each value as the JSON type it must
//! have, instead of with Python's rules (`str()` of anything, a string iterated as characters, a
//! mapping as its keys, `True == 1`).
//!
//! A value of the wrong type is a damaged record. It fails as the same kind of error Python's
//! read failed with, so whoever caught it before catches it now and whatever let it through as an
//! internal fault still does: a missing member is a `KeyError`, a value of the wrong type a
//! `TypeError`. Only the text is Sylvia's (`differences.md`, "Value parsing", `VD*`).

use crate::error::{DomainError, DomainResult};
use sylvia_base::Json;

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

/// Whether `value` is a JSON object whose members are exactly `names` (in any order).
pub fn has_exact_keys(value: &Json, names: &[&str]) -> bool {
    matches!(value, Json::Object(map)
        if map.len() == names.len() && names.iter().all(|name| map.contains_key(*name)))
}

/// Whether a flag is set: only `true` sets it; absent, `null` and `false` do not.
pub fn is_true(value: Option<&Json>) -> bool {
    value == Some(&Json::Bool(true))
}

/// Whether a list or mapping has members (Python's truthiness, for containers only).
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
    }
}
