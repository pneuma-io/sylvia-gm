//! The questions the GM turn asks at its decision points, each a plain read of the turn state.

use super::state::{ProviderTurnState, ShownRefusal};
use crate::provider_session::context::{splitlines, SessionProviderInput};
use crate::stateless_mcp::listing::NARRATE_CAPABILITY;
use crate::stateless_mcp::ModelMechanicsTool;
use sylvia_base::{text, Json, JsonMap};
use sylvia_domain::authority::{ModelToolBehavior, WriterRole};

pub fn buffered_narration_is_settled(state: &ProviderTurnState) -> bool {
    state.locals.buffered_narration.is_some()
        && state.progress.campaign_file_disposition_in_exchange
        && !state.obligations.buffered_narration_needs_disposition
}

pub fn required_transition_can_run(state: &ProviderTurnState) -> bool {
    !state.locals.required_transitions.is_empty()
        && !state.obligations.engine_transition_review_pending
        && !state.obligations.automatic_step_left_to_gm
        && !story_goes_back(state)
}

/// The player is owed a say before another turn begins, so this reply tells what happened and ends.
pub fn story_goes_back(state: &ProviderTurnState) -> bool {
    state.progress.story_goes_back
}

/// The rules refused the automatic step that is due. Whoever's turn it is, the GM has every tool to
/// put it right, and may answer the player in words when that can't be done.
pub fn refused_step_is_due(state: &ProviderTurnState) -> bool {
    state.obligations.automatic_step_left_to_gm && state.progress.refused_step.is_some()
}

pub fn actor_decision_can_be_requested(state: &ProviderTurnState) -> bool {
    !state.obligations.engine_transition_review_pending
        && !state.obligations.automatic_step_left_to_gm
        && !state.locals.participant_ooc_only
        && state.locals.open_question.is_none()
        && !story_goes_back(state)
}

pub fn tool_round_needs_correction(state: &ProviderTurnState) -> bool {
    state.progress.round_failed
}

pub fn tool_round_can_release_narration(state: &ProviderTurnState) -> bool {
    !state.locals.round_has_non_narrative_call
        && state.locals.buffered_narration.is_some()
        && state.progress.campaign_file_disposition_in_exchange
        && !state.obligations.buffered_narration_needs_disposition
}

pub fn held_campaign_file_narration_is_needed(state: &ProviderTurnState) -> bool {
    state.locals.narration.is_empty()
        && state.locals.buffered_narration.is_some()
        && state.obligations.campaign_file_narration_pending
}

pub fn narration_repeats_previous_player_response(state: &ProviderTurnState) -> bool {
    let locals = &state.locals;
    !state.obligations.force_campaign_file_update
        && !state.obligations.campaign_file_narration_pending
        && !locals.provider_tool_call_required
        && locals.current_player_action.is_some()
        && locals.previous_player_action.is_some()
        && locals.current_player_action != locals.previous_player_action
        && locals.previous_player_facing_response.is_some()
        && Some(&locals.narration) == locals.previous_player_facing_response.as_ref()
}

/// Ruleset control is back with the player and nothing declared remains to resolve, so prose here
/// is the turn's narration (held for the Campaign File disposition, which still settles the turn
/// before anything is shown).
pub fn player_boundary_prose_can_end_turn(state: &ProviderTurnState) -> bool {
    state.decisions.player_boundary_narration
        && !state.obligations.player_intent_resolution_required
        && !state.decisions.gm_boundary_decision
        && !state.obligations.engine_transition_review_pending
        && !state.obligations.pending_failed_tool_call
        && state.progress.any_commit_in_exchange
        && state.locals.campaign_file_disposition_supported
}

pub fn required_tool_call_is_missing(state: &ProviderTurnState) -> bool {
    state.locals.provider_tool_call_required
        && !state.obligations.force_campaign_file_update
        && !player_boundary_prose_can_end_turn(state)
}

const PRIVATE_DELIBERATION_STARTS: [&str; 4] =
    ["the player wants ", "the player's declared action ", "the declared player action ", "the user wants "];

pub fn is_private_deliberation_line(line: &str) -> bool {
    let folded = text::casefold(text::strip(line));
    PRIVATE_DELIBERATION_STARTS.iter().any(|start| folded.starts_with(start))
}

/// Provider prose describing the player request as an instruction.
pub fn looks_like_private_deliberation(text: &str) -> bool {
    splitlines(text).into_iter().any(is_private_deliberation_line)
}

pub fn narration_needs_private_correction(state: &ProviderTurnState) -> bool {
    !state.obligations.force_campaign_file_update && looks_like_private_deliberation(&state.locals.narration)
}

pub fn campaign_file_needs_narration(state: &ProviderTurnState) -> bool {
    state.obligations.campaign_file_narration_pending
}

pub fn campaign_file_must_be_settled(state: &ProviderTurnState) -> bool {
    state.obligations.force_campaign_file_update
}

