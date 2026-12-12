//! Stored JSON text: the canonical text the store writes ([`dump`]), the strict read of it
//! ([`load_json`], [`load_payload`]), Python's plain `json.loads` ([`json_loads`]) and a JSON
//! value bound as a SQLite parameter ([`bind_json`]).
//!
//! A leaf: it uses only [`crate::error`], so any family can use it without depending on another
//! family.

use crate::error::{value_error, StoreError, StoreResult};
use rusqlite::types::Value;
use sylvia_base::json::{dumps, Dump};
use sylvia_base::{Json, JsonMap};

/// A JSON object (a map or a value) from `(key, value)` pairs, in their order.
pub(crate) fn object<'a, T: From<JsonMap>>(pairs: impl IntoIterator<Item = (&'a str, Json)>) -> T {
    T::from(pairs.into_iter().map(|(key, value)| (key.to_owned(), value)).collect::<JsonMap>())
}

/// `_dump`: the canonical stored text (sorted keys, compact, UTF-8).
pub(crate) fn dump(value: &Json) -> String {
    dumps(value, Dump::CANONICAL)
}

/// `_decode_canonical_json`: the stored text must parse, refusing non-standard constants, and
/// be exactly the canonical text of its value (which also refuses repeated members).
pub(crate) fn load_json(text: &str) -> StoreResult<Json> {
    // `_decode_canonical_json`: `json.loads` with `_reject_duplicate_members` and
    // `_reject_nonstandard_constant`. Text it refuses raises its `JSONDecodeError`; each hook its
    // own `ValueError`; a number that overflows to infinity fails `owned_json_value`'s
    // `TypeError`; only text it reads that is not the exact canonical form is the
    // canonical-representation error.
    use sylvia_base::json::{loads_hooked, HookFailure, HookPolicy};
    let parsed = match loads_hooked(text, HookPolicy { refuse_duplicates: true, refuse_constants: true }) {
        Ok(hooked) if hooked.non_finite => {
            return Err(sylvia_domain::DomainError::type_error("Value is not JSON-compatible").into())
        }
        Ok(hooked) => hooked.value,
        Err(HookFailure::Decode(error)) => {
            return Err(StoreError::Coded(
                sylvia_base::CodedError::rejected(error.to_string()).with_error_type("JSONDecodeError"),
            ))
        }
        Err(HookFailure::Duplicate(_)) => {
            return Err(value_error("Canonical JSON object members must be unique"))
        }
        Err(HookFailure::Constant(_)) => {
            return Err(value_error("Canonical JSON constants must be finite and standard"))
        }
        Err(HookFailure::Unsupported(error)) => return Err(crate::error::json_error(error)),
    };
    if dump(&parsed) != text {
        return Err(value_error("Stored JSON is not the exact canonical representation"));
    }
    Ok(parsed)
}

/// `_load_payload`: a canonical JSON object.
pub(crate) fn load_payload(text: &str) -> StoreResult<JsonMap> {
    match load_json(text)? {
        Json::Object(map) => Ok(map),
        _ => Err(StoreError::Other("Stored payload must be a canonical JSON object".into())),
    }
}

/// `json.loads(text)`: a `JSONDecodeError` is a `ValueError`.
pub(crate) fn json_loads(text: &str) -> StoreResult<Json> {
    sylvia_base::json::loads(text).map_err(crate::error::json_error)
}

/// A JSON value bound as a SQLite parameter, as `sqlite3` binds the object it parses to.
pub(crate) fn bind_json(value: &Json) -> StoreResult<Value> {
    Ok(match value {
        Json::Null => Value::Null,
        Json::Bool(flag) => Value::Integer(i64::from(*flag)),
        Json::Number(number) => match (number.as_i64(), number.as_f64()) {
            (Some(integer), _) => Value::Integer(integer),
            (None, Some(_)) if number.is_u64() => {
                return Err(StoreError::Other("Python int too large to convert to SQLite INTEGER".into()))
            }
            (None, Some(float)) => Value::Real(float),
            (None, None) => return Err(StoreError::Other("unsupported number".into())),
        },
        Json::String(text) => Value::Text(text.clone()),
        other => {
            return Err(StoreError::Other(format!(
                "Error binding parameter 1: type '{}' is not supported",
                json_type(other)
            )))
        }
    })
}

