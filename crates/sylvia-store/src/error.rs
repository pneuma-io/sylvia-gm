//! Store failures in three kinds: coded refusals (a schema identity mismatch, a rejected command
//! and the like), SQLite errors, and anything else with its text. [`StoreError`] keeps them apart
//! because boundaries treat them differently: an operation lets a SQLite error escape, while
//! startup migration words each kind its own way.

use sylvia_base::{CodedError, Json, RecordDiagnostic};

pub const SCHEMA_IDENTITY_MISMATCH: &str = "schema_identity_mismatch";

/// A schema identity refusal (`schema_identity_mismatch`).
pub fn schema_identity(message: &str) -> StoreError {
    sylvia_domain::DomainError::authority("SchemaIdentityError", message).into()
}

/// The coded error of one of the domain's authority error classes.
pub fn authority_coded(error_type: &'static str, message: &str) -> CodedError {
    sylvia_domain::DomainError::authority(error_type, message)
        .rejection()
        .expect("an authority error is always a rejection")
}

/// One failure inside the store.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// A coded refusal (`SchemaIdentityError`, `CommandRejected`, `OwnerConflict`, ...).
    #[error("{0}")]
    Coded(CodedError),
    /// An error from the database layer.
    #[error("{0}")]
    Sqlite(#[from] rusqlite::Error),
    /// Any other failure, with its text.
    #[error("{0}")]
    Other(String),
    /// A refused backup, with its phase, reason and cleanup codes.
    #[error("Database backup failed")]
    Backup(BackupFailure),
}

impl From<CodedError> for StoreError {
    fn from(error: CodedError) -> Self {
        Self::Coded(error)
    }
}

/// A domain value refusal is a rejection the owner reports; a type fault is not.
impl From<sylvia_domain::DomainError> for StoreError {
    fn from(error: sylvia_domain::DomainError) -> Self {
        match error.rejection() {
            Some(coded) => Self::Coded(coded),
            None => Self::Other(error.message().to_owned()),
        }
    }
}

impl From<std::io::Error> for StoreError {
    fn from(error: std::io::Error) -> Self {
        Self::Other(error.to_string())
    }
}

/// A failed JSON read: a decode error keeps its class and text; a declared limit is a value refusal
/// with the reader's message.
pub(crate) fn json_error(error: sylvia_base::CodedError) -> StoreError {
    if error.error_type == Some("JSONDecodeError") {
        StoreError::Coded(error)
    } else {
        value_error(error.message)
    }
}

/// A value refusal: the owner replies `command_rejected` with the message.
pub fn value_error(message: impl Into<String>) -> StoreError {
    sylvia_domain::DomainError::value(message).into()
}

impl StoreError {
    /// The owner's rejection for this error: a value refusal, a rejected command or an authority
    /// error, with its code, message and class. `None` is a fault (a SQLite error, any other
    /// failure, an unimplemented case), which becomes the owner's internal-error reply.
    pub fn rejection(&self) -> Option<CodedError> {
        match self {
            Self::Coded(error) => Some(error.clone()),
            Self::Backup(failure) => Some(failure.to_coded()),
            Self::Sqlite(_) | Self::Other(_) => None,
        }
    }

    /// A coded refusal pointed at a saved record ([`CodedError::at_record`]). Any other failure
    /// is not about one record and stays as it is.
    #[must_use]
    pub fn at_record(self, outer: impl FnOnce() -> RecordDiagnostic) -> Self {
        match self {
            Self::Coded(error) => Self::Coded(error.at_record(outer)),
            other => other,
        }
    }

    /// The saved record this refusal points at, if the check that refused knew it.
    pub fn record(&self) -> Option<&RecordDiagnostic> {
        match self {
            Self::Coded(error) => error.record.as_deref(),
            _ => None,
        }
    }

