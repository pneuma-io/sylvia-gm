//! YAML marks and errors, as `str(error)` words them (`MarkedYAMLError`'s layout).

use std::sync::Arc;

/// A position in the input. `line` and `column` count from 0; `index` counts bytes from the
/// start of the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    /// `"<unicode string>"` for text, or the file name for a file.
    pub name: Arc<str>,
    pub index: usize,
    pub line: usize,
    pub column: usize,
}

impl std::fmt::Display for Mark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "  in \"{}\", line {}, column {}", self.name, self.line + 1, self.column + 1)
    }
}

/// Which PyYAML error class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkedKind {
    Scanner,
    Parser,
    Composer,
    Constructor,
}

impl MarkedKind {
    /// The Python class name.
    pub fn class_name(self) -> &'static str {
        match self {
            Self::Scanner => "ScannerError",
            Self::Parser => "ParserError",
            Self::Composer => "ComposerError",
            Self::Constructor => "ConstructorError",
        }
    }
}

/// A `MarkedYAMLError` and its pieces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkedError {
    pub kind: MarkedKind,
    pub context: Option<String>,
    pub context_mark: Option<Mark>,
    pub problem: Option<String>,
    pub problem_mark: Option<Mark>,
    pub note: Option<String>,
}

impl MarkedError {
    pub(crate) fn new(
        kind: MarkedKind,
        context: Option<String>,
        context_mark: Option<Mark>,
        problem: impl Into<String>,
        problem_mark: Option<Mark>,
    ) -> Self {
        Self { kind, context, context_mark, problem: Some(problem.into()), problem_mark, note: None }
    }
}

impl std::fmt::Display for MarkedError {
    /// `MarkedYAMLError.__str__`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut lines: Vec<String> = Vec::new();
        if let Some(context) = &self.context {
            lines.push(context.clone());
        }
        if let Some(context_mark) = &self.context_mark {
            let same = match (&self.problem, &self.problem_mark) {
                (Some(_), Some(problem_mark)) => {
                    context_mark.name == problem_mark.name
                        && context_mark.line == problem_mark.line
                        && context_mark.column == problem_mark.column
                }
                _ => false,
            };
            if !same {
                lines.push(context_mark.to_string());
            }
        }
        if let Some(problem) = &self.problem {
            lines.push(problem.clone());
        }
        if let Some(problem_mark) = &self.problem_mark {
            lines.push(problem_mark.to_string());
        }
        if let Some(note) = &self.note {
            lines.push(note.clone());
        }
        f.write_str(&lines.join("\n"))
    }
}

/// Everything loading or dumping can raise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YamlError {
    /// `ReaderError`: a character YAML does not allow.
    Reader { name: Arc<str>, position: usize, character: u32, reason: &'static str },
    /// `ScannerError`, `ParserError`, `ComposerError`, `ConstructorError`.
    Marked(MarkedError),
    /// `RepresenterError` and `EmitterError` while dumping.
    Dump { class: &'static str, message: String },
    /// A Python built-in exception PyYAML lets through (`ValueError` from `int()`,
    /// `KeyError` from the bool table, `AttributeError` for a malformed `!!timestamp`, ...), or
    /// one raised by a caller's loader hook. `class` is the Python class name.
    Python { class: &'static str, message: String },
}

impl YamlError {
    /// Whether Python would catch it as `yaml.YAMLError`.
    pub fn is_yaml_error(&self) -> bool {
        !matches!(self, Self::Python { .. })
    }

    /// The Python class name.
    pub fn class_name(&self) -> &'static str {
        match self {
            Self::Reader { .. } => "ReaderError",
            Self::Marked(error) => error.kind.class_name(),
            Self::Dump { class, .. } | Self::Python { class, .. } => class,
        }
    }

    /// The marked error's pieces, if it is one.
    pub fn marked(&self) -> Option<&MarkedError> {
        match self {
            Self::Marked(error) => Some(error),
            _ => None,
        }
    }

    pub(crate) fn python(class: &'static str, message: impl Into<String>) -> Self {
        Self::Python { class, message: message.into() }
    }
}

impl std::fmt::Display for YamlError {
    /// `str(error)`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Reader { name, position, character, reason } => write!(
                f,
                "unacceptable character #x{character:04x}: {reason}\n  in \"{name}\", position {position}"
            ),
            Self::Marked(error) => error.fmt(f),
            Self::Dump { message, .. } | Self::Python { message, .. } => f.write_str(message),
        }
    }
}

impl std::error::Error for YamlError {}
