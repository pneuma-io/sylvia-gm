//! The errors the domain layer raises, and their diagnostics.
//!
//! [`DomainError::Value`] is invalid content and [`DomainError::Type`] a value of the wrong
//! kind. Callers catch them differently: the owner turns an uncaught `Value` into a
//! `command_rejected` reply with the message (and the diagnostics, when there are any), and
//! several parsers wrap both into one message of their own. The message is behaviour and is
//! kept byte for byte.

use sylvia_base::{CodedError, Json, JsonMap};

/// One bounded, portable validation failure shared by Builder and the desktop
/// (`RulesetDiagnostic`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RulesetDiagnostic {
    pub code: String,
    pub phase: String,
    pub message: String,
    pub file: Option<String>,
    pub path: Option<String>,
    /// The 1-based line of `path` in `file`, when the file's text was at hand.
    pub line: Option<usize>,
    pub package_id: Option<String>,
    pub item_id: Option<String>,
    pub expected: Option<String>,
    pub actual: Option<String>,
    pub guidance: Option<String>,
}

impl RulesetDiagnostic {
    /// `as_payload()`: safe size-bounded fields without machine-private paths or source dumps.
    pub fn as_payload(&self) -> JsonMap {
        let mut payload = JsonMap::new();
        let fields: [(&str, Option<&str>); 10] = [
            ("code", Some(&self.code)),
            ("phase", Some(&self.phase)),
            ("message", Some(&self.message)),
            ("file", self.file.as_deref()),
            ("path", self.path.as_deref()),
            ("package_id", self.package_id.as_deref()),
            ("item_id", self.item_id.as_deref()),
            ("expected", self.expected.as_deref()),
            ("actual", self.actual.as_deref()),
            ("guidance", self.guidance.as_deref()),
        ];
        for (name, value) in fields {
            let Some(value) = value else { continue };
            let mut text = value.replace('\\', "/");
            if name == "file" && (text.starts_with('/') || text.contains(":/")) {
                text = text.rsplit('/').next().unwrap_or_default().to_owned();
            }
            // `text[:500]` counts code points.
            let text: String = text.chars().take(500).collect();
            payload.insert(name.to_owned(), Json::String(text));
        }
        if let Some(line) = self.line {
            payload.insert("line".to_owned(), Json::from(line));
        }
        payload
    }
}

/// One privacy-safe schema problem a model can correct without seeing values
/// (`MechanicsValidationIssue`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MechanicsValidationIssue {
    pub path: String,
    pub kind: String,
    pub expected_type: Option<String>,
    pub actual_type: Option<String>,
    pub parent_path: Option<String>,
    pub allowed_values: Vec<String>,
    /// An integer of any size, so kept as the JSON number.
    pub minimum: Option<serde_json::Number>,
    pub maximum: Option<serde_json::Number>,
    pub actual_length: Option<i64>,
}

impl MechanicsValidationIssue {
    /// `as_payload()`: schema facts and submitted types and lengths, never submitted text.
    pub fn as_payload(&self) -> JsonMap {
        let mut payload = JsonMap::new();
        payload.insert("path".into(), Json::from(self.path.as_str()));
        payload.insert("kind".into(), Json::from(self.kind.as_str()));
        let text = [
            ("expected_type", &self.expected_type),
            ("actual_type", &self.actual_type),
            ("parent_path", &self.parent_path),
        ];
        for (name, value) in text {
            if let Some(value) = value {
                payload.insert(name.into(), Json::from(value.as_str()));
            }
        }
        for (name, value) in [("minimum", &self.minimum), ("maximum", &self.maximum)] {
            if let Some(value) = value {
                payload.insert(name.into(), Json::Number(value.clone()));
            }
        }
        if let Some(length) = self.actual_length {
            payload.insert("actual_length".into(), Json::from(length));
        }
        if !self.allowed_values.is_empty() {
            payload.insert(
                "allowed_values".into(),
                Json::Array(self.allowed_values.iter().map(|v| Json::from(v.as_str())).collect()),
            );
        }
        payload
    }
}

