//! Building and reading the JSON maps that tool results and saved records are made of.

use sylvia_base::{Json, JsonMap};

/// A map of these entries, in this order.
pub(crate) fn object(pairs: Vec<(&str, Json)>) -> JsonMap {
    pairs.into_iter().map(|(key, value)| (key.to_owned(), value)).collect()
}

/// Whether a JSON value counts as set: not null, false, zero or empty.
pub(crate) fn truthy(value: &Json) -> bool {
    match value {
        Json::Null => false,
        Json::Bool(flag) => *flag,
        Json::Number(number) => number.as_f64() != Some(0.0),
        Json::String(text) => !text.is_empty(),
        Json::Array(items) => !items.is_empty(),
        Json::Object(map) => !map.is_empty(),
    }
}

/// A tool's failed result: `{"success": false, "error": ...}`.
pub(crate) fn failure(error: impl Into<String>) -> Json {
    Json::Object(object(vec![("success", Json::Bool(false)), ("error", Json::String(error.into()))]))
}
