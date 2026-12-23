//! The closing scene shown first: once the GM's decisions are done, `narrate` words on their own
//! are the closing scene, shown at once, and the Campaign File update that follows records only the
//! file's changes. Three rules hold: the update can't revise what was shown, the turn stays open
//! (so a queued message waits) until a refused update is corrected, and a stop during the update
//! leaves the shown scene standing. When the rules refuse a change the shown scene tells, the update
//! may add a passage after it.

use serde_json::{json, Value as J};
use sylvia_agent::provider_session::tools::{provider_tools, CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT};
use sylvia_agent::provider_turn::decisions::{
    round_closes_the_response, shown_closing_completes_the_turn, tool_round_can_release_narration,
};
use sylvia_agent::provider_turn::round::{require_checked_campaign_file_narration, ResponseArgument};
use sylvia_agent::provider_turn::state::{ProviderTurnState, ShownRefusal};
use sylvia_agent::provider_turn::tool_checks::{
    record_unchanged_campaign_file, record_updated_campaign_file,
};
use sylvia_agent::stateless_mcp::ModelMechanicsTool;
use sylvia_base::JsonMap;

/// The decision is back with the player after committed work, and the GM has shown its closing
/// scene in a `narrate` call on its own.
fn closing_scene_shown() -> ProviderTurnState {
    let mut state = ProviderTurnState::default();
    state.decisions.player_boundary_narration = true;
    state.progress.any_commit_in_exchange = true;
    state.locals.campaign_file_disposition_supported = true;
    assert!(round_closes_the_response(&state));
    state.locals.closing_words_shown = true;
    state.locals.assembly.call_id = "call-campaign-file".into();
    state
}

/// The Campaign File update as the model is offered it in `state`.
fn offered_update(state: &ProviderTurnState) -> JsonMap {
    let schema = json!({"type": "object", "properties": {"memories": {"type": "array"}}, "additionalProperties": false});
    let J::Object(schema) = schema else { unreachable!("an object literal") };
    let mut tool = ModelMechanicsTool::new(
        "sylvia.application",
        "1",
        "0".repeat(64),
        "update_campaign_file",
        "narrative_state.update_campaign_file",
        schema,
    );
    tool.category = "narrative_state".into();
    let (mut tools, aliases) = provider_tools(&[tool]).unwrap();
    require_checked_campaign_file_narration(&mut tools, &aliases, ResponseArgument::of(state));
    tools[0]["function"]["parameters"].as_object().unwrap().clone()
}

fn required(parameters: &JsonMap) -> Vec<String> {
    parameters
        .get("required")
        .and_then(J::as_array)
        .map(|names| names.iter().filter_map(J::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}

#[test]
fn the_update_after_the_shown_closing_scene_cannot_revise_it() {
    let before = offered_update(&ProviderTurnState::default());
    assert!(before["properties"].get(CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT).is_some());
    assert!(required(&before).contains(&CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT.to_owned()));

    let after = offered_update(&closing_scene_shown());
    assert!(
        after["properties"].get(CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT).is_none(),
        "the narration argument is not offered once the scene is shown"
    );
    assert!(!required(&after).contains(&CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT.to_owned()));
    assert_eq!(after["additionalProperties"], json!(false), "an unoffered argument is refused by the schema");
    assert!(after["properties"].get("memories").is_some(), "the file's own changes are still offered");

    // Held prose (no scene shown) keeps the argument, optional, as before.
    let mut holding = ProviderTurnState::default();
    holding.locals.buffered_narration = Some("The fire settles to embers.".into());
    let held = offered_update(&holding);
    assert!(held["properties"].get(CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT).is_some());
    assert!(!required(&held).contains(&CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT.to_owned()));
}

#[test]
fn after_a_rules_refusal_the_update_can_add_a_passage_to_the_shown_scene() {
    let mut state = closing_scene_shown();
    state.locals.shown_refusal = ShownRefusal::Untold;
    let offered = offered_update(&state);
    let argument = &offered["properties"][CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT];
    assert!(argument["description"].as_str().unwrap().contains("without repeating or retelling it"));
    assert!(!required(&offered).contains(&CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT.to_owned()));

    // Once the player has read that passage, nothing is left to add.
    state.locals.shown_refusal = ShownRefusal::Told;
    assert!(offered_update(&state)["properties"].get(CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT).is_none());
}

#[test]
fn a_settled_update_after_the_shown_closing_scene_ends_the_turn_with_no_more_words() {
    type Record = fn(&mut ProviderTurnState) -> sylvia_base::CodedResult<()>;
    for record in [record_updated_campaign_file as Record, record_unchanged_campaign_file] {
        let mut state = closing_scene_shown();
        state.obligations.force_campaign_file_update = true;
        assert!(!shown_closing_completes_the_turn(&state), "not before the disposition");
        record(&mut state).unwrap();
        assert!(!state.obligations.campaign_file_narration_pending, "nothing more is owed");
        assert!(shown_closing_completes_the_turn(&state));
        assert!(!tool_round_can_release_narration(&state), "no second release of words");
        let result = &state.locals.local_tool_results["call-campaign-file"];
        assert!(result["instruction"]
            .as_str()
            .unwrap()
            .contains("The closing scene you showed with narrate"));
    }

    // Without a shown closing scene the response is still owed, as before.
    let mut owed = closing_scene_shown();
    owed.locals.closing_words_shown = false;
    record_updated_campaign_file(&mut owed).unwrap();
    assert!(owed.obligations.campaign_file_narration_pending);
    assert!(!shown_closing_completes_the_turn(&owed));
}

#[test]
fn a_refused_update_keeps_the_turn_open_until_it_is_corrected() {
    let mut state = closing_scene_shown();
    state.obligations.force_campaign_file_update = true;
    // The update was refused: the round goes to its correction, and the turn (with any message the
    // player queued behind it) waits.
    state.obligations.pending_failed_tool_call = true;
    state.locals.local_tool_failures.insert("call-campaign-file".into());
    assert!(!shown_closing_completes_the_turn(&state));
    // The corrected update settles, and only then does the turn end.
    state.obligations.pending_failed_tool_call = false;
    record_updated_campaign_file(&mut state).unwrap();
    assert!(shown_closing_completes_the_turn(&state));
}

#[test]
fn words_held_for_the_close_are_still_released_after_the_shown_scene() {
    let mut state = closing_scene_shown();
    // Prose the GM wrote after the scene is held for the disposition and shown after it, as any
    // held words are; it adds to the story and never replaces what was shown.
    state.locals.buffered_narration = Some("The fire settles to embers.".into());
    state.obligations.buffered_narration_needs_disposition = true;
    state.obligations.force_campaign_file_update = true;
    record_unchanged_campaign_file(&mut state).unwrap();
    assert!(!shown_closing_completes_the_turn(&state), "the held words are still to be shown");
}

#[test]
fn a_stop_before_the_update_settles_leaves_the_shown_scene_and_owes_the_disposition() {
    let mut state = closing_scene_shown();
    state.obligations.force_campaign_file_update = true;
    // Stopped before the update settled: no disposition in this exchange, so the turn is not
    // complete and the next exchange's disposition records what this one did not. The scene the
    // player read was emitted as it was shown, so it stays in the story.
    assert!(!state.progress.campaign_file_disposition_in_exchange);
    assert!(!shown_closing_completes_the_turn(&state));
    assert!(state.locals.closing_words_shown, "the shown scene is not withdrawn");
}