/// The extra fields of a `MechanicsRejected` (and `RulesetPreconditionRejected`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MechanicsDetails {
    pub field_paths: Vec<String>,
    /// At most 64.
    pub validation_issues: Vec<MechanicsValidationIssue>,
    pub state_changed: bool,
    /// At most 64.
    pub refusal_reasons: Vec<String>,
    /// The facts Sylvia measured for the refused call (input, value, the GM's overridden value
    /// and the source), so the GM sees the value that decided it. Empty unless the Ruleset
    /// measured some.
    pub derived_facts: Vec<Json>,
    /// Whether the refusal is for a creature or object the campaign holds nothing about. The message
    /// names it for the GM; a player is told [`MISSING_SUBJECT`] instead.
    pub missing_subject: bool,
}

/// What a player is told when a rule needs a creature or object the campaign holds nothing about. It
/// names nobody and doesn't say that somebody is there: the player may not know of them.
pub const MISSING_SUBJECT: &str = "Sylvia is missing something this action needs. Tell the Game Master what \
     you want to do, or choose another action.";

/// An error the domain raises, with its exact message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    /// Invalid content (`ValueError`).
    #[error("{0}")]
    Value(String),
    /// A value of the wrong kind (`TypeError`).
    #[error("{0}")]
    Type(String),
    /// A `ValueError` subclass that carries diagnostics, such as `ContentShapeError`.
    #[error("{message}")]
    Diagnosed {
        /// `type(error).__name__`, for example `ContentShapeError`.
        error_type: &'static str,
        message: String,
        diagnostics: Vec<RulesetDiagnostic>,
    },
    /// A `ValueError` subclass that carries field-level validation issues, such as
    /// `ParticipantValidationError.issues`. The owner reports it as any `ValueError`.
    #[error("{message}")]
    Issues {
        /// The class name, for example `ParticipantValidationError`.
        error_type: &'static str,
        message: String,
        issues: Vec<MechanicsValidationIssue>,
    },
    /// An authority refusal (`CommandRejected`, `MechanicsRejected`, `StaleRevision` and the
    /// rest), with the stable `code` the owner replies with.
    #[error("{message}")]
    Rejected {
        /// The class name, for example `CommandRejected`.
        error_type: &'static str,
        code: String,
        message: String,
        /// `error.diagnostics` (at most 16).
        diagnostics: Vec<RulesetDiagnostic>,
        /// The fields of a `MechanicsRejected`.
        mechanics: Option<Box<MechanicsDetails>>,
    },
    /// An exception neither the domain nor the owner catches (`KeyError`, `AttributeError`,
    /// `IndexError`, `zlib.error`, `EOFError`): the owner's `internal_error`.
    #[error("{message}")]
    Uncaught {
        /// The class name, for example `KeyError`.
        error_type: &'static str,
        message: String,
    },
}

/// Every input a Ruleset refusal names, as in "Missing input 'target_distance'" or "Missing
/// required parameter 'target_willing'".
///
/// The pattern is `\b(?:[Ii]nput|required parameter) '([A-Za-z][A-Za-z0-9_]{0,79})'`, matched
/// left to right without overlap. The `\b` needs the character before the first word
/// character, if any, not to be a word character, where a word character is alphanumeric
/// (`sylvia_base::text`'s table) or `_`.
pub fn named_inputs(reason: &str) -> Vec<String> {
    let chars: Vec<char> = reason.chars().collect();
    let word = |c: char| sylvia_base::text::is_alnum(c) || c == '_';
    let starts = |at: usize, text: &str| {
        let wanted: Vec<char> = text.chars().collect();
        chars.get(at..at + wanted.len()) == Some(&wanted[..])
    };
    let mut names = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let boundary = at == 0 || !word(chars[at - 1]);
        let prefix = if starts(at, "input") || starts(at, "Input") {
            Some(5)
        } else if starts(at, "required parameter") {
            Some(18)
        } else {
            None
        };
        if let (true, Some(prefix)) = (boundary, prefix) {
            let open = at + prefix;
            if starts(open, " '") && chars.get(open + 2).is_some_and(char::is_ascii_alphabetic) {
                let start = open + 2;
                let mut end = start + 1;
                while end < chars.len()
                    && end - start < 80
                    && (chars[end].is_ascii_alphanumeric() || chars[end] == '_')
                {
                    end += 1;
                }
                // A longer run cannot backtrack to a quote: every shorter end is followed by
                // another identifier character.
                if chars.get(end) == Some(&'\'') {
                    names.push(chars[start..end].iter().collect());
                    at = end + 1;
                    continue;
                }
            }
        }
        at += 1;
    }
    names
}

