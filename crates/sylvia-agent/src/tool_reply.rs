//! A tool's reply as the model reads it: `success` first, then the reply's own fields in order.

use crate::json_map::object;
use sylvia_base::{Json, JsonMap};

/// Whether a tool did what it was asked, and what it says about it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Reply {
    /// The tool did it: `success` is true, then the fields.
    Done(JsonMap),
    /// The tool refused or failed: `success` is false, then the fields.
    Refused(JsonMap),
}

impl Reply {
    /// A success with these fields, in this order.
    pub(crate) fn done(fields: Vec<(&str, Json)>) -> Self {
        Self::Done(object(fields))
    }

    /// A success whose fields are a reply struct's, in declaration order.
    pub(crate) fn done_with(reply: &impl serde::Serialize) -> Self {
        Self::Done(crate::tool_args::fields(reply))
    }

    /// A refusal with these fields, in this order.
    pub(crate) fn refused(fields: Vec<(&str, Json)>) -> Self {
        Self::Refused(object(fields))
    }

    /// A refusal naming only its code: `{"success": false, "code": code}`.
    pub(crate) fn code(code: &str) -> Self {
        Self::refused(vec![("code", Json::from(code))])
    }

    /// A refusal with only a message: `{"success": false, "error": error}`.
    pub(crate) fn error(error: impl Into<String>) -> Self {
        Self::refused(vec![("error", Json::String(error.into()))])
    }

    /// A refusal with a code and a message: `{"success": false, "error_code": code, "error": error}`.
    pub(crate) fn coded(code: &str, error: impl Into<String>) -> Self {
        Self::refused(vec![("error_code", Json::from(code)), ("error", Json::String(error.into()))])
    }

    /// The reply as one map, `success` first.
    pub(crate) fn into_map(self) -> JsonMap {
        let (success, fields) = match self {
            Self::Done(fields) => (true, fields),
            Self::Refused(fields) => (false, fields),
        };
        let mut map = JsonMap::new();
        map.insert("success".into(), Json::Bool(success));
        map.extend(fields);
        map
    }
}

impl From<Reply> for Json {
    fn from(reply: Reply) -> Self {
        Json::Object(reply.into_map())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(reply: Reply) -> String {
        Json::from(reply).to_string()
    }

    #[test]
    fn success_comes_first_and_the_fields_keep_their_order() {
        assert_eq!(
            text(Reply::done(vec![("z", 1.into()), ("a", 2.into())])),
            r#"{"success":true,"z":1,"a":2}"#
        );
        assert_eq!(text(Reply::done(Vec::new())), r#"{"success":true}"#);
        assert_eq!(text(Reply::code("no_such_source")), r#"{"success":false,"code":"no_such_source"}"#);
        assert_eq!(
            text(Reply::error("Nothing was added.")),
            r#"{"success":false,"error":"Nothing was added."}"#
        );
        assert_eq!(
            text(Reply::coded("invalid_arguments", "path is required")),
            r#"{"success":false,"error_code":"invalid_arguments","error":"path is required"}"#
        );
        assert_eq!(
            text(Reply::refused(vec![("status", "rejected".into()), ("code", "x".into())])),
            r#"{"success":false,"status":"rejected","code":"x"}"#
        );
    }
}
