//! The engine's error: a kind and the message the model or the player reads (#628).
//!
//! The kind decides who handles an error: a `Value` error is a refusal the effect executor and the
//! owner report, the others are faults. Its [`ErrorKind::name`] is the `error_type` string the
//! owner's replies and saved reports carry, a protocol kept as it was. The message is kept byte for
//! byte.

/// What kind of error an engine error is; [`ErrorKind::name`] is its `error_type` on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// `ValueError`.
    ValueError,
    /// `TypeError`.
    TypeError,
    /// `IndexError`.
    IndexError,
    /// `OverflowError`.
    OverflowError,
    /// `ZeroDivisionError`.
    ZeroDivisionError,
    /// `RuntimeError` (the package budget; the evaluator lets it through unwrapped).
    RuntimeError,
    /// `MemoryError`.
    MemoryError,
    /// `KeyError`.
    KeyError,
    /// `AttributeError`.
    AttributeError,
}

impl ErrorKind {
    /// The `error_type` string replies and reports carry for this kind.
    pub const fn name(self) -> &'static str {
        match self {
            Self::ValueError => "ValueError",
            Self::TypeError => "TypeError",
            Self::IndexError => "IndexError",
            Self::OverflowError => "OverflowError",
            Self::ZeroDivisionError => "ZeroDivisionError",
            Self::RuntimeError => "RuntimeError",
            Self::MemoryError => "MemoryError",
            Self::KeyError => "KeyError",
            Self::AttributeError => "AttributeError",
        }
    }
}

/// An engine error: its kind and its message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct EngineError {
    /// What kind of error it is.
    pub kind: ErrorKind,
    /// The message, exactly as the model or the player reads it.
    pub message: String,
}

impl EngineError {
    /// `ValueError(message)`.
    pub fn value(message: impl Into<String>) -> Self {
        Self { kind: ErrorKind::ValueError, message: message.into() }
    }

    /// `TypeError(message)`.
    pub fn type_error(message: impl Into<String>) -> Self {
        Self { kind: ErrorKind::TypeError, message: message.into() }
    }

    /// `IndexError(message)`.
    pub fn index(message: impl Into<String>) -> Self {
        Self { kind: ErrorKind::IndexError, message: message.into() }
    }

    /// An exception of any class.
    pub fn of(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }
}

impl EngineError {
    /// The owner's rejection for this error: code `command_rejected`, the message, and the kind's
    /// `error_type` for diagnostics and saved reports.
    pub fn to_coded(&self) -> sylvia_base::CodedError {
        sylvia_base::CodedError::rejected(self.message.clone()).with_error_type(self.kind.name())
    }
}

/// The refusal for an integer beyond the signed 64-bit range, which Python would compute
/// exactly (`differences.md` row 5).
pub fn int_range_error() -> EngineError {
    EngineError::value(sylvia_base::pystr::INT_RANGE_MESSAGE)
}

/// `a + b` for engine integers, refused beyond `i64`.
pub fn add(a: i64, b: i64) -> EngineResult<i64> {
    a.checked_add(b).ok_or_else(int_range_error)
}

/// `a - b` for engine integers, refused beyond `i64`.
pub fn sub(a: i64, b: i64) -> EngineResult<i64> {
    a.checked_sub(b).ok_or_else(int_range_error)
}

/// `sum(values)` for engine integers, refused beyond `i64`.
pub fn sum(values: &[i64]) -> EngineResult<i64> {
    values.iter().try_fold(0i64, |total, value| add(total, *value))
}

/// A result whose error is an [`EngineError`].
pub type EngineResult<T> = Result<T, EngineError>;
