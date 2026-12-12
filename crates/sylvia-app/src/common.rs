//! Helpers the services share.

use sylvia_base::Json;
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::DomainError;

/// A refusal with the code `command_rejected`.
pub(crate) fn rejected<E: From<DomainError>>(message: impl Into<String>) -> E {
    DomainError::command_rejected(message).into()
}

/// A refusal with its own code.
pub(crate) fn rejected_with<E: From<DomainError>>(message: impl Into<String>, code: &str) -> E {
    DomainError::command_rejected_with(message, code, Vec::new()).into()
}

/// `value` as its canonical bytes read back: every object's keys in canonical (sorted) order.
pub(crate) fn canonical(value: &Json) -> Json {
    let text = String::from_utf8(canonical_json_bytes(value)).expect("canonical JSON is UTF-8");
    sylvia_base::json::loads(&text).expect("canonical JSON reads back")
}
