//! What a round that ends in prose does with it.
//!
//! - **Corrections:** an empty completion recorded (`record_empty_completion`); a repeated
//!   response, a missing required tool call, private deliberation or a missing Campaign File
//!   update discarded, with the control that corrects it (`retry_*`).
//! - **Held prose:** prose held while a Ruleset decision or the player's declared action is
//!   still open (`preserve_*_narration`), or until the Campaign File disposition
//!   (`retain_campaign_file_narration`).
//! - **The response:** the final narration recorded and spoken (`record_held_narration`,
//!   `record_final_narration`).
//!
//! The control texts are data in `narration_texts.json`, their counts filled here.

use super::mistakes::CORRECTIONS;
use super::state::ProviderTurnState;
use super::{TurnEvents, TurnResult};
use crate::json_map::object;
use crate::provider_session::campaign_file::domain_error;
use crate::provider_session::tagged::Tagged;
use crate::session_loop::{ProviderEvent, SessionProviderInput};
use serde_json::{json, Value as Json};
use std::sync::OnceLock;
use sylvia_base::{CodedResult, JsonMap};
use sylvia_domain::authority::response_blocks_text;
use sylvia_domain::session::{ContentKind, RECORDS_SAVED_ID, RECORDS_UNSAVED_ID};

fn texts() -> &'static Json {
    static TEXTS: OnceLock<Json> = OnceLock::new();
    TEXTS.get_or_init(|| {
        serde_json::from_str(include_str!("narration_texts.json")).expect("exported texts are JSON")
    })
}

/// One control text, its `{field}` placeholders filled.
fn control_text(key: &str, values: &[(&str, i64)]) -> String {
    let mut text = texts()[key].as_str().expect("an exported control").to_owned();
    for (expression, value) in values {
        text = text.replace(&format!("{{{expression}}}"), &value.to_string());
    }
    debug_assert!(!text.contains('{'), "every field of {key} is filled");
    text
}

fn system(text: String) -> JsonMap {
    object(vec![("role", json!("system")), ("content", json!(text))])
}

/// One private assistant draft.
fn assistant_draft(narration: &str) -> JsonMap {
    object(vec![("role", json!("assistant")), ("content", json!(narration))])
}

/// An evidence payload's opening.
fn with_context(state: &ProviderTurnState, kind: &str) -> CodedResult<JsonMap> {
    let mut payload = object(vec![("kind", json!(kind))]);
    for (key, value) in &state.locals.context_fields {
        payload.insert(key.clone(), value.clone());
    }
    Ok(payload)
}

/// The turn, inference and basis fields most payloads carry.
fn identity(payload: &mut JsonMap, state: &ProviderTurnState, turn_id: &str) -> CodedResult<()> {
    payload.insert("turn_id".into(), json!(turn_id));
    payload.insert("inference_id".into(), json!(state.locals.inference_id.clone()));
    payload.insert("basis_message_id".into(), json!(state.locals.basis_message_id.clone()));
    Ok(())
}

async fn evidence(events: &mut dyn TurnEvents, message_id: String, payload: JsonMap) -> TurnResult<()> {
    events.emit(ProviderEvent::Evidence { message_id, payload }).await
}

pub async fn record_empty_completion(
    state: &mut ProviderTurnState,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    // `state.round_finish_reason or "..."`: an empty reason falls back too.
    let finish_reason = state
        .locals
        .round_finish_reason
        .clone()
        .filter(|reason| !reason.is_empty())
        .unwrap_or_else(|| "stream_ended_without_finish_reason".into());
    state.locals.finish_reason = finish_reason.clone();
    let next_correction = state.mistakes.in_a_row() + 1;
    let inference_id = state.locals.inference_id.clone();
    let mut payload = object(vec![("kind", json!("provider_empty_completion"))]);
    identity(&mut payload, state, turn_id)?;
    payload.insert("finish_reason".into(), json!(finish_reason));
    payload.insert("tool_call_required".into(), json!(state.locals.provider_tool_call_required));
    payload.insert("correction_attempt".into(), json!(next_correction));
    payload.insert("max_corrections".into(), json!(CORRECTIONS));
    evidence(events, format!("{inference_id}-empty-completion"), payload).await
}