pub fn required_tool_correction_was_abandoned(state: &ProviderTurnState) -> bool {
    state.obligations.pending_failed_tool_call
}

pub fn round_needs_gm_decision(state: &ProviderTurnState) -> bool {
    state.decisions.gm_boundary_decision
}

pub fn round_needs_player_intent_resolution(state: &ProviderTurnState) -> bool {
    state.obligations.player_intent_resolution_required
}

pub fn opening_needs_campaign_file_update(state: &ProviderTurnState) -> bool {
    state.locals.opening_request && !state.progress.campaign_file_commit_in_exchange
}

pub fn committed_work_needs_campaign_file_disposition(state: &ProviderTurnState) -> bool {
    state.progress.any_commit_in_exchange
        && !state.progress.campaign_file_disposition_in_exchange
        && state.locals.campaign_file_disposition_supported
        && !state.obligations.campaign_file_narration_pending
}

pub fn saved_gm_boundary_should_be_read(state: &ProviderTurnState) -> bool {
    state.locals.decision_boundary.is_none()
        && !state.progress.any_commit_in_exchange
        && !state.locals.participant_ooc_only
}

pub fn engine_transition_needs_review(state: &ProviderTurnState) -> bool {
    state.obligations.engine_transition_review_pending
}

pub fn campaign_file_requires_atomic_completion(
    state: &ProviderTurnState,
    provider_input: &SessionProviderInput,
) -> bool {
    provider_input.session.role() == WriterRole::Dm
        && state.locals.campaign_file_disposition_supported
        && !state.progress.campaign_file_disposition_in_exchange
        && !state.obligations.campaign_file_narration_pending
}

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

/// Whether a response block answers the player out of character.
pub fn is_ooc(block: &JsonMap) -> bool {
    block.get("kind").and_then(Json::as_str) == Some("ooc")
}

/// The player wrote out of character, and nothing shown in this turn has answered it.
pub fn ooc_answer_is_owed(state: &ProviderTurnState) -> bool {
    state.locals.ooc_ack_required && !state.locals.ooc_answer_shown
}

/// The words a Campaign File disposition gives the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Words {
    None,
    Scene,
    SceneWithAnswer,
    /// Only an out-of-character answer.
    Answer,
}

impl Words {
    /// The words of a disposition's selected blocks. Words that can't be read count as a scene.
    fn of(supplied: bool, blocks: Option<&[JsonMap]>) -> Self {
        let Some(blocks) = blocks.filter(|blocks| !blocks.is_empty()) else {
            return if supplied { Self::Scene } else { Self::None };
        };
        match blocks.iter().filter(|block| is_ooc(block)).count() {
            0 => Self::Scene,
            answers if answers == blocks.len() => Self::Answer,
            _ => Self::SceneWithAnswer,
        }
    }
}

/// What a disposition's words come to. There is one answer for each case, so a reply is never told
/// both to give words and not to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordsCheck {
    Accepted,
    /// The response answers nothing the player wrote out of character: it is refused until it does.
    AnswerMissing,
    /// The player has read the closing scene: nothing replaces it, and what may follow it isn't this.
    SceneShown,
}

/// Before the closing scene is shown, the response has to answer the player's out-of-character
/// message. After it, the disposition may always come without words; words are taken only when
/// something is left to say: a passage about a change the rules refused, or an answer still owed.
pub fn words_check(
    closing_shown: bool,
    refusal: ShownRefusal,
    answer_owed: bool,
    words: Words,
) -> WordsCheck {
    let answers = matches!(words, Words::Answer | Words::SceneWithAnswer);
    if !closing_shown {
        return if answer_owed && !answers { WordsCheck::AnswerMissing } else { WordsCheck::Accepted };
    }
    let may_follow = match words {
        Words::None => true,
        Words::Answer if answer_owed => true,
        _ => refusal == ShownRefusal::Untold,
    };
    if may_follow {
        WordsCheck::Accepted
    } else {
        WordsCheck::SceneShown
    }
}

/// [`words_check`] of the disposition the turn is carrying out.
pub fn disposition_words_check(state: &ProviderTurnState) -> WordsCheck {
    let locals = &state.locals;
    // After the closing scene only the call's own words count: a draft held before it was shown.
    let words = if locals.closing_words_shown && !locals.revised_narration_supplied {
        Words::None
    } else {
        Words::of(locals.revised_narration_supplied, locals.selected_raw_blocks.as_deref())
    };
    words_check(locals.closing_words_shown, locals.shown_refusal, ooc_answer_is_owed(state), words)
}

pub fn settled_disposition_still_owes_ooc_acknowledgement(state: &ProviderTurnState) -> bool {
    state.locals.ooc_ack_required
        && state.progress.campaign_file_disposition_in_exchange
        && !state
            .locals
            .buffered_response_blocks
            .as_ref()
            .is_some_and(|blocks| blocks.iter().any(|block| block.get("kind") == Some(&Json::from("ooc"))))
}