/// Whether `facts` holds a value Sylvia measured for input `name`; an entry marked `not_measured`
/// has none.
fn measured_input(facts: &[Json], name: &str) -> bool {
    facts.iter().any(|fact| {
        fact.get("input").and_then(Json::as_str) == Some(name)
            && fact.get("value").is_some_and(|v| !v.is_null())
    })
}

/// `reason` is model-safe: nonempty, trimmed, at most 500 code points, no control characters.
fn model_safe(reason: &str) -> bool {
    !reason.is_empty()
        && reason == sylvia_base::text::strip(reason)
        && sylvia_base::text::len(reason) <= 500
        && !reason.chars().any(|c| (c as u32) < 32)
}

impl DomainError {
    pub fn value(message: impl Into<String>) -> Self {
        Self::Value(message.into())
    }

    pub fn type_error(message: impl Into<String>) -> Self {
        Self::Type(message.into())
    }

    /// `CommandRejected(message)` with the default code `command_rejected`.
    pub fn command_rejected(message: impl Into<String>) -> Self {
        Self::command_rejected_with(message, "command_rejected", Vec::new())
    }

    /// A `CommandRejected` with a code and at most 16 diagnostics (the rest are dropped).
    pub fn command_rejected_with(
        message: impl Into<String>,
        code: impl Into<String>,
        mut diagnostics: Vec<RulesetDiagnostic>,
    ) -> Self {
        diagnostics.truncate(16);
        Self::Rejected {
            error_type: "CommandRejected",
            code: code.into(),
            message: message.into(),
            diagnostics,
            mechanics: None,
        }
    }

    /// An `AuthorityError` subclass with a class code: `SchemaIdentityError`
    /// (`schema_identity_mismatch`), `WrongOwner`, `WrongWriter`, `StaleRevision`,
    /// `IdempotencyConflict`, or `OwnerConflict` (no code of its own: `command_rejected`).
    pub fn authority(error_type: &'static str, message: impl Into<String>) -> Self {
        let code = match error_type {
            "SchemaIdentityError" => "schema_identity_mismatch",
            "WrongOwner" => "wrong_owner",
            "WrongWriter" => "wrong_writer",
            "StaleRevision" => "stale_revision",
            "IdempotencyConflict" => "idempotency_conflict",
            _ => "command_rejected",
        };
        Self::Rejected {
            error_type,
            code: code.into(),
            message: message.into(),
            diagnostics: Vec::new(),
            mechanics: None,
        }
    }

    /// A `MechanicsRejected`. Fails with a `ValueError` when a refusal reason is not model-safe.
    pub fn mechanics_rejected(
        message: impl Into<String>,
        code: impl Into<String>,
        mut details: MechanicsDetails,
    ) -> DomainResult<Self> {
        details.validation_issues.truncate(64);
        details.refusal_reasons.truncate(64);
        if details.refusal_reasons.iter().any(|reason| !model_safe(reason)) {
            return Err(Self::value("Ruleset precondition reasons are not model-safe"));
        }
        Ok(Self::Rejected {
            error_type: "MechanicsRejected",
            code: code.into(),
            message: message.into(),
            diagnostics: Vec::new(),
            mechanics: Some(Box::new(details)),
        })
    }

    /// This refusal with the facts Sylvia measured for the call. Only a mechanics refusal carries
    /// them; any other error is unchanged. An input Sylvia measured is no field for the GM to
    /// correct, so it leaves `field_paths` even when the refusal's reason names it.
    pub fn with_derived_facts(mut self, facts: &[Json]) -> Self {
        if let Self::Rejected { mechanics: Some(details), .. } = &mut self {
            if !facts.is_empty() {
                details.derived_facts = facts.to_vec();
                details.field_paths.retain(|path| !measured_input(facts, path));
            }
        }
        self
    }

