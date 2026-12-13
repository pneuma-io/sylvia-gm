//! A tool call's arguments parsed into a type where they enter
//! (`docs/architecture/tool-arguments.md`).
//!
//! Each tool declares a `#[derive(Deserialize)]` struct for its arguments and calls [`parse`]
//! once; the handler then reads fields, never the map. The text types here carry the checks
//! tools share, so a parsed value never needs checking again. A reply is a `#[derive(Serialize)]`
//! struct too, turned into its fields by [`fields`].

use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize};
use sylvia_base::JsonMap;

/// The arguments as `T`, or why they don't fit it.
pub(crate) fn parse<T: DeserializeOwned>(arguments: &JsonMap) -> Result<T, serde_json::Error> {
    T::deserialize(arguments)
}

/// A reply struct's fields, in declaration order. `T` serializes to an object.
pub(crate) fn fields<T: Serialize>(reply: &T) -> JsonMap {
    serde_json::to_value(reply)
        .and_then(serde_json::from_value)
        .expect("a tool reply serializes to a JSON object")
}

/// Text that is not empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NonEmpty(pub(crate) String);

impl<'de> Deserialize<'de> for NonEmpty {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        if text.is_empty() {
            return Err(D::Error::custom("expected text that is not empty"));
        }
        Ok(Self(text))
    }
}

/// Text that is not only whitespace. The value keeps its whitespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NonBlank(pub(crate) String);

impl<'de> Deserialize<'de> for NonBlank {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        if sylvia_base::text::strip(&text).is_empty() {
            return Err(D::Error::custom("expected text that is not blank"));
        }
        Ok(Self(text))
    }
}

/// For `#[serde(deserialize_with = "nullable")]` on an `Option` field: the field must be
/// present, and `null` reads as `None`. Without it serde reads a missing `Option` field as
/// `None` too.
pub(crate) fn nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(deserializer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct Example {
        name: NonBlank,
        #[serde(deserialize_with = "nullable")]
        parent: Option<NonEmpty>,
        #[serde(default)]
        limit: Option<i64>,
    }

    fn example(value: serde_json::Value) -> Result<Example, serde_json::Error> {
        parse(value.as_object().expect("an object"))
    }

    #[test]
    fn arguments_parse_into_their_type_or_are_refused() {
        assert_eq!(
            example(json!({"name": " a ", "parent": null})).unwrap(),
            Example { name: NonBlank(" a ".into()), parent: None, limit: None }
        );
        assert_eq!(example(json!({"name": "a", "parent": "p", "limit": 3})).unwrap().limit, Some(3));
        for refused in [
            json!({"name": "a"}),
            json!({"name": "  ", "parent": null}),
            json!({"name": "a", "parent": ""}),
            json!({"name": "a", "parent": null, "other": 1}),
            json!({"name": "a", "parent": null, "limit": 3.0}),
            json!({"name": "a", "parent": null, "limit": true}),
            json!({"name": 5, "parent": null}),
        ] {
            assert!(example(refused.clone()).is_err(), "{refused} parsed");
        }
    }
}
