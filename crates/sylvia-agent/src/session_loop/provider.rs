//! What the session loop runs for one provider turn. Both the GM's provider session adapter and
//! the Builder's session are session providers.
//!
//! The provider is given the loop's [`SessionEvents`] and awaits [`SessionEvents::emit`] for each
//! event, so each event is handled before the provider continues, as with the turn phases'
//! `TurnEvents`.

use super::{ProviderEvent, SessionProviderInput};
use crate::provider_turn::TurnFailure;
use sylvia_base::CodedError;
use sylvia_provider::{BoxFuture, ProviderError};

/// A provider the session loop runs to the end.
pub trait SessionProvider: Send + Sync {
    /// Run one provider turn, emitting its events through `events`.
    fn run<'a>(
        &'a self,
        input: SessionProviderInput,
        events: &'a mut dyn SessionEvents,
    ) -> BoxFuture<'a, Result<(), SessionProviderError>>;
}

/// The session loop's side of the generator.
pub trait SessionEvents: Send {
    /// Handle one event. An error stops the provider there and is what the loop raises.
    fn emit(&mut self, event: ProviderEvent) -> BoxFuture<'_, Result<(), SessionProviderError>>;

    /// Whether the response is shown to the player in beats as it is played (#956): its words
    /// released beside the calls they describe, each with [`ProviderEvent::Present`]. Otherwise
    /// the response is released once, at its close.
    fn shows_beats(&self) -> bool {
        false
    }
}

/// How a session provider's turn failed.
#[derive(Debug)]
pub struct SessionProviderError {
    /// What the loop raises to the command, after recording the interrupted terminal.
    pub error: SessionFailure,
    /// `AgentLoopError.reason`, when the error is an `AgentLoopError` or its `__cause__` is one.
    /// The loop records it as the interrupted terminal's `reason_code`.
    pub loop_reason: Option<String>,
}

/// The exception a session provider raised.
#[derive(Debug)]
pub enum SessionFailure {
    /// A refusal or a provider failure, as the turn phases report them.
    Turn(TurnFailure),
    /// The Builder runner's own failure: `message` is the reason's user message.
    AgentLoop { reason: String, message: String },
}

impl SessionProviderError {
    /// The Builder runner's failure, with its user message.
    pub fn agent_loop(reason: impl Into<String>, message: impl Into<String>) -> Self {
        let reason = reason.into();
        Self {
            loop_reason: Some(reason.clone()),
            error: SessionFailure::AgentLoop { reason, message: message.into() },
        }
    }

    /// `raise error from loop_error`: `error`, with an `AgentLoopError` of `reason` as its cause.
    pub fn caused_by_loop(error: impl Into<TurnFailure>, reason: impl Into<String>) -> Self {
        Self { error: SessionFailure::Turn(error.into()), loop_reason: Some(reason.into()) }
    }
}

impl From<TurnFailure> for SessionProviderError {
    fn from(error: TurnFailure) -> Self {
        Self { error: SessionFailure::Turn(error), loop_reason: None }
    }
}

impl From<CodedError> for SessionProviderError {
    fn from(error: CodedError) -> Self {
        TurnFailure::Coded(error).into()
    }
}

impl From<ProviderError> for SessionProviderError {
    fn from(error: ProviderError) -> Self {
        TurnFailure::Provider(error).into()
    }
}