/// End a reply the player has read to its closing scene, when its records were refused to the
/// limit. The story and the player's turn go on. The player's page names what wasn't saved until a
/// later reply records it ([`record_unsaved_replies`]), and that reply is told the shown scene again
/// ([`super::beats::begin`]).
pub async fn end_told_reply(
    state: &mut ProviderTurnState,
    mistake: Option<&str>,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let mut payload = object(vec![("kind", json!(ContentKind::ReplyRecordsUnsaved.as_str()))]);
    identity(&mut payload, state, turn_id)?;
    payload.insert("mistake".into(), json!(mistake));
    payload.insert("unsaved".into(), json!(state.locals.unsaved));
    let inference_id = state.locals.inference_id.clone();
    evidence(events, format!("{RECORDS_UNSAVED_ID}{inference_id}"), payload).await
}

/// This reply's disposition succeeded, so it has recorded what earlier replies left unsaved.
pub async fn record_unsaved_replies(
    state: &mut ProviderTurnState,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    for reply in std::mem::take(&mut state.locals.unsaved_replies) {
        let mut payload = object(vec![("kind", json!(ContentKind::ReplyRecordsSaved.as_str()))]);
        identity(&mut payload, state, turn_id)?;
        evidence(events, format!("{RECORDS_SAVED_ID}{reply}"), payload).await?;
    }
    Ok(())
}

pub async fn retry_repeated_response(
    state: &mut ProviderTurnState,
    used: i64,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let maximum = CORRECTIONS;
    let narration = state.locals.narration.clone();
    let inference_id = state.locals.inference_id.clone();
    let mut payload = object(vec![("kind", json!("provider_repeated_player_facing_response"))]);
    identity(&mut payload, state, turn_id)?;
    payload.insert("response_sha256".into(), json!(sylvia_base::hash::sha256_hex(narration.as_bytes())));
    payload.insert("response_characters".into(), json!(narration.chars().count()));
    payload.insert("correction_attempt".into(), json!(used));
    payload.insert("max_corrections".into(), json!(maximum));
    evidence(events, format!("{inference_id}-repeated-response-{used}"), payload).await?;
    state
        .locals
        .messages
        .push(Tagged::plain(object(vec![("role", json!("assistant")), ("content", json!(narration))])));
    let text = control_text("repeated_response", &[("attempt", used), ("corrections", maximum)]);
    state.locals.current_application_controls.push(system(text));
    Ok(())
}