/// `sqlite_session._load_value` / `_load_payload`: canonical session JSON, an object.
pub(crate) fn session_payload(text: &str) -> StoreResult<JsonMap> {
    // `owned_json_value(json.loads(value))`: plain `json.loads` (a repeated member keeps the last,
    // which the canonical check then refuses), and `NaN`, `Infinity` or a number that overflows
    // to infinity fail `owned_json_value`'s `TypeError`.
    use sylvia_base::json::{loads_hooked, HookFailure, HookPolicy};
    let parsed = match loads_hooked(text, HookPolicy::default()) {
        Ok(hooked) if hooked.non_finite => {
            return Err(sylvia_domain::DomainError::type_error("Value is not JSON-compatible").into())
        }
        Ok(hooked) => hooked.value,
        Err(HookFailure::Decode(error)) => {
            return Err(StoreError::Coded(
                sylvia_base::CodedError::rejected(error.to_string()).with_error_type("JSONDecodeError"),
            ))
        }
        Err(HookFailure::Unsupported(error)) => return Err(crate::error::json_error(error)),
        // Both hooks are off, so neither refusal can come back.
        Err(HookFailure::Duplicate(_) | HookFailure::Constant(_)) => {
            return Err(StoreError::Other("session JSON hooks refused a value they do not check".into()))
        }
    };
    if dump(&parsed) != text {
        return Err(crate::error::value_error("Stored session JSON is not canonical"));
    }
    match parsed {
        Json::Object(map) => Ok(map),
        _ => Err(crate::error::value_error("Stored session message content is not an object")),
    }
}

/// A stored JSON value that must be a string; any other value is a damaged record.
pub(crate) fn json_string(value: &Json) -> StoreResult<String> {
    value.as_str().map(str::to_owned).ok_or_else(|| StoreError::Other("Stored JSON value is not text".into()))
}

/// A JSON integer that fits in 64 bits; `None` for a bool, a float, text or anything else.
pub(crate) fn json_int(value: &Json) -> Option<i64> {
    match value {
        Json::Number(number) => number.as_i64(),
        _ => None,
    }
}

/// `value[key]` of a stored JSON object; a missing member or a value that is not an object is a
/// damaged record.
pub(crate) fn field<'a>(value: &'a Json, key: &str) -> StoreResult<&'a Json> {
    optional_field(value, key)?.ok_or_else(|| StoreError::Other(format!("Stored JSON has no {key}")))
}

/// `value.get(key)` of a stored JSON object; a value that is not an object is a damaged record.
pub(crate) fn optional_field<'a>(value: &'a Json, key: &str) -> StoreResult<Option<&'a Json>> {
    match value {
        Json::Object(map) => Ok(map.get(key)),
        other => Err(StoreError::Other(format!("Stored JSON {} is not an object", json_type(other)))),
    }
}

/// A JSON value's type, for messages.
pub(crate) fn json_type(value: &Json) -> &'static str {
    match value {
        Json::Null => "null",
        Json::Bool(_) => "boolean",
        Json::Number(_) => "number",
        Json::String(_) => "string",
        Json::Array(_) => "array",
        Json::Object(_) => "object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_integers_and_text_are_read_by_type() {
        assert_eq!(json_int(&json!(8)), Some(8));
        // Python's `int()` took a bool, a float and a numeric string; these are not integers.
        for value in [json!(true), json!(8.0), json!(8.5), json!("8"), json!(null), json!([8])] {
            assert_eq!(json_int(&value), None, "{value}");
        }
        assert_eq!(json_string(&json!("plan-1")).unwrap(), "plan-1");
        // Python's `str()` gave "True", "None" and "5"; a stored identity is text or damaged.
        for value in [json!(true), json!(null), json!(5), json!(["plan-1"])] {
            assert!(json_string(&value).is_err(), "{value}");
        }
    }

    #[test]
    fn stored_json_members_are_read_from_objects() {
        let record = json!({"plan_id": "plan-1", "empty": null});
        assert_eq!(field(&record, "plan_id").unwrap(), &json!("plan-1"));
        assert!(field(&record, "missing").is_err());
        assert_eq!(optional_field(&record, "missing").unwrap(), None);
        // Python's `.get` on a list or string raised `AttributeError`, an internal fault.
        assert!(optional_field(&json!(["plan_id"]), "plan_id").is_err());
        assert_eq!(json_type(&json!({})), "object");
    }

    #[test]
    fn json_values_compare_as_json() {
        // Python's `==`: `True == 1` and `1 == 1.0`. Stored values now compare by type.
        assert_ne!(json!(true), json!(1));
        assert_ne!(json!(1.0), json!(1));
        assert_eq!(json!({"a": 1, "b": "x"}), json!({"b": "x", "a": 1}), "member order is ignored");
    }
}
