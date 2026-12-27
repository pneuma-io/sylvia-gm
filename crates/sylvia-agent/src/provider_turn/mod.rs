//! The GM provider turn's shared state, its decision points and its phases.
//!
//! - [`state`]: the turn state.
//! - [`decisions`]: the questions the phases ask of it.
//! - [`mistakes`]: the count of the model's mistakes in a row, and the question at the limit.
//! - [`round`]: one provider round (`prepare_round_catalog`, `prepare_provider_round`,
//!   `stream_provider_round`).
//! - [`tool_checks`]: the tool batch's checks, refusals and settled results.
//! - [`tool_batch`]: one round's tool batch, admitted and run.
//! - [`later_call`]: whether a later state-changing call of one reply may run.
//! - [`hand_back`]: when a reply hands the story back before another turn begins.
//! - [`beats`]: the response shown to the player as it is played.
//! - [`shown_words`]: the words beside a reply's calls, never shown, and what the GM is told.
//!
//! A phase is given a [`TurnEvents`] sink and awaits each event it emits, so the session loop
//! handles the event before the phase goes on.

pub mod actor;
mod batch_texts;
pub mod beats;
pub mod decisions;
pub mod hand_back;
pub mod later_call;
pub mod loader;
pub mod mistakes;
pub mod narration;
pub mod round;
pub mod shown_words;
pub mod state;
pub mod tool_batch;
pub mod tool_checks;
pub mod turn;

use crate::session_loop::ProviderEvent;
use sylvia_base::CodedError;
use sylvia_provider::error::ProviderError;
use sylvia_provider::BoxFuture;

/// How a turn phase fails: an owner refusal or fault (`CommandRejected` and the rest, as the owner
/// reports them), or a provider error that reaches the provider-error reply.
#[derive(Debug, Clone)]
pub enum TurnFailure {
    Coded(CodedError),
    Provider(ProviderError),
}

impl From<CodedError> for TurnFailure {
    fn from(error: CodedError) -> Self {
        Self::Coded(error)
    }
}

impl From<ProviderError> for TurnFailure {
    fn from(error: ProviderError) -> Self {
        Self::Provider(error)
    }
}

/// The result of a turn phase.
pub type TurnResult<T> = Result<T, TurnFailure>;

/// Where a phase's events go: the session loop handles each one before the phase continues
/// (a phase and the loop that consumes its events).
pub trait TurnEvents: Send {
    /// Handle one event; an error stops the phase there.
    fn emit(&mut self, event: ProviderEvent) -> BoxFuture<'_, TurnResult<()>>;

    /// Whether the loop shows the response in beats (`SessionEvents::shows_beats`).
    fn shows_beats(&self) -> bool {
        false
    }
}
