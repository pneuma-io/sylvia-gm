//! What reading or writing YAML fails with, and the position a message names.

use std::sync::Arc;

/// Why a text did not load or a value did not write. The text is the whole message, with the
/// position it concerns.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum YamlError {
    /// The text is not one YAML document: libyaml refused it, or an alias, anchor or second
    /// document did.
    #[error("{0}")]
    Syntax(String),
    /// The text is YAML, but a node is not a value Sylvia builds: an unknown tag, a malformed
    /// number or date, a type Sylvia does not read, a key that can't be a key, or a key the
    /// caller's [`super::Keys`] refuses.
    #[error("{0}")]
    Value(String),
    /// A value [`super::safe_dump`] can't write.
    #[error("{0}")]
    Dump(String),
}

/// Where a node or a problem starts: the line and column a person sees, counted from 1, and the
/// file when the text came from one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct At {
    pub file: Option<Arc<str>>,
    pub line: usize,
    pub column: usize,
}

impl std::fmt::Display for At {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{file}, ")?;
        }
        write!(f, "line {}, column {}", self.line, self.column)
    }
}
