//! Stored JSON text: the canonical text the store writes ([`dump`]), the strict read of it
//! ([`load_json`], [`load_payload`]), Python's plain `json.loads` ([`json_loads`]) and a JSON
//! value bound as a SQLite parameter ([`bind_json`]).
//!
//! A leaf: it uses only [`crate::error`], so any family can use it without depending on another
//! family.

use crate::error::{value_error, StoreError, StoreResult};
use rusqlite::types::Value;
use sylvia_base::pyjson::{dumps, Dump};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::pyops::py_type_name;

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
    use sylvia_base::pyjson::{loads_hooked, HookFailure, HookPolicy};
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
    sylvia_base::pyjson::loads(text).map_err(crate::error::json_error)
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
                py_type_name(other)
            )))
        }
    })
}

/// `sqlite_session._load_value` / `_load_payload`: canonical session JSON, an object.
pub(crate) fn session_payload(text: &str) -> StoreResult<JsonMap> {
    // `owned_json_value(json.loads(value))`: plain `json.loads` (a repeated member keeps the last,
    // which the canonical check then refuses), and `NaN`, `Infinity` or a number that overflows
    // to infinity fail `owned_json_value`'s `TypeError`.
    use sylvia_base::pyjson::{loads_hooked, HookFailure, HookPolicy};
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
