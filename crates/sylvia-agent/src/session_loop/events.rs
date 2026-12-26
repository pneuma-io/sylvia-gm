//! The events a provider turn sends the session loop, and a rejected action's return channel.
//!
//! Each kind is a variant holding exactly what it needs, so an action event always carries its
//! command.

use std::sync::{Arc, Mutex};
use sylvia_app::authority::narration_attempts::ResultLine;
use sylvia_base::json::{self, Dump};
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::authority::ActionCommand;
use sylvia_domain::error::MechanicsDetails;

/// What a [`ProviderEvent`] is, without its payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderEventKind {
    PrivateReasoning,
    PrivateContinuation,
    SafeThink,
    Talk,
    Action,
    Evidence,
    ProseComplete,
    Present,
}

impl ProviderEventKind {
    /// The enum's value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PrivateReasoning => "private_reasoning",
            Self::PrivateContinuation => "private_continuation",
            Self::SafeThink => "safe_think",
            Self::Talk => "talk",
            Self::Action => "action",
            Self::Evidence => "evidence",
            Self::ProseComplete => "prose_complete",
            Self::Present => "present",
        }
    }
}

/// `ProviderActionFeedback`: the mutable return channel for a privacy-safe rejected provider
/// action. The session loop writes `rejection` while the turn waits for its next event; the turn
/// reads it once resumed. Clones share the one channel.
#[derive(Debug, Clone, Default)]
pub struct ProviderActionFeedback(Arc<Mutex<Option<JsonMap>>>);

impl ProviderActionFeedback {
    /// No rejection yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// The rejection waiting for the turn, if any.
    pub fn rejection(&self) -> Option<JsonMap> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Sets or clears the rejection.
    pub fn set_rejection(&self, rejection: Option<JsonMap>) {
        *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = rejection;
    }
}

/// Two channels are equal when they hold the same rejection (a channel equals itself), so tests
/// can compare emitted events.
impl PartialEq for ProviderActionFeedback {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.rejection() == other.rejection()
    }
}

/// The exact bounded correction facts a GM needs after mechanics reject. `code` and `reason` are
/// the error's `code` and `str(error)`.
pub fn mechanics_rejection_feedback(code: &str, reason: &str, details: &MechanicsDetails) -> JsonMap {
    let mut validation = JsonMap::new();
    validation.insert(
        "field_paths".into(),
        Json::Array(details.field_paths.iter().map(|path| Json::from(path.as_str())).collect()),
    );
    if !details.validation_issues.is_empty() {
        validation.insert(
            "issues".into(),
            Json::Array(
                details.validation_issues.iter().map(|issue| Json::Object(issue.as_payload())).collect(),
            ),
        );
    }
    let correction_source = if details.validation_issues.is_empty() {
        "the refusal reasons and validation.field_paths"
    } else {
        "validation.issues"
    };
    let mut feedback = JsonMap::new();
    feedback.insert("status".into(), "rejected".into());
    feedback.insert("code".into(), code.into());
    feedback.insert("reason".into(), reason.into());
    if details.refusal_reasons.len() > 1 {
        feedback.insert(
            "reasons".into(),
            Json::Array(details.refusal_reasons.iter().map(|reason| Json::from(reason.as_str())).collect()),
        );
    }
    feedback.insert("validation".into(), Json::Object(validation));
    feedback.insert("state_changed".into(), Json::Bool(details.state_changed));
    // What Sylvia measured for the call, so the GM sees the value that decided the refusal.
    if !details.derived_facts.is_empty() {
        feedback.insert("derived_facts".into(), Json::Array(details.derived_facts.clone()));
    }
    let instruction = if let Some(measured) = decided_by_measurement(details) {
        measured.to_owned()
    } else {
        format!(
            "Use {correction_source} and the current tool schemas to correct every declared field. If this \
             operation cannot represent the intended action, choose a different currently exposed operation that \
             can. Do not repeat an identical rejected call."
        )
    };
    feedback.insert("instruction".into(), instruction.into());
    feedback
}