    /// A `RulesetPreconditionRejected` carrying the safe reason and the full reasons.
    pub fn ruleset_precondition_rejected(safe_reason: &str, reasons: &[String]) -> DomainResult<Self> {
        if !model_safe(safe_reason) {
            return Err(Self::value("Ruleset precondition reason is not model-safe"));
        }
        let mut refusal_reasons: Vec<String> = Vec::new();
        for reason in std::iter::once(safe_reason).chain(reasons.iter().map(String::as_str)) {
            if !refusal_reasons.iter().any(|existing| existing == reason) {
                refusal_reasons.push(reason.to_owned());
            }
        }
        // A reason that names the caller's input ("Missing input 'x'", "input 'x'") gives its
        // field path, so the GM can correct or report it without guessing.
        let mut field_paths: Vec<String> = Vec::new();
        for name in refusal_reasons.iter().flat_map(|reason| named_inputs(reason)) {
            if !field_paths.contains(&name) {
                field_paths.push(name);
            }
        }
        let details = MechanicsDetails { field_paths, refusal_reasons, ..Default::default() };
        match Self::mechanics_rejected(safe_reason, "ruleset_precondition_failed", details)? {
            Self::Rejected { code, message, diagnostics, mechanics, .. } => Ok(Self::Rejected {
                error_type: "RulesetPreconditionRejected",
                code,
                message,
                diagnostics,
                mechanics,
            }),
            _ => unreachable!("mechanics_rejected builds a rejection"),
        }
    }

    /// An uncaught exception of the named class.
    pub fn uncaught(error_type: &'static str, message: impl Into<String>) -> Self {
        Self::Uncaught { error_type, message: message.into() }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Value(message)
            | Self::Type(message)
            | Self::Diagnosed { message, .. }
            | Self::Issues { message, .. }
            | Self::Rejected { message, .. }
            | Self::Uncaught { message, .. } => message,
        }
    }

    /// The message in the words a player may read: [`MISSING_SUBJECT`] where the message names a
    /// creature or object for the GM, else the message itself.
    pub fn player_message(&self) -> &str {
        match self.mechanics() {
            Some(details) if details.missing_subject => MISSING_SUBJECT,
            _ => self.message(),
        }
    }

    /// This refusal marked as one for a creature or object the campaign holds nothing about. Only a
    /// mechanics refusal can be; any other error is unchanged.
    pub fn for_a_missing_subject(mut self) -> Self {
        if let Self::Rejected { mechanics: Some(details), .. } = &mut self {
            details.missing_subject = true;
        }
        self
    }

    /// `error.issues` of an [`DomainError::Issues`] error, else empty.
    pub fn issues(&self) -> &[MechanicsValidationIssue] {
        match self {
            Self::Issues { issues, .. } => issues,
            _ => &[],
        }
    }

    /// `error.diagnostics`, empty for a plain `ValueError` or `TypeError`.
    pub fn diagnostics(&self) -> &[RulesetDiagnostic] {
        match self {
            Self::Diagnosed { diagnostics, .. } | Self::Rejected { diagnostics, .. } => diagnostics,
            _ => &[],
        }
    }

    /// `error.code` of an `AuthorityError`.
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Rejected { code, .. } => Some(code),
            _ => None,
        }
    }

    /// The fields of a `MechanicsRejected`.
    pub fn mechanics(&self) -> Option<&MechanicsDetails> {
        match self {
            Self::Rejected { mechanics: Some(details), .. } => Some(details),
            _ => None,
        }
    }

    /// The error's class name, as the owner reports it.
    pub fn python_class(&self) -> &'static str {
        match self {
            Self::Value(_) => "ValueError",
            Self::Type(_) => "TypeError",
            Self::Diagnosed { error_type, .. }
            | Self::Issues { error_type, .. }
            | Self::Rejected { error_type, .. }
            | Self::Uncaught { error_type, .. } => error_type,
        }
    }

    /// Whether this is a `ValueError` or one of its subclasses. An authority refusal is not.
    pub fn is_value_error(&self) -> bool {
        matches!(self, Self::Value(_) | Self::Diagnosed { .. } | Self::Issues { .. })
    }

    /// The owner reply for this error if it reaches the owner uncaught.
    ///
    /// The owner replies to a `ValueError` or an authority refusal with its code (or
    /// `command_rejected`), message and diagnostics; `error_type` is the class name. It does not
    /// catch a `TypeError` or the [`DomainError::Uncaught`] classes: those become its
    /// `internal_error` reply, which the owner writes, so this returns `None`.
    pub fn rejection(&self) -> Option<CodedError> {
        if let Self::Type(_) | Self::Uncaught { .. } = self {
            return None;
        }
        let code = self.code().unwrap_or("command_rejected");
        Some(
            CodedError::new(code, self.message())
                .with_diagnostics(self.diagnostics().iter().map(|d| Json::Object(d.as_payload())).collect())
                .with_error_type(self.python_class()),
        )
    }
}

