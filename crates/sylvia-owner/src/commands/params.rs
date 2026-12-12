//! Typed request parameters. Each command's parameters parse into a struct before its handler
//! runs; a malformed one is refused with the reply the frontend already knows.

use sylvia_base::{CodedError, CodedResult, Json, JsonMap};

/// How one parameter reads from the request, and what a malformed one is refused with.
pub(crate) trait Param: Sized {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self>;
}

/// A command's parameters, parsed from the request.
pub(crate) trait FromParams: Sized {
    fn from_params(params: &JsonMap) -> CodedResult<Self>;
}

/// Declares a command's parameter struct, one field per key. Fields parse in declaration order,
/// so the first malformed one is the one refused.
macro_rules! params {
    ($(#[$meta:meta])* $vis:vis struct $name:ident { $($field:ident: $ty:ty),* $(,)? }) => {
        $(#[$meta])*
        $vis struct $name {
            $(pub(crate) $field: $ty,)*
        }

        impl $crate::commands::params::FromParams for $name {
            fn from_params(params: &sylvia_base::JsonMap) -> sylvia_base::CodedResult<Self> {
                Ok(Self {
                    $($field: $crate::commands::params::Param::read(
                        params.get(stringify!($field)),
                        stringify!($field),
                    )?,)*
                })
            }
        }
    };
}
pub(crate) use params;

/// A command without parameters ignores whatever the request sends.
impl FromParams for () {
    fn from_params(_: &JsonMap) -> CodedResult<Self> {
        Ok(())
    }
}

/// The raw parameters, for a command whose service reads them itself.
impl FromParams for JsonMap {
    fn from_params(params: &JsonMap) -> CodedResult<Self> {
        Ok(params.clone())
    }
}

pub(crate) fn parse<T: FromParams>(params: &JsonMap) -> CodedResult<T> {
    T::from_params(params)
}

/// One parameter, for a command whose reading depends on what earlier work found.
pub(crate) fn field<T: Param>(params: &JsonMap, key: &str) -> CodedResult<T> {
    T::read(params.get(key), key)
}

/// A nonempty string.
impl Param for String {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        match value {
            Some(Json::String(value)) if !value.is_empty() => Ok(value.clone()),
            _ => Err(protocol(&format!("{key} must be a nonempty string"))),
        }
    }
}

/// Absent or `null` is `None`; anything else must be a nonempty string.
impl Param for Option<String> {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        match value {
            None | Some(Json::Null) => Ok(None),
            Some(_) => String::read(value, key).map(Some),
        }
    }
}

/// Absent is `false`; anything present, `null` included, must be a boolean.
impl Param for bool {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        match value {
            None => Ok(false),
            Some(Json::Bool(value)) => Ok(*value),
            Some(_) => Err(protocol(&format!("{key} must be a boolean"))),
        }
    }
}

/// A boolean whose absence means `true`.
pub(crate) struct DefaultTrue(pub(crate) bool);

impl Param for DefaultTrue {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        match value {
            None => Ok(Self(true)),
            Some(_) => bool::read(value, key).map(Self),
        }
    }
}

/// Integer parameters are counts and revisions: an integer, not a bool, at least zero. One
/// beyond 64 bits is the owner's internal error, not a refusal.
impl Param for i64 {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        match value {
            Some(Json::Number(number)) if number.as_i64().is_some_and(|value| value >= 0) => {
                Ok(number.as_i64().unwrap_or_default())
            }
            Some(Json::Number(number)) if number.is_u64() => Err(CodedError::new(
                "internal_error",
                format!("{key} is beyond the Rust owner's 64-bit integer limit"),
            )),
            _ => Err(protocol(&format!("{key} must be a nonnegative integer"))),
        }
    }
}

/// Absent or `null` is `None`.
impl Param for Option<i64> {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        match value {
            None | Some(Json::Null) => Ok(None),
            Some(_) => i64::read(value, key).map(Some),
        }
    }
}

/// A JSON object.
impl Param for JsonMap {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        match value {
            Some(Json::Object(value)) => Ok(value.clone()),
            _ => Err(protocol(&format!("{key} must be an object"))),
        }
    }
}

/// A value for the provider settings, which check it themselves; absent is none.
impl Param for sylvia_provider::config::Data {
    fn read(value: Option<&Json>, _: &str) -> CodedResult<Self> {
        match value {
            None => Ok(Self::None),
            Some(value) => sylvia_provider::config::data_from_json(value)
                .map_err(crate::commands::provider_config::config_error),
        }
    }
}

/// The value as sent, `null` when absent, for a service that checks it itself.
impl Param for Json {
    fn read(value: Option<&Json>, _: &str) -> CodedResult<Self> {
        Ok(value.cloned().unwrap_or(Json::Null))
    }
}

