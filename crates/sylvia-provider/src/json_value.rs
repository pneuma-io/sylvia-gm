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
    fn nonempty_text_is_only_text() {
        assert_eq!(nonempty_text(Some(&json!("x"))), Some("x"));
        assert_eq!(nonempty_text(Some(&json!(""))), None);
        assert_eq!(nonempty_text(Some(&json!(5))), None);
        assert_eq!(nonempty_text(None), None);
    }
}
