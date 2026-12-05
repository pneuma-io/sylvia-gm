//! The owner's shared command parameter checks: Python's `_required_text`, `_optional_text`,
//! `_optional_bool`, the integer and artifact-id checks, and a store failure as a reply.
//!
//! A leaf: every command file uses these, so none of them lives in a feature file.

use sylvia_base::{CodedResult, Json, JsonMap};

/// A store failure as a handler's error: a rejection Python's owner catches keeps its code,
/// message and class; behaviour the port has not reached yet (`StoreError::NotPorted`) answers
/// `rust_port_pending`, as every unported branch does; anything else is the owner's internal
/// error.
pub(crate) fn store_error(error: sylvia_store::StoreError) -> sylvia_base::CodedError {
    if let sylvia_store::StoreError::NotPorted(what) = &error {
        return sylvia_base::CodedError::new(
            crate::dispatch_types::PORT_PENDING,
            format!("not yet ported: {what}"),
        );
    }
    error.rejection().unwrap_or_else(|| sylvia_base::CodedError::new("internal_error", error.to_string()))
}

/// `_required_artifact_id(payload, key)`: a nonempty string matching
/// `[A-Za-z0-9][A-Za-z0-9._-]{0,127}` in full.
pub(crate) fn required_artifact_id(params: &JsonMap, key: &str) -> CodedResult<String> {
    let value = required(params, key)?;
    let mut characters = value.chars();
    let first_ok = characters.next().is_some_and(|first| first.is_ascii_alphanumeric());
    let rest_ok = characters.all(|character| character.is_ascii_alphanumeric() || "._-".contains(character));
    if !first_ok || !rest_ok || value.chars().count() > 128 {
        return Err(protocol(&format!("{key} is not a safe artifact identity")));
    }
    Ok(value)
}

/// `_optional_bool(payload, key)`: absent is `False`; anything present must be a boolean
/// (`null` included).
pub(crate) fn optional_bool(params: &JsonMap, key: &str) -> CodedResult<bool> {
    match params.get(key) {
        None => Ok(false),
        Some(Json::Bool(value)) => Ok(*value),
        Some(_) => Err(protocol(&format!("{key} must be a boolean"))),
    }
}

/// `Path.resolve(strict=True)`, without Windows' `\\?\` prefix, which pathlib does not show.
pub(crate) fn resolve_strict(path: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    let resolved = std::fs::canonicalize(path)?;
    let text = resolved.to_string_lossy();
    Ok(if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        std::path::PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        std::path::PathBuf::from(rest)
    } else {
        resolved
    })
}

/// `_optional_text(payload, key)`: absent or `null` is `None`; anything else must be a
/// nonempty string.
pub(crate) fn optional_text(params: &JsonMap, key: &str) -> CodedResult<Option<String>> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(_) => required(params, key).map(Some),
    }
}

/// `_required_nonnegative_int(payload, key)`: an integer, not a bool, at least zero. An integer
/// beyond 64 bits, which Python would take, is refused as a declared limit.
pub(crate) fn required_nonnegative_int(params: &JsonMap, key: &str) -> CodedResult<i64> {
    match params.get(key) {
        Some(Json::Number(number)) if number.as_i64().is_some_and(|value| value >= 0) => {
            Ok(number.as_i64().unwrap_or_default())
        }
        Some(Json::Number(number)) if number.is_u64() => Err(sylvia_base::CodedError::new(
            "internal_error",
            format!("{key} is beyond the Rust owner's 64-bit integer limit"),
        )),
        _ => Err(protocol(&format!("{key} must be a nonnegative integer"))),
    }
}

/// `_required_text(params, key)` as a handler's error.
pub(crate) fn required(params: &JsonMap, key: &str) -> CodedResult<String> {
    crate::dispatch_types::required_text(params, key).map_err(|failure| match failure {
        crate::dispatch_types::Failure::Rejected(error) => error,
        _ => unreachable!("a missing parameter is a rejection"),
    })
}

/// `OwnerProtocolError(message)`.
pub(crate) fn protocol(message: &str) -> sylvia_base::CodedError {
    sylvia_base::CodedError::rejected(message).with_error_type("OwnerProtocolError")
}

/// `_optional_nonnegative_int(params, key)`: absent or `null` is `None`.
pub(crate) fn optional_nonnegative_int(params: &JsonMap, key: &str) -> CodedResult<Option<i64>> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(_) => crate::commands::params::required_nonnegative_int(params, key).map(Some),
    }
}

/// A flag in a reply or a stored record: only `true` is set. Python's `bool()` also counted any
/// other truthy value (`1`, `"yes"`, a non-empty list); those are no longer a flag (#628, VO4).
pub(crate) fn flag(value: Option<&Json>) -> bool {
    value == Some(&Json::Bool(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_true_is_a_flag() {
        assert!(flag(Some(&json!(true))));
        for value in [json!(false), json!(null), json!(1), json!("yes"), json!([true]), json!({"x": 1})] {
            assert!(!flag(Some(&value)), "{value}");
        }
        assert!(!flag(None));
    }
}
