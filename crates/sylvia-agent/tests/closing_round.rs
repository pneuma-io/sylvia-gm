//! The activity line's closing mark: which round is the response's closing one, and how the
//! attempt's progress carries the mark to the player's activity line.

use serde_json::Value as J;
use std::sync::{Arc, Mutex};
use sylvia_agent::activity::{AttemptProgress, Clock};
use sylvia_agent::provider_turn::decisions::round_closes_the_response;
use sylvia_agent::provider_turn::state::ProviderTurnState;

fn fake_clock() -> (Arc<Mutex<f64>>, Clock) {
    let now = Arc::new(Mutex::new(100.0));
    let reader = Arc::clone(&now);
    (now, Arc::new(move || *reader.lock().unwrap()))
}

/// Control is back with the player after committed work, nothing declared is left to resolve,
/// and the Campaign File update can settle the turn.
fn back_with_the_player() -> ProviderTurnState {
    let mut state = ProviderTurnState::default();
    state.decisions.player_boundary_narration = true;
    state.progress.any_commit_in_exchange = true;
    state.locals.campaign_file_disposition_supported = true;
    state
}

#[test]
fn the_round_after_the_gm_decisions_is_the_closing_one() {
    assert!(round_closes_the_response(&back_with_the_player()));

    let mut settle = ProviderTurnState::default();
    settle.obligations.force_campaign_file_update = true;
    assert!(round_closes_the_response(&settle), "a round that must settle the Campaign File");

    let mut narrate = ProviderTurnState::default();
    narrate.obligations.campaign_file_narration_pending = true;
    assert!(round_closes_the_response(&narrate), "a round that writes the held narration");
}

#[test]
fn a_round_with_decisions_still_to_make_is_not_the_closing_one() {
    assert!(!round_closes_the_response(&ProviderTurnState::default()));

    let mut gm = back_with_the_player();
    gm.decisions.player_boundary_narration = false;
    gm.decisions.gm_boundary_decision = true;
    assert!(!round_closes_the_response(&gm), "a GM-side actor still decides");

    let mut intent = back_with_the_player();
    intent.obligations.player_intent_resolution_required = true;
    assert!(!round_closes_the_response(&intent), "the player's declared action is unresolved");

    let mut review = back_with_the_player();
    review.obligations.engine_transition_review_pending = true;
    assert!(!round_closes_the_response(&review), "an engine transition awaits review");

    let mut refused = back_with_the_player();
    refused.obligations.pending_failed_tool_call = true;
    assert!(!round_closes_the_response(&refused), "a refused call awaits correction");

    let mut nothing_done = back_with_the_player();
    nothing_done.progress.any_commit_in_exchange = false;
    assert!(!round_closes_the_response(&nothing_done), "nothing was carried out yet");
}

#[test]
fn the_activity_snapshot_carries_the_closing_mark_while_it_is_set() {
    let (now, clock) = fake_clock();
    let progress = AttemptProgress::new(clock);
    progress.update("provider", None).unwrap();
    assert_eq!(progress.snapshot().get("closing"), None, "no mark before the closing round");

    *now.lock().unwrap() += 2.0;
    let revision = progress.snapshot()["revision"].clone();
    progress.set_closing(true);
    let marked = progress.snapshot();
    assert_eq!(marked.get("closing"), Some(&J::Bool(true)));
    assert_eq!(marked["quiet_ms"], 0, "setting the mark is activity");
    assert_eq!(marked["revision"], revision.as_i64().unwrap() + 1);

    progress.set_closing(true);
    assert_eq!(progress.snapshot()["revision"], marked["revision"], "setting it again changes nothing");

    progress.update("tool", Some("update_campaign_file")).unwrap();
    assert_eq!(progress.snapshot().get("closing"), Some(&J::Bool(true)), "the mark outlives a phase change");

    progress.set_closing(false);
    assert_eq!(progress.snapshot().get("closing"), None);

    progress.set_closing(true);
    let finished = progress.finish("completed").unwrap();
    progress.set_closing(false);
    assert_eq!(
        progress.snapshot()["revision"],
        finished["revision"],
        "a finished attempt keeps its last state"
    );
}
