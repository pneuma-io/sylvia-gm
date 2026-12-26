//! The Builder agent: its session turn, runner, mode, tracked skills, first-reply title,
//! question form, provider history projection, prompt, tool evidence and tools. The texts the
//! model reads live in `builder_texts.json`, so a change to one is a reviewed data change.

pub mod campaign_repair_tools;
pub mod character_profile_tools;
pub mod character_tools;
pub mod content_definition;
pub mod context;
pub mod evidence;
pub mod history;
pub mod mode;
pub mod no_ruleset_tools;
pub mod plan_tools;
pub mod prompt;
pub mod question_answers;
pub mod ruleset_tests;
pub mod ruleset_tools;
pub mod runner;
pub mod skills;
pub mod source_tools;
pub mod submit;
pub mod title;
pub mod tools;
pub mod turn;

use crate::refusals::type_error;
use std::sync::OnceLock;
use sylvia_base::{json, Json};

/// `builder_texts.json`, read once.
pub(crate) fn texts() -> &'static Json {
    static TEXTS: OnceLock<Json> = OnceLock::new();
    TEXTS.get_or_init(|| match json::loads(include_str!("builder_texts.json")) {
        Ok(texts) => texts,
        Err(error) => panic!("builder_texts.json is exported JSON: {}", error.message),
    })
}

/// The type name an error reports for saved session content: lists and mappings are
/// `FrozenJsonList` and `FrozenJsonDict`.
pub(crate) fn frozen_type_name(value: &Json) -> &'static str {
    match value {
        Json::Array(_) => "FrozenJsonList",
        Json::Object(_) => "FrozenJsonDict",
        other => sylvia_domain::json_read::json_type(other),
    }
}

/// `value in {...}` over saved (frozen) content: the set hashes `value` first.
pub(crate) fn frozen_in(value: &Json, names: &[&str]) -> sylvia_base::CodedResult<bool> {
    if matches!(value, Json::Array(_) | Json::Object(_)) {
        return Err(type_error(format!("unhashable type: '{}'", frozen_type_name(value))));
    }
    Ok(names.iter().any(|name| value == &Json::from(*name)))
}

/// Whether an error class is an `AuthorityError`: the class whose refusals carry a `code` and
/// that the Builder tools catch.
pub(crate) fn is_authority_error(class: &str) -> bool {
    matches!(
        class,
        "AuthorityError"
            | "SchemaIdentityError"
            | "OwnerConflict"
            | "WrongOwner"
            | "WrongWriter"
            | "StaleRevision"
            | "IdempotencyConflict"
            | "CommandRejected"
            | "MechanicsRejected"
            | "RulesetPreconditionRejected"
            | "PortableRecoveryFailure"
            | "_BackupFailure"
            | "_ExportFailure"
    )
}

/// Which of a Builder tool's handlers catches an error, by its class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PyFamily {
    /// `CommandRejected` and its subclasses.
    CommandRejected,
    /// Another `AuthorityError`.
    Authority,
    /// `OSError` and its subclasses.
    Os,
    /// `UnicodeError` and its subclasses (all `ValueError`s).
    Unicode,
    /// Another `ValueError` (`json.JSONDecodeError`, `StaleWorkspaceFileError`,
    /// `ContentShapeError`, `ParticipantValidationError`, ...).
    Value,
    Type,
    /// Anything else (`KeyError`, `RuntimeError`, ...): no Builder tool catches it.
    Other,
}

pub(crate) fn py_family(error: &sylvia_domain::DomainError) -> PyFamily {
    let class = error.python_class();
    match class {
        "CommandRejected"
        | "MechanicsRejected"
        | "RulesetPreconditionRejected"
        | "PortableRecoveryFailure"
        | "_BackupFailure"
        | "_ExportFailure" => PyFamily::CommandRejected,
        _ if is_authority_error(class) => PyFamily::Authority,
        "OSError" | "FileNotFoundError" | "FileExistsError" | "PermissionError" | "IsADirectoryError"
        | "NotADirectoryError" => PyFamily::Os,
        "UnicodeError" | "UnicodeDecodeError" | "UnicodeEncodeError" => PyFamily::Unicode,
        "TypeError" => PyFamily::Type,
        _ if error.is_value_error() || matches!(class, "ValueError" | "JSONDecodeError") => PyFamily::Value,
        _ => PyFamily::Other,
    }
}
