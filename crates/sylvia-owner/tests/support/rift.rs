//! A campaign with a ruleset, started through the player's commands, for the tests that look at one.

use serde_json::json;
use sylvia_app::authority::guided::{
    advance_guided_campaign_draft, create_guided_campaign_draft, AdvanceAnswer,
};
use sylvia_owner::dispatch::{dispatch, DispatchContext};
use sylvia_owner::method::Method;

pub const SETTING_ID: &str = "pneuma.severed-lands";

/// A new guided campaign from the shipped Rift Plan with `hero`, a starter or a Character File, and no
/// companions.
pub async fn start_guided_rift(context: &DispatchContext, hero: &str) -> String {
    let draft = create_guided_campaign_draft(
        &context.store,
        "portraits-draft",
        "Portraits Rift",
        "session-portraits-rift",
        "standin",
        "standin/standin-narrator",
    )
    .await
    .unwrap_or_else(|error| panic!("the guided draft: {error:?}"));
    let answers = [
        ("ruleset", "D&D 5e SRD 5.2.1", json!({"candidate_id": "sylvia.srd-lite.bg3"})),
        ("setting", "Severed Lands", json!({"setting_id": SETTING_ID})),
        ("plan", "The Rift Awakening", json!({"plan_id": "the-rift-awakening"})),
        ("name", "Rift", json!({"display_name": "Portraits Rift"})),
        ("participants", "The adventurer", json!({"archetype_id": hero, "companion_ids": []})),
        ("boundaries_preferences", "None", json!({"boundaries": "", "preferences": ""})),
        ("specific_requests", "No additional requests", json!({"requests": []})),
    ];
    let mut revision = 0;
    for (ordinal, (step, visible, answer)) in answers.iter().enumerate() {
        revision = advance_guided_campaign_draft(
            &context.store,
            &context.bundled,
            &AdvanceAnswer {
                operation_id: &format!("portraits-answer-{ordinal}"),
                campaign_id: &draft.campaign_id,
                builder_session_id: &draft.builder_session_id,
                expected_construction_revision: revision,
                current_step: step,
                visible_answer: visible,
                answer,
            },
        )
        .await
        .unwrap_or_else(|error| panic!("the guided {step} answer: {error:?}"))
        .construction_revision;
    }
    let start = json!({"operation_id": "portraits-start", "campaign_id": draft.campaign_id,
               "builder_session_id": draft.builder_session_id, "display_name": "Portraits Rift",
               "candidate_id": "sylvia.srd-lite.bg3", "setting_id": SETTING_ID,
               "plan_id": "the-rift-awakening", "player_character_id": hero,
               "companion_ids": []});
    dispatch(context, Method::parse("start_guided_campaign").unwrap(), start.as_object().unwrap())
        .await
        .unwrap_or_else(|error| panic!("the guided start: {error:?}"));
    draft.campaign_id
}
