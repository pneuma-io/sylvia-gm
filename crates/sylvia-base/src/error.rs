//! The coded error behind every rejected owner command, sent as
//! `{"code": ..., "message": ..., "diagnostics": [...]}`. The page branches on the code and shows
//! the message, and the GM model reads many messages, so both are part of the owner protocol.

use crate::Json;

/// A rejection with its stable code and its message.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct CodedError {
    /// Stable machine code, for example `command_rejected` or `stale_revision`.
    pub code: String,
    /// Player- or model-facing text.
    pub message: String,
    /// Structured diagnostics. Usually empty.
    pub diagnostics: Vec<Json>,
    /// The error's kind as local diagnostics and saved reports record it, for example
    /// `CommandRejected`, `StaleRevision` or `ConfigError`. `None` records `CommandRejected`.
    pub error_type: Option<&'static str>,
}

pub type CodedResult<T> = Result<T, CodedError>;

impl CodedError {
    /// A rejection with an explicit code.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into(), diagnostics: Vec::new(), error_type: None }
    }

    /// A rejection with the default code, `command_rejected`.
    pub fn rejected(message: impl Into<String>) -> Self {
        Self::new("command_rejected", message)
    }

    #[must_use]
    pub fn with_diagnostics(mut self, diagnostics: Vec<Json>) -> Self {
        self.diagnostics = diagnostics;
        self
    }

    /// Name the error's kind for local diagnostics and saved reports.
    #[must_use]
    pub fn with_error_type(mut self, class_name: &'static str) -> Self {
        self.error_type = Some(class_name);
        self
    }

    /// The `error` object of an owner reply, keys in protocol order.
    pub fn to_reply_error(&self) -> Json {
        let mut error = crate::JsonMap::new();
        error.insert("code".into(), Json::String(self.code.clone()));
        error.insert("message".into(), Json::String(self.message.clone()));
        error.insert("diagnostics".into(), Json::Array(self.diagnostics.clone()));
        Json::Object(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reply_error_keeps_protocol_key_order() {
        let error = CodedError::rejected("campaign_id must be a nonempty string");
        let text = serde_json::to_string(&error.to_reply_error()).unwrap();
        assert_eq!(
            text,
            r#"{"code":"command_rejected","message":"campaign_id must be a nonempty string","diagnostics":[]}"#
        );
    }
}
