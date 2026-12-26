//! Host commands: a session's turns, streams, Stop, Retry and reconnect, and its display reads.

use crate::owner_bridge::owner_call_async;
use serde_json::{json, Value};
use tauri::WebviewWindow;

#[tauri::command]
pub async fn display_snapshot(
    window: WebviewWindow,
    campaign_id: String,
    load_id: Option<String>,
) -> Result<Value, String> {
    owner_call_async(window, "display_snapshot", json!({"campaign_id": campaign_id, "load_id": load_id}))
        .await
}

#[tauri::command]
pub async fn snapshot(window: WebviewWindow, campaign_id: String) -> Result<Value, String> {
    owner_call_async(window.clone(), "snapshot", json!({"campaign_id": campaign_id})).await
}

#[tauri::command]
pub async fn player_projection_page(
    window: WebviewWindow,
    campaign_id: String,
    after_sequence: Option<u64>,
    load_id: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "player_projection_page",
        json!({"campaign_id": campaign_id, "after_sequence": after_sequence, "load_id": load_id}),
    )
    .await
}

/// The projection after a page's newest event, with its kept cards' buttons.
#[tauri::command]
pub async fn player_projection_update(
    window: WebviewWindow,
    campaign_id: String,
    after_sequence: Option<u64>,
    key: Option<String>,
    kept_cards: Vec<String>,
    load_id: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "player_projection_update",
        json!({
            "campaign_id": campaign_id,
            "after_sequence": after_sequence,
            "key": key,
            "kept_cards": kept_cards,
            "load_id": load_id,
        }),
    )
    .await
}

#[tauri::command]
pub async fn player_projection(
    window: WebviewWindow,
    campaign_id: String,
    load_id: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "player_projection",
        json!({"campaign_id": campaign_id, "load_id": load_id}),
    )
    .await
}

#[tauri::command]
pub async fn cancel_display_load(window: WebviewWindow, load_id: String) -> Result<Value, String> {
    owner_call_async(window, "cancel_display_load", json!({"load_id": load_id})).await
}

#[tauri::command]
pub async fn session_history_page(
    window: WebviewWindow,
    session_id: String,
    before_sequence: Option<u64>,
    limit: Option<u32>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "session_history_page",
        json!({"session_id": session_id, "before_sequence": before_sequence,
            "limit": limit.unwrap_or(50)}),
    )
    .await
}

/// Whether a campaign's opening fits its Game Master's model, before it is sent.
#[tauri::command]
pub async fn opening_size(
    window: WebviewWindow,
    campaign_id: String,
    session_id: String,
) -> Result<Value, String> {
    owner_call_async(window, "opening_size", json!({"campaign_id": campaign_id, "session_id": session_id}))
        .await
}

#[tauri::command]
pub async fn session_context(window: WebviewWindow, session_id: String) -> Result<Value, String> {
    owner_call_async(window.clone(), "session_context", json!({"session_id": session_id})).await
}

#[tauri::command]
pub async fn inspect_provider_thinking(
    window: WebviewWindow,
    session_id: String,
    attempt_id: String,
    response_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "inspect_provider_thinking",
        json!({"session_id": session_id, "attempt_id": attempt_id, "response_id": response_id}),
    )
    .await
}

#[tauri::command]
pub async fn steer_session(
    window: WebviewWindow,
    session_id: String,
    message_id: String,
    text: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "steer_session",
        json!({"session_id": session_id, "message_id": message_id, "text": text}),
    )
    .await
}

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is one named argument the page sends; a struct would change that"
)]
pub async fn submit_session_input(
    window: WebviewWindow,
    session_id: String,
    turn_id: Option<String>,
    attempt_id: String,
    message_id: String,
    user_text: String,
    ooc_text: Option<String>,
    allow_public_web: bool,
    builder_start: Option<bool>,
    player_action_id: Option<String>,
    automatic_response: Option<bool>,
    redirect_interruption_id: Option<String>,
    discard_interruption: Option<bool>,
    campaign_ending_choice: Option<Value>,
    level_up_choice: Option<Value>,
    builder_question_answers: Option<Value>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "submit_session_input",
        json!({
            "session_id": session_id,
            "turn_id": turn_id,
            "attempt_id": attempt_id,
            "message_id": message_id,
            "user_text": user_text,
            "ooc_text": ooc_text,
            "allow_public_web": allow_public_web,
            "builder_start": builder_start.unwrap_or(false),
            "player_action_id": player_action_id,
            "automatic_response": automatic_response.unwrap_or(false),
            "redirect_interruption_id": redirect_interruption_id,
            "discard_interruption": discard_interruption.unwrap_or(false),
            "campaign_ending_choice": campaign_ending_choice,
            "level_up_choice": level_up_choice,
            "builder_question_answers": builder_question_answers,
        }),
    )
    .await
}