    /// Whether this is a `SchemaIdentityError`.
    pub fn is_schema_identity(&self) -> bool {
        matches!(self, Self::Coded(error) if error.code == SCHEMA_IDENTITY_MISMATCH)
    }

    /// This failure as startup migration reports it: a schema identity refusal passes through, a
    /// SQLite error becomes "could not be verified" and anything else "stored integrity could not
    /// be verified".
    pub fn at_startup(self) -> CodedError {
        match self {
            Self::Coded(error) if error.code == SCHEMA_IDENTITY_MISMATCH => error,
            Self::Sqlite(_) => {
                authority_coded("SchemaIdentityError", "Authority schema identity could not be verified")
            }
            Self::Coded(_) | Self::Other(_) | Self::Backup(_) => {
                authority_coded("SchemaIdentityError", "Authority stored integrity could not be verified")
            }
        }
    }
}

/// Result alias for store operations.
pub type StoreResult<T> = Result<T, StoreError>;

/// [`StoreError::at_record`] on a result.
pub(crate) trait AtRecord {
    #[must_use]
    fn at_record(self, outer: impl FnOnce() -> RecordDiagnostic) -> Self;
}

impl<T> AtRecord for StoreResult<T> {
    fn at_record(self, outer: impl FnOnce() -> RecordDiagnostic) -> Self {
        self.map_err(|error| error.at_record(outer))
    }
}

/// A row of `table` by its key (the archive table's key columns, in order), in its campaign.
pub(crate) fn row(table: &str, key: Vec<Json>, campaign_id: &str) -> RecordDiagnostic {
    RecordDiagnostic {
        table: Some(table.to_owned()),
        key,
        campaign_id: Some(campaign_id.to_owned()),
        ..RecordDiagnostic::default()
    }
}

/// One column of whichever row the refusal is about.
pub(crate) fn column(name: &str) -> RecordDiagnostic {
    RecordDiagnostic { column: Some(name.to_owned()), ..RecordDiagnostic::default() }
}

pub(crate) fn rejected(message: &str, code: &str) -> StoreError {
    sylvia_domain::DomainError::command_rejected_with(message, code, Vec::new()).into()
}

/// A rejected command with the plain `command_rejected` code.
pub(crate) fn command_rejected(message: &str) -> StoreError {
    rejected(message, "command_rejected")
}

/// One of the domain's authority errors (`IdempotencyConflict`, `StaleRevision`, ...) as a store error.
pub(crate) fn authority(kind: &'static str, message: &str) -> StoreError {
    StoreError::Coded(authority_coded(kind, message))
}

pub(crate) fn idempotency_conflict(message: &str) -> StoreError {
    authority("IdempotencyConflict", message)
}

pub(crate) fn stale_revision(message: &str) -> StoreError {
    authority("StaleRevision", message)
}

/// A path-free failure, `backup_<phase>_<reason>`, with cleanup diagnostics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupFailure {
    /// The phase that failed.
    pub phase: String,
    /// Why.
    pub reason: String,
    /// Cleanup failures met while unwinding, in order.
    pub supplemental_codes: Vec<String>,
}

impl BackupFailure {
    pub(crate) fn new(phase: &str, reason: &str) -> Self {
        Self { phase: phase.to_owned(), reason: reason.to_owned(), supplemental_codes: Vec::new() }
    }

    pub fn code(&self) -> String {
        format!("backup_{}_{}", self.phase, self.reason)
    }

    pub(crate) fn with_supplemental<I: IntoIterator<Item = String>>(mut self, codes: I) -> Self {
        self.supplemental_codes.extend(codes);
        self
    }

    /// The owner-facing error: `CommandRejected("Database backup failed", code=...)`.
    pub fn to_coded(&self) -> CodedError {
        CodedError::new(self.code(), "Database backup failed").with_error_type("_BackupFailure")
    }
}

impl From<BackupFailure> for StoreError {
    fn from(failure: BackupFailure) -> Self {
        StoreError::Backup(failure)
    }
}