/// For a refusal that no argument can fix and that Sylvia measured for: the measured values
/// stand, and the declared action is carried out by the route the refusal names.
const MEASURED_REFUSAL_INSTRUCTION: &str = "derived_facts are values Sylvia measured, not arguments to \
     correct. If the declared action can still be carried out, do it now by the route the refusal names, \
     using the currently exposed operations; ask the player only if the routes differ in a way they would \
     care about. Do not repeat an identical rejected call.";

/// For a call whose only schema issues are on values Sylvia measured: this operation can't act
/// on them as they stand, and the declared action is carried out another way.
const MEASURED_BOUND_INSTRUCTION: &str = "derived_facts are values Sylvia measured, not arguments to \
     correct; validation.issues name the bounds they fall outside, so this operation cannot act from \
     here. If the declared action can still be carried out, do it now another way the currently exposed \
     operations allow, such as moving first; ask the player only if the routes differ in a way they \
     would care about. Do not repeat an identical rejected call.";

/// The instruction for a refusal Sylvia's measurements decided: no field is left to correct,
/// something was measured, and any schema issue is on a measured value.
fn decided_by_measurement(details: &MechanicsDetails) -> Option<&'static str> {
    let measured = |name: &str| {
        details.derived_facts.iter().any(|fact| {
            fact.get("input").and_then(Json::as_str) == Some(name)
                && fact.get("value").is_some_and(|value| !value.is_null())
        })
    };
    let any_measured =
        details.derived_facts.iter().any(|fact| fact.get("value").is_some_and(|value| !value.is_null()));
    if !details.field_paths.is_empty() || !any_measured {
        None
    } else if details.validation_issues.is_empty() {
        Some(MEASURED_REFUSAL_INSTRUCTION)
    } else if details.validation_issues.iter().all(|issue| measured(&issue.path)) {
        Some(MEASURED_BOUND_INSTRUCTION)
    } else {
        None
    }
}

/// One event a provider turn streams to the session loop.
#[derive(Debug, Clone, PartialEq)]
pub enum ProviderEvent {
    PrivateReasoning {
        text: String,
        response_id: Option<String>,
    },
    /// Native protocol data as JSON text, kept out of public tool evidence.
    PrivateContinuation {
        text: String,
        response_id: String,
    },
    SafeThink {
        text: String,
    },
    Talk {
        text: String,
        response_blocks: Option<Vec<JsonMap>>,
        response_id: Option<String>,
    },
    Action {
        command: ActionCommand,
        feedback: Option<ProviderActionFeedback>,
    },
    Evidence {
        message_id: String,
        payload: JsonMap,
    },
    ProseComplete,
    /// Show the player the response so far: its released words, then its committed results, each
    /// followed by the `lines` the Ruleset wrote for its action.
    Present {
        lines: Vec<ResultLine>,
    },
}

impl ProviderEvent {
    /// Native protocol data as JSON text, kept out of public tool evidence. A JSON map cannot
    /// hold a non-finite number.
    pub fn private_continuation(payload: &JsonMap, response_id: &str) -> CodedResult<Self> {
        if response_id.is_empty() {
            return Err(CodedError::rejected("Native continuation requires a response identity")
                .with_error_type("ValueError"));
        }
        Ok(Self::PrivateContinuation {
            text: json::dumps(&Json::Object(payload.clone()), Dump::DEFAULT.ascii(false)),
            response_id: response_id.to_owned(),
        })
    }

    /// What the event is, without its payload.
    pub fn kind(&self) -> ProviderEventKind {
        match self {
            Self::PrivateReasoning { .. } => ProviderEventKind::PrivateReasoning,
            Self::PrivateContinuation { .. } => ProviderEventKind::PrivateContinuation,
            Self::SafeThink { .. } => ProviderEventKind::SafeThink,
            Self::Talk { .. } => ProviderEventKind::Talk,
            Self::Action { .. } => ProviderEventKind::Action,
            Self::Evidence { .. } => ProviderEventKind::Evidence,
            Self::ProseComplete => ProviderEventKind::ProseComplete,
            Self::Present { .. } => ProviderEventKind::Present,
        }
    }

