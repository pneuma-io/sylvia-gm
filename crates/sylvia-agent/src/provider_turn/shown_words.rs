//! The words a reply wrote beside its calls. They are the GM's own notes and are never shown to
//! the player: only `narrate` blocks and the close's response reach the story. Sylvia's
//! copy keeps them (D53), so the GM is told in plain words when it wrote some: a refused batch's
//! correction ([`super::tool_checks`], [`super::turn`]) and a `narrate` call's result
//! ([`super::tool_batch`]) say they were not shown.

use super::decisions::looks_like_private_deliberation;
use super::state::ProviderTurnState;
use crate::provider_session::request::contains_serialized_tool_call;
use crate::provider_session::texts::gm_text;

/// For the correction of a refused batch: Sylvia's copy keeps the words the reply wrote beside its
/// mechanics, but they are never shown, so the GM is told so in plain words and doesn't build on
/// text the player hasn't read (D53).
pub fn unshown_words_note(state: &ProviderTurnState) -> Option<&'static str> {
    (crate::context_ledger::keeps_words_beside_calls()
        && state.locals.round_has_non_narrative_call
        && (words_beside_calls(state).is_some() || !state.locals.beat_blocks.is_empty()))
    .then(|| gm_text("refused_batch_words"))
}

/// The reply's words beside its calls, if it wrote any the GM could mistake for shown: not empty,
/// not tool syntax written as text and not private planning.
pub(super) fn words_beside_calls(state: &ProviderTurnState) -> Option<String> {
    let text = state.locals.assistant_text.concat();
    let written = !text.trim().is_empty()
        && !contains_serialized_tool_call(&text)
        && !looks_like_private_deliberation(&text);
    written.then_some(text)
}