/// The `provider_forced_tool_call_missing` evidence, after counting the correction.
async fn forced_tool_call_missing(
    state: &mut ProviderTurnState,
    used: i64,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<(i64, i64)> {
    let maximum = CORRECTIONS;
    let inference_id = state.locals.inference_id.clone();
    let mut payload = object(vec![("kind", json!("provider_forced_tool_call_missing"))]);
    identity(&mut payload, state, turn_id)?;
    payload.insert("correction_attempt".into(), json!(used));
    payload.insert("max_corrections".into(), json!(maximum));
    evidence(events, format!("{inference_id}-forced-tool-call-missing"), payload).await?;
    Ok((used, maximum))
}

pub async fn retry_missing_tool_call(
    state: &mut ProviderTurnState,
    attempt: i64,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let (used, maximum) = forced_tool_call_missing(state, attempt, turn_id, events).await?;
    let text = control_text("required_tool_call", &[("attempt", used), ("corrections", maximum)]);
    state.locals.required_tool_call_correction_message = Some(system(text));
    Ok(())
}

/// No events.
pub fn retry_private_deliberation(state: &mut ProviderTurnState, used: i64) -> CodedResult<()> {
    let narration = state.locals.narration.clone();
    state
        .locals
        .messages
        .push(Tagged::plain(object(vec![("role", json!("assistant")), ("content", json!(narration))])));
    let text = control_text("private_deliberation", &[("attempt", used), ("corrections", CORRECTIONS)]);
    state.locals.private_deliberation_correction_message = Some(system(text));
    Ok(())
}

/// The final response's reference, then the narration spoken.
pub async fn record_final_narration(
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let inference_id = state.locals.inference_id.clone();
    let mut payload = with_context(state, "provider_final_response_reference")?;
    payload.insert("response_id".into(), json!(inference_id));
    payload.insert("basis_message_id".into(), json!(state.locals.basis_message_id.clone()));
    payload.insert(
        "requirement".into(),
        json!({
            "provider_id": input.session.fields().provider_id,
            "model_id": input.session.fields().model_id,
            "reasoning_required": !state.locals.assistant_reasoning.is_empty(),
            "chat_completion_required": state.locals.native_chat_metadata.is_some(),
        }),
    );
    evidence(events, format!("{inference_id}-final-response-reference"), payload).await?;
    let text = state.locals.narration.clone();
    if state.locals.answering_ooc {
        return show_ooc_answer(vec![object(vec![("kind", json!("ooc")), ("text", json!(text))])], events)
            .await;
    }
    events.emit(ProviderEvent::Talk { text, response_blocks: None, response_id: None }).await
}

/// Show an answer to the player's out-of-character message: `blocks` are all OOC blocks.
pub async fn show_ooc_answer(blocks: Vec<JsonMap>, events: &mut dyn TurnEvents) -> TurnResult<()> {
    let text = response_blocks_text(&Json::from(blocks.clone())).map_err(domain_error)?;
    events.emit(ProviderEvent::Talk { text, response_blocks: Some(blocks), response_id: None }).await
}

/// The same as [`record_final_narration`].
pub async fn record_held_narration(
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    record_final_narration(state, input, events).await
}

pub async fn retry_missing_campaign_file_update(
    state: &mut ProviderTurnState,
    attempt: i64,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let (used, maximum) = forced_tool_call_missing(state, attempt, turn_id, events).await?;
    let held =
        state.locals.buffered_narration.is_some() || state.locals.buffered_raw_response_blocks.is_some();
    let opening = texts()[if held { "campaign_file_held" } else { "campaign_file_rejected" }]
        .as_str()
        .expect("an exported control");
    let count = control_text("campaign_file_count", &[("attempt", used), ("corrections", maximum)]);
    state.locals.current_application_controls.push(system(format!("{opening}{count}")));
    Ok(())
}

/// The held draft added to the exchange, then its evidence of `kind`.
async fn held_draft(
    state: &mut ProviderTurnState,
    turn_id: &str,
    events: &mut dyn TurnEvents,
    kind: &str,
    suffix: &str,
) -> TurnResult<()> {
    let draft = assistant_draft(&state.locals.narration);
    state.locals.messages.push(Tagged::plain(draft.clone()));
    let inference_id = state.locals.inference_id.clone();
    let mut payload = with_context(state, kind)?;
    identity(&mut payload, state, turn_id)?;
    payload.insert("assistant".into(), Json::Object(draft));
    evidence(events, format!("{inference_id}-{suffix}"), payload).await
}

/// Prose held while a GM-controlled Ruleset decision is still active.
pub async fn preserve_boundary_narration(
    state: &mut ProviderTurnState,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    held_draft(state, turn_id, events, "provider_gm_boundary_draft", "gm-boundary-draft").await?;
    let text = control_text("ruleset_decision_active", &[]);
    state.locals.current_application_controls.push(system(text));
    Ok(())
}

/// Prose held while the player's declared action is still unresolved.
pub async fn preserve_player_intent_narration(
    state: &mut ProviderTurnState,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    held_draft(state, turn_id, events, "provider_player_intent_pending_draft", "player-intent-pending-draft")
        .await?;
    let text = control_text("player_intent_pending", &[]);
    state.locals.current_application_controls.push(system(text));
    Ok(())
}

/// Prose held until the Campaign File disposition.
pub async fn retain_campaign_file_narration(
    state: &mut ProviderTurnState,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let narration = state.locals.narration.clone();
    state.locals.buffered_narration = Some(narration);
    state.locals.buffered_response_blocks = None;
    state.locals.buffered_raw_response_blocks = None;
    state.obligations.buffered_narration_needs_disposition = true;
    state.progress.campaign_file_disposition_in_exchange = false;
    state.obligations.force_campaign_file_update = true;
    held_draft(state, turn_id, events, "provider_held_narration", "held-narration").await
}
