//! What execution raises: the runtime's own errors and any other error a handler lets through,
//! kept as its class and message for the effect wrapper's `Effect '{type}' failed: {message}`.

use crate::error::EngineError;
use crate::expr::EvalError;
use sylvia_domain::authority::MechanicsChoiceRequest;

/// The class of [`ExecError::ruleset_expression`].
pub const RULESET_EXPRESSION_ERROR: &str = "RulesetExpressionError";

/// One exception in flight.
#[derive(Debug, Clone, PartialEq)]
pub enum ExecError {
    /// The rules refusing, not an engine fault.
    /// `unknown_references`: the ids an inner call named that nothing is saved under.
    PreCondition { condition: String, message: String, unknown_references: Vec<String> },
    /// Typed control flow for one package choice.
    Suspended(Box<MechanicsChoiceRequest>),
    /// An effect's failure; displayed as `Effect '{type}' failed: {message}`.
    Effect { effect_type: String, message: String },
    /// An expression error, with its message.
    Expression { class: &'static str, message: String },
    /// Any other error: its class (`ValueError`, `KeyError`, `PackageRuntimeError`, ...) and
    /// message.
    Python { class: &'static str, message: String },
}

impl ExecError {
    pub fn precondition(condition: impl Into<String>, message: impl Into<String>) -> Self {
        Self::unknown_references(condition, message, Vec::new())
    }

    /// An inner call's refusal, with the ids it named that nothing is saved under, if any.
    pub fn unknown_references(
        condition: impl Into<String>,
        message: impl Into<String>,
        unknown_references: Vec<String>,
    ) -> Self {
        Self::PreCondition { condition: condition.into(), message: message.into(), unknown_references }
    }

    /// An action that looked for a route went past what one action may run: a refusal in plain words,
    /// since nothing the caller declared is wrong. `ExecutionBudget::ran_out_on` keeps which limit.
    pub fn no_way() -> Self {
        Self::precondition("route", "The rules can't find a way there. Choose a nearer spot.")
    }

    /// The action has stored as many spatial results as it may.
    pub fn too_many_map_records() -> Self {
        Self::package_runtime("Spatial query evidence exceeds the action limit")
    }

    pub fn effect(effect_type: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Effect { effect_type: effect_type.into(), message: message.into() }
    }

    pub fn package_runtime(message: impl Into<String>) -> Self {
        Self::Python { class: "PackageRuntimeError", message: message.into() }
    }

    /// A `KeyError` whose message is the key's repr.
    pub fn key_error(key: &str) -> Self {
        Self::Python { class: "KeyError", message: crate::expr::value::Value::str(key).repr() }
    }

    pub fn type_error(message: impl Into<String>) -> Self {
        Self::Python { class: "TypeError", message: message.into() }
    }

    pub fn value_error(message: impl Into<String>) -> Self {
        Self::Python { class: "ValueError", message: message.into() }
    }

    /// An expression that can't be left empty (a cost's condition): a ruleset mistake, so the call
    /// fails and commits nothing.
    pub fn ruleset_expression(message: impl Into<String>) -> Self {
        Self::Python { class: RULESET_EXPRESSION_ERROR, message: message.into() }
    }

    /// Whether this leaves every execution layer untouched: a suspended choice.
    pub fn passes_through(&self) -> bool {
        matches!(self, Self::Suspended(_))
    }

    /// The error's class name.
    pub fn class_name(&self) -> &'static str {
        match self {
            Self::PreCondition { .. } => "PreConditionError",
            Self::Suspended(_) => "MechanicsChoiceSuspended",
            Self::Effect { .. } => "EffectExecutionError",
            Self::Expression { class, .. } | Self::Python { class, .. } => class,
        }
    }

    /// The error's message.
    pub fn message(&self) -> String {
        match self {
            Self::PreCondition { message, .. } => message.clone(),
            Self::Suspended(_) => "Package mechanic is awaiting an authorized choice".into(),
            Self::Effect { effect_type, message } => format!("Effect '{effect_type}' failed: {message}"),
            Self::Expression { message, .. } | Self::Python { message, .. } => message.clone(),
        }
    }

    /// The effect wrapper: choices, preconditions and effect errors pass through; anything else
    /// becomes an effect error carrying the original message.
    pub fn in_effect(self, effect_type: &str) -> Self {
        match self {
            Self::PreCondition { .. } | Self::Suspended(_) | Self::Effect { .. } => self,
            other => Self::effect(effect_type, other.message()),
        }
    }
}

impl From<EvalError> for ExecError {
    fn from(error: EvalError) -> Self {
        match error {
            EvalError::Expression(error) => {
                Self::Expression { class: error.class_name(), message: error.message }
            }
            EvalError::Py(error) => error.into(),
        }
    }
}

impl From<EngineError> for ExecError {
    fn from(error: EngineError) -> Self {
        Self::Python { class: error.kind.name(), message: error.message }
    }
}

/// A float truncated to an integer: `OverflowError` for an infinity, `ValueError` for NaN,
/// and the integer-range refusal beyond `i64` (`differences.md` row 5).
pub fn float_to_int(value: f64) -> Result<i64, ExecError> {
    if value.is_nan() {
        return Err(ExecError::value_error("cannot convert float NaN to integer"));
    }
    if value.is_infinite() {
        return Err(ExecError::Python {
            class: "OverflowError",
            message: "cannot convert float infinity to integer".into(),
        });
    }
    let truncated = value.trunc();
    if (-9.223_372_036_854_776e18..9.223_372_036_854_776e18).contains(&truncated) {
        Ok(truncated as i64)
    } else {
        Err(ExecError::value_error(sylvia_base::text::INT_RANGE_MESSAGE))
    }
}
