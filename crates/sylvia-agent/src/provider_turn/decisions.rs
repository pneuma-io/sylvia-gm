//! `agent/_provider_turn_decisions.py`: the pure questions asked at the GM turn's decision
//! points.
//!
//! Each reads the turn locals in Python's order and short-circuits where Python's `and`/`or`
//! does, so a local read before its phase assigned it fails with `UnboundLocalError` at the
//! same point (see [`super::state`]).

use super::state::ProviderTurnState;
use crate::provider_session::context::{splitlines, SessionProviderInput};
use sylvia_base::{text, Json};
use sylvia_domain::authority::{ModelToolBehavior, WriterRole};

/// `_buffered_narration_is_settled`.
pub fn buffered_narration_is_settled(state: &ProviderTurnState) -> bool {
    state.locals.buffered_narration.is_some()
        && state.progress.campaign_file_disposition_in_exchange
        && !state.obligations.buffered_narration_needs_disposition
}

/// `_required_transition_can_run`.
pub fn required_transition_can_run(state: &ProviderTurnState) -> bool {
    !state.locals.required_transitions.is_empty() && !state.obligations.engine_transition_review_pending
}

/// `_actor_decision_can_be_requested`.
pub fn actor_decision_can_be_requested(state: &ProviderTurnState) -> bool {
    !state.obligations.engine_transition_review_pending && !state.locals.participant_ooc_only
}

/// `_tool_round_needs_correction`.
pub fn tool_round_needs_correction(state: &ProviderTurnState) -> bool {
    state.progress.round_failed
}

/// `_tool_round_can_release_narration`.
pub fn tool_round_can_release_narration(state: &ProviderTurnState) -> bool {
    !state.locals.round_has_non_narrative_call
        && state.locals.buffered_narration.is_some()
        && state.progress.campaign_file_disposition_in_exchange
        && !state.obligations.buffered_narration_needs_disposition
}

/// `_held_campaign_file_narration_is_needed`.
pub fn held_campaign_file_narration_is_needed(state: &ProviderTurnState) -> bool {
    state.locals.narration.is_empty()
        && state.locals.buffered_narration.is_some()
        && state.obligations.campaign_file_narration_pending
}

/// `_narration_repeats_previous_player_response`.
pub fn narration_repeats_previous_player_response(state: &ProviderTurnState) -> bool {
    let locals = &state.locals;
    !state.obligations.force_campaign_file_update
        && !state.obligations.campaign_file_narration_pending
        && !locals.provider_tool_call_required
        && locals.current_player_action.is_some()
        && locals.previous_player_action.is_some()
        && &locals.current_player_action != &locals.previous_player_action
        && locals.previous_player_facing_response.is_some()
        && Some(&locals.narration) == locals.previous_player_facing_response.as_ref()
}

/// `_player_boundary_prose_can_end_turn`: Ruleset control is back with the player and nothing
/// declared remains to resolve, so prose here is the turn's narration (held for the Campaign
/// File disposition, which still settles the turn before anything is shown).
pub fn player_boundary_prose_can_end_turn(state: &ProviderTurnState) -> bool {
    state.decisions.player_boundary_narration
        && !state.obligations.player_intent_resolution_required
        && !state.decisions.gm_boundary_decision
        && !state.obligations.engine_transition_review_pending
        && !state.obligations.pending_failed_tool_call
        && state.progress.any_commit_in_exchange
        && state.locals.campaign_file_disposition_supported
}

/// `_required_tool_call_is_missing`.
pub fn required_tool_call_is_missing(state: &ProviderTurnState) -> bool {
    state.locals.provider_tool_call_required
        && !state.obligations.force_campaign_file_update
        && !player_boundary_prose_can_end_turn(state)
}

/// `_PRIVATE_DELIBERATION_STARTS`.
const PRIVATE_DELIBERATION_STARTS: [&str; 4] =
    ["the player wants ", "the player's declared action ", "the declared player action ", "the user wants "];

/// `_is_private_deliberation_line(line)`.
pub fn is_private_deliberation_line(line: &str) -> bool {
    let folded = text::casefold(text::strip(line));
    PRIVATE_DELIBERATION_STARTS.iter().any(|start| folded.starts_with(start))
}

/// `_looks_like_private_deliberation(text)`: provider prose describing the player request as an
/// instruction.
pub fn looks_like_private_deliberation(text: &str) -> bool {
    splitlines(text).into_iter().any(is_private_deliberation_line)
}

/// `_narration_needs_private_correction`.
pub fn narration_needs_private_correction(state: &ProviderTurnState) -> bool {
    !state.obligations.force_campaign_file_update && looks_like_private_deliberation(&state.locals.narration)
}

/// `_campaign_file_needs_narration`.
pub fn campaign_file_needs_narration(state: &ProviderTurnState) -> bool {
    state.obligations.campaign_file_narration_pending
}

/// `_campaign_file_must_be_settled`.
pub fn campaign_file_must_be_settled(state: &ProviderTurnState) -> bool {
    state.obligations.force_campaign_file_update
}