#[tauri::command]
pub async fn interrupt_stream(
    window: WebviewWindow,
    campaign_id: String,
    attempt_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "interrupt_stream",
        json!({"campaign_id": campaign_id, "attempt_id": attempt_id}),
    )
    .await
}

#[tauri::command]
pub async fn interrupt_provider_stream(
    window: WebviewWindow,
    campaign_id: String,
    attempt_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "interrupt_provider_stream",
        json!({"campaign_id": campaign_id, "attempt_id": attempt_id}),
    )
    .await
}

#[tauri::command]
pub async fn retryable_interruption(
    window: WebviewWindow,
    campaign_id: String,
    failed_attempt_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "retryable_interruption",
        json!({
            "campaign_id": campaign_id,
            "failed_attempt_id": failed_attempt_id,
        }),
    )
    .await
}

#[tauri::command]
pub async fn manual_retry_session(
    window: WebviewWindow,
    session_id: String,
    interruption_id: String,
    retry_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "manual_retry_session",
        json!({
            "session_id": session_id,
            "interruption_id": interruption_id,
            "retry_id": retry_id,
        }),
    )
    .await
}

#[tauri::command]
pub async fn disconnect_stream(
    window: WebviewWindow,
    campaign_id: String,
    attempt_id: String,
    attachment_generation: u64,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "disconnect_stream",
        json!({
            "campaign_id": campaign_id,
            "attempt_id": attempt_id,
            "attachment_generation": attachment_generation,
        }),
    )
    .await
}

#[tauri::command]
pub async fn disconnect_provider_stream(
    window: WebviewWindow,
    campaign_id: String,
    attempt_id: String,
    attachment_generation: Option<u64>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "disconnect_provider_stream",
        json!({
            "campaign_id": campaign_id,
            "attempt_id": attempt_id,
            "attachment_generation": attachment_generation,
        }),
    )
    .await
}

#[tauri::command]
pub async fn stream_heartbeat(
    window: WebviewWindow,
    campaign_id: String,
    attempt_id: String,
    attachment_generation: Option<u64>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "stream_heartbeat",
        json!({
            "campaign_id": campaign_id,
            "attempt_id": attempt_id,
            "attachment_generation": attachment_generation,
        }),
    )
    .await
}

#[tauri::command]
pub async fn provider_stream_heartbeat(
    window: WebviewWindow,
    campaign_id: String,
    attempt_id: String,
    attachment_generation: Option<u64>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "provider_stream_heartbeat",
        json!({
            "campaign_id": campaign_id,
            "attempt_id": attempt_id,
            "attachment_generation": attachment_generation,
        }),
    )
    .await
}

#[tauri::command]
pub async fn narration_attempt_status(
    window: WebviewWindow,
    campaign_id: String,
    attempt_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "narration_attempt_status",
        json!({"campaign_id": campaign_id, "attempt_id": attempt_id}),
    )
    .await
}

#[tauri::command]
pub async fn provider_stream_status(
    window: WebviewWindow,
    campaign_id: String,
    attempt_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "provider_stream_status",
        json!({"campaign_id": campaign_id, "attempt_id": attempt_id}),
    )
    .await
}

#[tauri::command]
pub async fn reconnect_stream(
    window: WebviewWindow,
    campaign_id: String,
    attempt_id: String,
    acknowledged_sequence: u64,
    attachment_generation: u64,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "reconnect_stream",
        json!({
            "campaign_id": campaign_id,
            "attempt_id": attempt_id,
            "acknowledged_sequence": acknowledged_sequence,
            "attachment_generation": attachment_generation,
        }),
    )
    .await
}

#[tauri::command]
pub async fn reconnect_provider_stream(
    window: WebviewWindow,
    campaign_id: String,
    attempt_id: String,
    attachment_generation: Option<u64>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "reconnect_provider_stream",
        json!({
            "campaign_id": campaign_id,
            "attempt_id": attempt_id,
            "attachment_generation": attachment_generation,
        }),
    )
    .await
}

#[tauri::command]
pub async fn start_dm_session(
    window: WebviewWindow,
    campaign_id: String,
    session_id: String,
    turn_id: String,
    level_up_choice: Option<Value>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "start_dm_session",
        json!({
            "campaign_id": campaign_id,
            "session_id": session_id,
            "turn_id": turn_id,
            "level_up_choice": level_up_choice,
        }),
    )
    .await
}

#[tauri::command]
pub async fn stop_agent_session(window: WebviewWindow, session_id: String) -> Result<Value, String> {
    owner_call_async(window.clone(), "stop_agent_session", json!({"session_id": session_id})).await
}

#[tauri::command]
pub async fn resume_agent_session(window: WebviewWindow, session_id: String) -> Result<Value, String> {
    owner_call_async(window.clone(), "resume_agent_session", json!({"session_id": session_id})).await
}