/// Result alias for domain validation.
pub type DomainResult<T> = Result<T, DomainError>;

#[cfg(test)]
mod tests {
    use super::*;

    /// A mechanics refusal carries the facts Sylvia measured; any other error is unchanged, and no
    /// facts leave the refusal as it was.
    #[test]
    fn a_mechanics_refusal_carries_its_measured_facts() {
        let fact = serde_json::json!({"input": "attack_distance", "value": 30, "given": 5, "source": "map"});
        let refusal = DomainError::ruleset_precondition_rejected("Out of reach.", &[]).unwrap();
        let measured = refusal.clone().with_derived_facts(std::slice::from_ref(&fact));
        assert_eq!(measured.mechanics().unwrap().derived_facts, vec![fact.clone()]);
        assert_eq!(refusal.clone().with_derived_facts(&[]), refusal);
        let other = DomainError::value("not a refusal");
        assert_eq!(other.clone().with_derived_facts(&[fact]), other);
    }

    /// A refusal naming an input Sylvia measured leaves it out of `field_paths`: the GM can't
    /// correct a measured value. An input Sylvia couldn't measure stays the GM's to give.
    #[test]
    fn a_measured_input_is_no_field_to_correct() {
        let refusal = DomainError::ruleset_precondition_rejected(
            "The Unarmed Strike target must be within 5 feet. Check input 'distance'.",
            &[],
        )
        .unwrap();
        assert_eq!(refusal.mechanics().unwrap().field_paths, vec!["distance".to_owned()]);
        let measured = serde_json::json!({"input": "distance", "value": 35, "source": "map"});
        let refused = refusal.clone().with_derived_facts(&[measured]);
        assert!(refused.mechanics().unwrap().field_paths.is_empty());
        let unmeasured = serde_json::json!({"input": "distance", "not_measured": "measurement_failed", "reason": "no map"});
        let kept = refusal.with_derived_facts(&[unmeasured]);
        assert_eq!(kept.mechanics().unwrap().field_paths, vec!["distance".to_owned()]);
    }

    #[test]
    fn payload_bounds_and_strips_private_paths() {
        let diagnostic = RulesetDiagnostic {
            code: "c".into(),
            phase: "content".into(),
            message: "é".repeat(600),
            file: Some("C:\\Users\\someone\\pkg\\ruleset.json".into()),
            path: Some("$.a\\b".into()),
            ..Default::default()
        };
        let payload = diagnostic.as_payload();
        assert_eq!(payload["file"], "ruleset.json");
        assert_eq!(payload["path"], "$.a/b");
        assert_eq!(payload["message"].as_str().unwrap().chars().count(), 500);
        assert_eq!(payload.keys().collect::<Vec<_>>(), ["code", "phase", "message", "file", "path"]);
    }

    #[test]
    fn rejections_name_the_python_class() {
        assert_eq!(DomainError::value("x").rejection().unwrap().error_type, Some("ValueError"));
        let shaped = DomainError::Diagnosed {
            error_type: "ContentShapeError",
            message: "m".into(),
            diagnostics: vec![RulesetDiagnostic { code: "c".into(), ..Default::default() }],
        };
        let reply = shaped.rejection().unwrap();
        assert_eq!(reply.error_type, Some("ContentShapeError"));
        assert_eq!(reply.diagnostics.len(), 1);
        assert!(DomainError::type_error("x").rejection().is_none());
    }
}
