//! Typed reads of the JSON values providers send and Sylvia builds (#628): text is text, a flag
//! is `true`, and a value of another type is not taken as one by accident.

use sylvia_base::Json;

/// The text of a value: text as it is, nothing for `null` (or a missing value), and any other
/// value as its compact JSON (`5`, `true`, `{"a":1}`).
pub fn text_of(value: &Json) -> String {
    match value {
        Json::String(text) => text.clone(),
        Json::Null => String::new(),
        other => other.to_string(),
    }
}

/// [`text_of`] a value that may be missing.
pub fn text_or_empty(value: Option<&Json>) -> String {
    value.map(text_of).unwrap_or_default()
}

/// Text that is there and not empty.
pub fn nonempty_text(value: Option<&Json>) -> Option<&str> {
    value.and_then(Json::as_str).filter(|text| !text.is_empty())
}

/// Whether a value is there: anything but a missing value, `null`, `false`, empty text, or an
/// empty list or object. (Python's truthiness also took `0` as unset.)
pub fn is_set(value: Option<&Json>) -> bool {
    match value {
        None | Some(Json::Null | Json::Bool(false)) => false,
        Some(Json::String(text)) => !text.is_empty(),
        Some(Json::Array(items)) => !items.is_empty(),
        Some(Json::Object(map)) => !map.is_empty(),
        Some(_) => true,
    }
}

/// A flag: set only when it is `true`.
pub fn flag(value: Option<&Json>) -> bool {
    matches!(value, Some(Json::Bool(true)))
}

/// A list that is there and not empty.
pub fn nonempty_list(value: Option<&Json>) -> Option<&Vec<Json>> {
    value.and_then(Json::as_array).filter(|items| !items.is_empty())
}

/// An object that is there and not empty.
pub fn nonempty_object(value: Option<&Json>) -> Option<&sylvia_base::JsonMap> {
    value.and_then(Json::as_object).filter(|map| !map.is_empty())
}

/// The items of a list; nothing for `null` or a missing value. `Err` with the value's JSON type
/// for anything else, where Python iterated a dict's keys or a string's characters.
pub fn list_items(value: Option<&Json>) -> Result<&[Json], &'static str> {
    match value {
        None | Some(Json::Null) => Ok(&[]),
        Some(Json::Array(items)) => Ok(items),
        Some(other) => Err(json_type(other)),
    }
}

/// A value without the shape its reader needs: a provider reply, or one of Sylvia's own messages,
/// that is not what the code reading it expects (#628). It never reaches players: every caller
/// turns it into one of the fixed provider sentences. The text names the JSON types involved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Malformed(pub String);

impl Malformed {
    /// A field read from a value that is not an object (or lacks it).
    pub fn no_field(value: &Json, name: &str) -> Self {
        Self(format!("a JSON {} has no field {name:?}", json_type(value)))
    }
}

/// The JSON type of a value, for messages.
pub fn json_type(value: &Json) -> &'static str {
    match value {
        Json::Null => "null",
        Json::Bool(_) => "boolean",
        Json::Number(_) => "number",
        Json::String(_) => "text",
        Json::Array(_) => "list",
        Json::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn text_is_text_and_other_values_are_their_json() {
        assert_eq!(text_of(&json!("a b")), "a b");
        assert_eq!(text_of(&json!(null)), "");
        assert_eq!(text_of(&json!(5)), "5");
        assert_eq!(text_of(&json!(true)), "true");
        assert_eq!(text_of(&json!({"a": 1})), r#"{"a":1}"#);
        assert_eq!(text_of(&json!(["x"])), r#"["x"]"#);
        assert_eq!(text_or_empty(None), "");
    }

    #[test]
    fn a_value_is_set_unless_null_false_or_empty() {
        for unset in
            [None, Some(json!(null)), Some(json!(false)), Some(json!("")), Some(json!([])), Some(json!({}))]
        {
            assert!(!is_set(unset.as_ref()), "{unset:?}");
        }
        for set in [json!(true), json!(0), json!(1), json!("x"), json!([0]), json!({"a": null})] {
            assert!(is_set(Some(&set)), "{set}");
        }
        assert!(flag(Some(&json!(true))) && !flag(Some(&json!(1))) && !flag(Some(&json!("true"))));
    }

    #[test]
    fn nonempty_text_is_only_text() {
        assert_eq!(nonempty_text(Some(&json!("x"))), Some("x"));
        assert_eq!(nonempty_text(Some(&json!(""))), None);
        assert_eq!(nonempty_text(Some(&json!(5))), None);
        assert_eq!(nonempty_text(None), None);
    }
}
