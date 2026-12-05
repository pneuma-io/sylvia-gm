//! The engine error's old names, kept for the modules that still use them until the final
//! sweep (#636) renames them: the error is [`crate::error::EngineError`] (#628).

pub use crate::error::{
    add, int_range_error, sub, sum, EngineError as PyError, EngineResult as PyResult,
    ErrorKind as PyErrorKind,
};
