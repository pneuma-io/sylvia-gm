//! An expression error and its message.
//!
//! With an expression and a position the message is `"{message} at position {position} in
//! '{expr}'"`; with an expression only, `"{message} in expression '{expr}'"`; otherwise the
//! message alone. The expression is quoted with plain single quotes.

/// The error's class, which replies name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpressionErrorKind {
    Expression,
    /// A field path could not be resolved.
    FieldNotFound,
    /// A lookup in a map or list that is null.
    NullIndexed,
}

/// An expression parse or evaluation error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ExpressionError {
    /// The full message.
    pub message: String,
    pub kind: ExpressionErrorKind,
    /// The expression, empty when none was given.
    pub expr: String,
    /// The position in code points, `-1` when none was given.
    pub position: i64,
}

impl ExpressionError {
    pub fn new(message: impl Into<String>) -> Self {
        Self::build(message.into(), String::new(), -1, ExpressionErrorKind::Expression)
    }

    pub fn in_expression(message: impl Into<String>, expr: &str) -> Self {
        Self::build(message.into(), expr.to_owned(), -1, ExpressionErrorKind::Expression)
    }

    pub fn at(message: impl Into<String>, expr: &str, position: usize) -> Self {
        let position = i64::try_from(position).expect("position fits in i64");
        Self::build(message.into(), expr.to_owned(), position, ExpressionErrorKind::Expression)
    }

    /// No expression, so the message stands alone, as the parser's errors do.
    pub fn at_position(message: impl Into<String>, position: usize) -> Self {
        let position = i64::try_from(position).expect("position fits in i64");
        Self::build(message.into(), String::new(), position, ExpressionErrorKind::Expression)
    }

    pub fn field_not_found(message: impl Into<String>) -> Self {
        Self::build(message.into(), String::new(), -1, ExpressionErrorKind::FieldNotFound)
    }

    pub fn null_indexed(message: impl Into<String>) -> Self {
        Self::build(message.into(), String::new(), -1, ExpressionErrorKind::NullIndexed)
    }

    /// Whether this is a lookup that found nothing: no such key, no such position, or no map or
    /// list to look in.
    pub const fn found_nothing(&self) -> bool {
        matches!(self.kind, ExpressionErrorKind::FieldNotFound | ExpressionErrorKind::NullIndexed)
    }

    fn build(message: String, expr: String, position: i64, kind: ExpressionErrorKind) -> Self {
        let message = if !expr.is_empty() && position >= 0 {
            format!("{message} at position {position} in '{expr}'")
        } else if !expr.is_empty() {
            format!("{message} in expression '{expr}'")
        } else {
            message
        };
        Self { message, kind, expr, position }
    }

    pub const fn class_name(&self) -> &'static str {
        match self.kind {
            ExpressionErrorKind::Expression | ExpressionErrorKind::NullIndexed => "ExpressionError",
            ExpressionErrorKind::FieldNotFound => "FieldNotFoundError",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_follow_python() {
        assert_eq!(ExpressionError::at("Bad", "a b", 2).message, "Bad at position 2 in 'a b'");
        assert_eq!(ExpressionError::in_expression("Long", "x").message, "Long in expression 'x'");
        assert_eq!(ExpressionError::at_position("Expected EOF", 3).message, "Expected EOF");
        assert_eq!(ExpressionError::field_not_found("gone").class_name(), "FieldNotFoundError");
    }
}
