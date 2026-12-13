//! The coded errors the crate's modules raise, each with the error class the owner and the
//! recorded replies report.

use sylvia_base::CodedError;

/// A refused command (`CommandRejected`).
pub(crate) fn rejected(message: impl Into<String>) -> CodedError {
    CodedError::rejected(message).with_error_type("CommandRejected")
}

/// A refused command with its own code.
pub(crate) fn rejected_with(message: impl Into<String>, code: &str) -> CodedError {
    CodedError::new(code, message).with_error_type("CommandRejected")
}

/// A refused value (`ValueError`).
pub(crate) fn value_error(message: impl Into<String>) -> CodedError {
    CodedError::rejected(message).with_error_type("ValueError")
}

/// A refused value of the wrong type (`TypeError`).
pub(crate) fn type_error(message: impl Into<String>) -> CodedError {
    CodedError::rejected(message).with_error_type("TypeError")
}

/// A saved record missing a key it must have: an internal fault (`KeyError`).
pub(crate) fn missing_key(key: &str) -> CodedError {
    CodedError::new("internal_error", format!("'{key}'")).with_error_type("KeyError")
}