    /// The event's text: reasoning, a continuation, a safe thought or talk.
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::PrivateReasoning { text, .. }
            | Self::PrivateContinuation { text, .. }
            | Self::SafeThink { text }
            | Self::Talk { text, .. } => Some(text),
            _ => None,
        }
    }

    /// The provider response the event came from, where it names one.
    pub fn response_id(&self) -> Option<&str> {
        match self {
            Self::PrivateReasoning { response_id, .. } | Self::Talk { response_id, .. } => {
                response_id.as_deref()
            }
            Self::PrivateContinuation { response_id, .. } => Some(response_id),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::mechanics_rejection_feedback;
    use serde_json::json;
    use sylvia_domain::error::{MechanicsDetails, MechanicsValidationIssue};

    /// The GM's refusal feedback lists what Sylvia measured, and only when it measured.
    #[test]
    fn rejection_feedback_lists_measured_facts() {
        let fact = json!({"input": "attack_distance", "value": 30, "given": 5, "source": "map"});
        let details = MechanicsDetails { derived_facts: vec![fact.clone()], ..Default::default() };
        let feedback = mechanics_rejection_feedback("ruleset_precondition_failed", "Out of reach.", &details);
        assert_eq!(feedback["derived_facts"], json!([fact]));
        let plain = mechanics_rejection_feedback(
            "ruleset_precondition_failed",
            "Out of reach.",
            &MechanicsDetails::default(),
        );
        assert!(plain.get("derived_facts").is_none());
    }

    /// A refusal decided by a measured value tells the GM to take the route the refusal names;
    /// one with a field to correct keeps the correction instruction.
    #[test]
    fn a_measured_refusal_points_to_the_route() {
        let fact = json!({"input": "attack_distance", "value": 35, "source": "map"});
        let measured = MechanicsDetails { derived_facts: vec![fact.clone()], ..Default::default() };
        let feedback =
            mechanics_rejection_feedback("ruleset_precondition_failed", "Out of reach.", &measured);
        assert!(feedback["instruction"].as_str().unwrap().contains("by the route the refusal names"));
        let correctable = MechanicsDetails {
            derived_facts: vec![fact],
            field_paths: vec!["attack_mode".into()],
            ..Default::default()
        };
        let feedback =
            mechanics_rejection_feedback("ruleset_precondition_failed", "Wrong mode.", &correctable);
        assert!(feedback["instruction"].as_str().unwrap().starts_with("Use the refusal reasons"));
    }

    /// A schema issue on a measured value tells the GM the operation can't act from here; an issue
    /// on a value the GM gave keeps the correction instruction.
    #[test]
    fn a_measured_value_out_of_bounds_points_to_another_way() {
        let fact = json!({"input": "distance", "value": 35, "source": "map"});
        let issue = |path: &str| MechanicsValidationIssue {
            path: path.into(),
            kind: "above_maximum".into(),
            maximum: Some(5.into()),
            ..Default::default()
        };
        let measured = MechanicsDetails {
            derived_facts: vec![fact.clone()],
            validation_issues: vec![issue("distance")],
            ..Default::default()
        };
        let feedback = mechanics_rejection_feedback("invalid_schema", "Rejected.", &measured);
        assert!(feedback["instruction"].as_str().unwrap().contains("cannot act from here"));
        let given = MechanicsDetails {
            derived_facts: vec![fact],
            validation_issues: vec![issue("distance"), issue("bonus")],
            ..Default::default()
        };
        let feedback = mechanics_rejection_feedback("invalid_schema", "Rejected.", &given);
        assert!(feedback["instruction"].as_str().unwrap().starts_with("Use validation.issues"));
    }
}