pub fn held_disposition_must_be_retried(state: &ProviderTurnState) -> bool {
    state.obligations.force_campaign_file_update
        && (state.locals.buffered_narration.is_some() || state.locals.buffered_raw_response_blocks.is_some())
}

/// `narrate` changes no state: it shows the beat's speech, so it is offered at every step and runs
/// beside the one state-changing call of its catalog snapshot.
pub fn is_narrate(tool: &ModelMechanicsTool) -> bool {
    tool.category == "narrative_state" && tool.capability == NARRATE_CAPABILITY
}

pub fn tool_call_needs_fresh_catalog(state: &ProviderTurnState, position: i64) -> bool {
    position > 0
        && state.progress.state_changing_call_submitted
        && state
            .locals
            .catalog_tool
            .as_ref()
            .is_some_and(|tool| tool.category != "reference" && !is_narrate(tool))
}

pub fn exchange_has_committed_work(state: &ProviderTurnState) -> bool {
    state.progress.any_commit_in_exchange
}

pub fn round_allows_history_tool(state: &ProviderTurnState) -> bool {
    !(state.obligations.force_campaign_file_update || state.obligations.campaign_file_narration_pending)
}

pub fn player_intent_remains_pending(state: &ProviderTurnState) -> bool {
    state.obligations.player_intent_pending
}

/// The round is the response's closing one: the GM's decisions are done, and what remains is the
/// scene and its Campaign File update.
pub fn round_closes_the_response(state: &ProviderTurnState) -> bool {
    player_boundary_prose_can_end_turn(state)
        || campaign_file_must_be_settled(state)
        || campaign_file_needs_narration(state)
}

/// The closing scene is shown and the Campaign File disposition has settled with no words of its
/// own, so the response is complete: nothing more is shown.
pub fn shown_closing_completes_the_turn(state: &ProviderTurnState) -> bool {
    state.locals.closing_words_shown
        && state.progress.campaign_file_disposition_in_exchange
        && !state.obligations.force_campaign_file_update
        && !state.obligations.campaign_file_narration_pending
        && !state.obligations.buffered_narration_needs_disposition
        && !state.obligations.pending_failed_tool_call
        && state.locals.buffered_narration.is_none()
        && state.locals.buffered_raw_response_blocks.is_none()
}

pub fn committed_tool_resolves_player_boundary(state: &ProviderTurnState) -> bool {
    state.locals.behavior == Some(ModelToolBehavior::ResolvesPlayerIntent)
        && state.decisions.player_boundary_narration
}

pub fn round_is_at_player_boundary(state: &ProviderTurnState) -> bool {
    state.decisions.player_boundary_narration
}

pub fn provisional_tool_prose_needs_review(state: &ProviderTurnState) -> bool {
    state.obligations.provisional_tool_prose_pending
}

#[cfg(test)]
mod tests {
    use super::{words_check, ShownRefusal, Words, WordsCheck};
    use crate::provider_turn::round::ResponseArgument;

    /// No reply is left with every disposition refused, what each refusal asks for is accepted, and
    /// the update's schema offers words exactly when some are accepted.
    #[test]
    fn a_disposition_is_never_refused_both_with_and_without_words() {
        let all = [Words::None, Words::Scene, Words::SceneWithAnswer, Words::Answer];
        for closing_shown in [false, true] {
            for refusal in [ShownRefusal::None, ShownRefusal::Untold, ShownRefusal::Told] {
                for answer_owed in [false, true] {
                    let case = format!("shown {closing_shown}, {refusal:?}, owed {answer_owed}");
                    let check = |words| words_check(closing_shown, refusal, answer_owed, words);
                    let accepted = |words| check(words) == WordsCheck::Accepted;
                    for words in all {
                        match check(words) {
                            WordsCheck::Accepted => {}
                            WordsCheck::AnswerMissing => {
                                assert!(!closing_shown && answer_owed, "{case}: {words:?}");
                                assert!(
                                    accepted(Words::Answer) && accepted(Words::SceneWithAnswer),
                                    "{case}"
                                );
                            }
                            WordsCheck::SceneShown => assert!(accepted(Words::None), "{case}: {words:?}"),
                        }
                    }
                    assert!(all.into_iter().any(accepted), "{case}: nothing is accepted");
                    let offered = ResponseArgument::after_the_scene(refusal, answer_owed);
                    if closing_shown {
                        assert!(accepted(Words::None), "{case}: the scene is told, so words are optional");
                        assert_eq!(offered == ResponseArgument::FollowOn, accepted(Words::Scene), "{case}");
                        assert_eq!(offered == ResponseArgument::Withheld, !accepted(Words::Answer), "{case}");
                    }
                }
            }
        }
    }
}
