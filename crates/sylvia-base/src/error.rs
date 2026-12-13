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
    /// Where in saved data the refusal points, when the check that refused knows. Never part of
    /// the reply: it is for the campaign repair check and the startup set-aside, which read it
    /// from the error.
    pub record: Option<Box<RecordDiagnostic>>,
}

/// The saved record a refusal points at: its table and key, the campaign it belongs to, and
/// the column and JSON path inside it when the check got that far. `line` is the record's line in
/// a campaign archive's `authority.jsonl`, counted from 1, for an archive refusal.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecordDiagnostic {
    pub table: Option<String>,
    pub key: Vec<Json>,
    pub campaign_id: Option<String>,
    pub column: Option<String>,
    pub path: Option<String>,
    pub line: Option<u64>,
}

pub type CodedResult<T> = Result<T, CodedError>;

impl CodedError {
    /// A rejection with an explicit code.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            diagnostics: Vec::new(),
            error_type: None,
            record: None,
        }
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

    /// Point the refusal at a saved record. What the refusal already names wins, because the
    /// check nearest the damage knows the most; this fills in only what it leaves out, so a loop
    /// can add the row and an outer pass the campaign. A table already named keeps its own key.
    #[must_use]
    pub fn at_record(mut self, outer: impl FnOnce() -> RecordDiagnostic) -> Self {
        let outer = outer();
        let record = self.record.get_or_insert_with(Box::default);
        if record.table.is_none() {
            record.table = outer.table;
            record.key = outer.key;
        }
        record.campaign_id = record.campaign_id.take().or(outer.campaign_id);
        record.column = record.column.take().or(outer.column);
        record.path = record.path.take().or(outer.path);
        record.line = record.line.or(outer.line);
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
