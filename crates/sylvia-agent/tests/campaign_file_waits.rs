//! The Campaign File disposition waits at the player's decision: a response that has reached it
//! with committed work and nothing else owed ends with its closing scene, and a later response's
//! disposition records what was shown. Each case below is one that still writes now.

use sylvia_agent::provider_turn::decisions::{
    campaign_file_can_wait, round_closes_the_response, UNSETTLED_WORDS_LIMIT,
};
use sylvia_agent::provider_turn::state::{PresentedPoint, ProviderTurnState};

/// A fight's turn has come round to the player after committed work, in a response shown in beats.
fn at_the_players_turn() -> ProviderTurnState {
    let mut state = ProviderTurnState::default();
    state.decisions.player_boundary_narration = true;
    state.progress.any_commit_in_exchange = true;
    state.locals.campaign_file_disposition_supported = true;
    state.locals.presented = Some(PresentedPoint { sequence: 1, actor: Some("neri".into()) });
    assert!(round_closes_the_response(&state));
    state
}

#[test]
fn the_disposition_waits_at_the_players_turn() {
    assert!(campaign_file_can_wait(&at_the_players_turn()));
}

#[test]
fn it_is_made_now_away_from_the_players_decision() {
    let mut gm = at_the_players_turn();
    gm.decisions.player_boundary_narration = false;
    gm.decisions.gm_boundary_decision = true;
    assert!(!campaign_file_can_wait(&gm), "a GM-controlled actor is still deciding");

    let mut outside = at_the_players_turn();
    outside.decisions.player_boundary_narration = false;
    assert!(!campaign_file_can_wait(&outside), "no decision boundary: outside a fight");
}

#[test]
fn it_is_made_now_when_nothing_was_committed_or_it_is_made_already() {
    let mut nothing = at_the_players_turn();
    nothing.progress.any_commit_in_exchange = false;
    assert!(!campaign_file_can_wait(&nothing));

    let mut made = at_the_players_turn();
    made.progress.campaign_file_disposition_in_exchange = true;
    assert!(!campaign_file_can_wait(&made));
}

#[test]
fn it_is_made_now_when_something_else_is_owed() {
    type Owe = fn(&mut ProviderTurnState);
    let owed: [(&str, Owe); 8] = [
        ("player intent", |state| state.obligations.player_intent_resolution_required = true),
        ("a transition to review", |state| state.obligations.engine_transition_review_pending = true),
        ("a refused call", |state| state.obligations.pending_failed_tool_call = true),
        ("a forced update", |state| state.obligations.force_campaign_file_update = true),
        ("held words", |state| state.locals.buffered_narration = Some("The wolf growls.".into())),
        ("a held disposition", |state| state.obligations.buffered_narration_needs_disposition = true),
        ("an out-of-character note", |state| state.locals.ooc_ack_required = true),
        ("the campaign's opening", |state| state.locals.opening_request = true),
    ];
    for (what, owe) in owed {
        let mut state = at_the_players_turn();
        owe(&mut state);
        assert!(!campaign_file_can_wait(&state), "{what}");
    }
}

#[test]
fn it_is_made_now_in_a_response_not_shown_in_beats() {
    let mut retry = at_the_players_turn();
    retry.locals.presented = None;
    assert!(!campaign_file_can_wait(&retry));
}

#[test]
fn it_is_made_now_once_the_words_waiting_reach_the_limit() {
    let mut under = at_the_players_turn();
    under.locals.unsettled_characters = UNSETTLED_WORDS_LIMIT - 1;
    assert!(campaign_file_can_wait(&under));

    let mut at = at_the_players_turn();
    at.locals.unsettled_characters = UNSETTLED_WORDS_LIMIT;
    assert!(!campaign_file_can_wait(&at));
}