/// `_required_tool_correction_was_abandoned`.
pub fn required_tool_correction_was_abandoned(state: &ProviderTurnState) -> bool {
    state.obligations.pending_failed_tool_call
}

/// `_round_needs_gm_decision`.
pub fn round_needs_gm_decision(state: &ProviderTurnState) -> bool {
    state.decisions.gm_boundary_decision
}

/// `_round_needs_player_intent_resolution`.
pub fn round_needs_player_intent_resolution(state: &ProviderTurnState) -> bool {
    state.obligations.player_intent_resolution_required
}

/// `_opening_needs_campaign_file_update`.
pub fn opening_needs_campaign_file_update(state: &ProviderTurnState) -> bool {
    state.locals.opening_request && !state.progress.campaign_file_commit_in_exchange
}

/// `_committed_work_needs_campaign_file_disposition`.
pub fn committed_work_needs_campaign_file_disposition(state: &ProviderTurnState) -> bool {
    state.progress.any_commit_in_exchange
        && !state.progress.campaign_file_disposition_in_exchange
        && state.locals.campaign_file_disposition_supported
        && !state.obligations.campaign_file_narration_pending
}

/// `_saved_gm_boundary_should_be_read`.
pub fn saved_gm_boundary_should_be_read(state: &ProviderTurnState) -> bool {
    state.locals.decision_boundary.is_none()
        && !state.progress.any_commit_in_exchange
        && !state.locals.participant_ooc_only
}

/// `_engine_transition_needs_review`.
pub fn engine_transition_needs_review(state: &ProviderTurnState) -> bool {
    state.obligations.engine_transition_review_pending
}

/// `_campaign_file_requires_atomic_completion`.
pub fn campaign_file_requires_atomic_completion(
    state: &ProviderTurnState,
    provider_input: &SessionProviderInput,
) -> bool {
    provider_input.session.role() == WriterRole::Dm
        && state.locals.campaign_file_disposition_supported
        && !state.progress.campaign_file_disposition_in_exchange
        && !state.obligations.campaign_file_narration_pending
}

/// `_round_requires_tool_call`.
pub fn round_requires_tool_call(
    state: &ProviderTurnState,
    atomic_campaign_file_completion_required: bool,
) -> bool {
    state.obligations.engine_transition_review_pending
        || state.obligations.force_campaign_file_update
        || state.locals.post_commit_tool_required
        || state.decisions.gm_boundary_decision
        || state.obligations.player_intent_resolution_required
        || atomic_campaign_file_completion_required
}

/// `_settled_disposition_still_owes_ooc_acknowledgement`.
pub fn settled_disposition_still_owes_ooc_acknowledgement(state: &ProviderTurnState) -> bool {
    state.locals.ooc_ack_required
        && state.progress.campaign_file_disposition_in_exchange
        && !state
            .locals
            .buffered_response_blocks
            .as_ref()
            .is_some_and(|blocks| blocks.iter().any(|block| block.get("kind") == Some(&Json::from("ooc"))))
}

/// `_held_disposition_must_be_retried`.
pub fn held_disposition_must_be_retried(state: &ProviderTurnState) -> bool {
    state.obligations.force_campaign_file_update
        && (state.locals.buffered_narration.is_some() || state.locals.buffered_raw_response_blocks.is_some())
}

/// `_tool_call_needs_fresh_catalog(state, position)`.
pub fn tool_call_needs_fresh_catalog(state: &ProviderTurnState, position: i64) -> bool {
    position > 0
        && state.progress.state_changing_call_submitted
        && state.locals.catalog_tool.as_ref().is_some_and(|tool| tool.category != "reference")
}

/// `_exchange_has_committed_work`.
pub fn exchange_has_committed_work(state: &ProviderTurnState) -> bool {
    state.progress.any_commit_in_exchange
}

/// `_round_allows_history_tool`.
pub fn round_allows_history_tool(state: &ProviderTurnState) -> bool {
    !(state.obligations.force_campaign_file_update || state.obligations.campaign_file_narration_pending)
}

/// `_player_intent_remains_pending`.
pub fn player_intent_remains_pending(state: &ProviderTurnState) -> bool {
    state.obligations.player_intent_pending
}

/// `_buffered_narration_can_be_replaced`.
pub fn buffered_narration_can_be_replaced(state: &ProviderTurnState) -> bool {
    !state.obligations.force_campaign_file_update
}

/// `_committed_tool_resolves_player_boundary`.
pub fn committed_tool_resolves_player_boundary(state: &ProviderTurnState) -> bool {
    state.locals.behavior == Some(ModelToolBehavior::ResolvesPlayerIntent)
        && state.decisions.player_boundary_narration
}

/// `_round_is_at_player_boundary`.
pub fn round_is_at_player_boundary(state: &ProviderTurnState) -> bool {
    state.decisions.player_boundary_narration
}

/// `_provisional_tool_prose_needs_review`.
pub fn provisional_tool_prose_needs_review(state: &ProviderTurnState) -> bool {
    state.obligations.provisional_tool_prose_pending
}