/// The value as sent, `None` when absent.
impl Param for Option<Json> {
    fn read(value: Option<&Json>, _: &str) -> CodedResult<Self> {
        Ok(value.cloned())
    }
}

/// A parameter its command checks only after earlier work, so a malformed one is refused at the
/// same point as before: `get` reads it then.
pub(crate) struct Later<T> {
    value: Option<Json>,
    key: String,
    read: std::marker::PhantomData<T>,
}

impl<T: Param> Later<T> {
    pub(crate) fn get(&self) -> CodedResult<T> {
        T::read(self.value.as_ref(), &self.key)
    }
}

impl<T> Param for Later<T> {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        Ok(Self { value: value.cloned(), key: key.to_owned(), read: std::marker::PhantomData })
    }
}

/// A name safe to use as a file stem: `[A-Za-z0-9][A-Za-z0-9._-]{0,127}`.
#[derive(Debug, Clone)]
pub(crate) struct ArtifactId(pub(crate) String);

impl Param for ArtifactId {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        let value = String::read(value, key)?;
        let mut characters = value.chars();
        let first_ok = characters.next().is_some_and(|first| first.is_ascii_alphanumeric());
        let rest_ok =
            characters.all(|character| character.is_ascii_alphanumeric() || "._-".contains(character));
        if !first_ok || !rest_ok || value.chars().count() > 128 {
            return Err(protocol(&format!("{key} is not a safe artifact identity")));
        }
        Ok(Self(value))
    }
}

/// A malformed request: code `command_rejected`.
pub(crate) fn protocol(message: &str) -> CodedError {
    CodedError::rejected(message).with_error_type("OwnerProtocolError")
}

/// A refusal of a well-formed request: code `command_rejected`.
pub(crate) fn rejected(message: &str) -> CodedError {
    CodedError::rejected(message).with_error_type("CommandRejected")
}

/// A refusal with its own code.
pub(crate) fn refused(code: &str, message: impl Into<String>) -> CodedError {
    CodedError::new(code, message).with_error_type("CommandRejected")
}

/// A store failure as a handler's error: a store rejection keeps its code, message and kind;
/// a store path that answers `NotPorted` is `rust_port_pending`; anything else is internal.
pub(crate) fn store_error(error: sylvia_store::StoreError) -> CodedError {
    if let sylvia_store::StoreError::NotPorted(what) = &error {
        return CodedError::new("rust_port_pending", format!("not yet ported: {what}"));
    }
    error.rejection().unwrap_or_else(|| CodedError::new("internal_error", error.to_string()))
}

/// `canonicalize` without Windows' `\\?\` prefix.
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

/// A flag in a reply or a stored record: only `true` is set.
pub(crate) fn flag(value: Option<&Json>) -> bool {
    value == Some(&Json::Bool(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    params! {
        struct Sample {
            name: String, note: Option<String>, count: i64, later: Option<i64>, ready: bool, raw: Json,
        }
    }

    fn sample(value: Json) -> CodedResult<Sample> {
        parse(value.as_object().unwrap())
    }

    fn refusal(value: Json) -> (String, String, Option<&'static str>) {
        let error = sample(value).err().unwrap();
        (error.code, error.message, error.error_type)
    }

    #[test]
    fn parameters_parse_in_declaration_order_with_their_refusals() {
        let parsed = sample(json!({"name": "a", "note": null, "count": 3, "ready": true})).unwrap();
        assert_eq!(
            (parsed.name, parsed.note, parsed.count, parsed.later, parsed.ready, parsed.raw),
            ("a".into(), None, 3, None, true, Json::Null)
        );
        let protocol =
            |message: &str| ("command_rejected".into(), message.into(), Some("OwnerProtocolError"));
        assert_eq!(refusal(json!({"count": "x"})), protocol("name must be a nonempty string"));
        assert_eq!(
            refusal(json!({"name": "a", "note": "", "count": 1})),
            protocol("note must be a nonempty string")
        );
        assert_eq!(
            refusal(json!({"name": "a", "count": -1})),
            protocol("count must be a nonnegative integer")
        );
        assert_eq!(
            refusal(json!({"name": "a", "count": true})),
            protocol("count must be a nonnegative integer")
        );
        assert_eq!(
            refusal(json!({"name": "a", "count": 1, "ready": null})),
            protocol("ready must be a boolean")
        );
        assert_eq!(refusal(json!({"name": "a", "count": u64::MAX})).0, "internal_error");
    }

    #[test]
    fn only_true_is_a_flag() {
        assert!(flag(Some(&json!(true))));
        for value in [json!(false), json!(null), json!(1), json!("yes"), json!([true]), json!({"x": 1})] {
            assert!(!flag(Some(&value)), "{value}");
        }
        assert!(!flag(None));
    }
}
