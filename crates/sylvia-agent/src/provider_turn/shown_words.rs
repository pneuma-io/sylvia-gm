//! The words a reply wrote beside its calls, and whether the player may be shown them. A leaf of
//! the turn's phases: [`super::beats`] releases the words, and a refused batch's correction
//! ([`super::tool_checks`], [`super::turn`]) says they were not shown.

use super::decisions::looks_like_private_deliberation;
use super::state::ProviderTurnState;
use crate::provider_session::request::contains_serialized_tool_call;
use crate::provider_session::texts::gm_text;

/// For the correction of a refused batch: Sylvia's copy keeps the words the reply wrote beside its
/// mechanics, but a refused batch's words are never shown, so the GM is told so in plain words and
/// doesn't build on text the player hasn't read (D53).
pub fn unshown_words_note(state: &ProviderTurnState) -> Option<&'static str> {
    (crate::context_ledger::keeps_words_beside_calls()
        && state.locals.round_has_non_narrative_call
        && (releasable_words(state).is_some() || !state.locals.beat_blocks.is_empty()))
    .then(|| gm_text("refused_batch_words"))
}

/// Whether words the model wrote beside its calls can be shown: not empty, not tool syntax written
/// as text and not private planning.
pub fn can_show(text: &str) -> bool {
    !text.trim().is_empty() && !contains_serialized_tool_call(text) && !looks_like_private_deliberation(text)
}

/// The reply's words beside its calls, if they can be shown.
pub(super) fn releasable_words(state: &ProviderTurnState) -> Option<String> {
    let text = state.locals.assistant_text.concat();
    can_show(&text).then_some(text)
}
