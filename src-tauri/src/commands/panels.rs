//! Host commands: game panels, player actions, action sequences and mechanics choices.

use crate::owner_bridge::owner_call_async;
use serde_json::{json, Value};
use tauri::WebviewWindow;

#[tauri::command]
pub async fn campaign_panels(
    window: WebviewWindow,
    campaign_id: String,
    after_revision: Option<u64>,
    load_id: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "campaign_panels",
        json!({"campaign_id": campaign_id, "after_revision": after_revision, "load_id": load_id}),
    )
    .await
}

/// Who in the campaign has a ready-made portrait, by id, with each image's frame. No images.
#[tauri::command]
pub async fn campaign_portraits(
    window: WebviewWindow,
    campaign_id: String,
    load_id: Option<String>,
) -> Result<Value, String> {
    owner_call_async(window, "campaign_portraits", json!({"campaign_id": campaign_id, "load_id": load_id}))
        .await
}

/// One portrait image by its art id, as a `data:` URL, or `null`.
#[tauri::command]
pub async fn portrait_image(window: WebviewWindow, art_id: String) -> Result<Value, String> {
    owner_call_async(window, "portrait_image", json!({"art_id": art_id})).await
}

/// Whether the player's page needs to read again (see the owner's `display_changes`).
#[tauri::command]
pub async fn display_changes(
    window: WebviewWindow,
    campaign_id: String,
    session_id: String,
) -> Result<Value, String> {
    owner_call_async(window, "display_changes", json!({"campaign_id": campaign_id, "session_id": session_id}))
        .await
}

#[tauri::command]
pub async fn action_sequence(
    window: WebviewWindow,
    session_id: String,
    sequence_id: Option<String>,
) -> Result<Value, String> {
    owner_call_async(window, "action_sequence", json!({"session_id":session_id,"sequence_id":sequence_id}))
        .await
}

#[tauri::command]
pub async fn compose_action_sequence(window: WebviewWindow, command: Value) -> Result<Value, String> {
    owner_call_async(window, "compose_action_sequence", command).await
}

#[tauri::command]
pub async fn execute_action_sequence(window: WebviewWindow, command: Value) -> Result<Value, String> {
    owner_call_async(window, "execute_action_sequence", command).await
}

#[tauri::command]
pub async fn player_options(
    window: WebviewWindow,
    campaign_id: String,
    queued: Value,
) -> Result<Value, String> {
    let params = json!({"campaign_id": campaign_id, "queued": queued});
    owner_call_async(window, "player_options", params).await
}

#[tauri::command]
pub async fn player_action_availability(
    window: WebviewWindow,
    campaign_id: String,
    expected_revision: u64,
    requests: Value,
    queued: Value,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "player_action_availability",
        json!({"campaign_id": campaign_id, "expected_revision": expected_revision,
            "requests": requests, "queued": queued}),
    )
    .await
}

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is one named argument the page sends; a struct would change that"
)]
pub async fn execute_panel_action(
    window: WebviewWindow,
    campaign_id: String,
    surface_id: String,
    panel_action_id: String,
    operation_id: String,
    expected_revision: u64,
    selection: Option<Value>,
    session_id: Option<String>,
    confirmation: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "execute_panel_action",
        json!({
            "campaign_id": campaign_id,
            "surface_id": surface_id,
            "panel_action_id": panel_action_id,
            "operation_id": operation_id,
            "expected_revision": expected_revision,
            "selection": selection,
            "session_id": session_id,
            "confirmation": confirmation,
        }),
    )
    .await
}

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is one named argument the page sends; a struct would change that"
)]
pub async fn panel_action_receipt(
    window: WebviewWindow,
    campaign_id: String,
    surface_id: String,
    panel_action_id: String,
    operation_id: String,
    expected_revision: u64,
    selection: Option<Value>,
    session_id: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "panel_action_receipt",
        json!({
            "campaign_id": campaign_id,
            "surface_id": surface_id,
            "panel_action_id": panel_action_id,
            "operation_id": operation_id,
            "expected_revision": expected_revision,
            "selection": selection,
            "session_id": session_id,
        }),
    )
    .await
}

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is one named argument the page sends; a struct would change that"
)]
pub async fn preview_panel_action(
    window: WebviewWindow,
    campaign_id: String,
    surface_id: String,
    panel_action_id: String,
    operation_id: String,
    expected_revision: u64,
    selection: Option<Value>,
    session_id: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "preview_panel_action",
        json!({
            "campaign_id": campaign_id,
            "surface_id": surface_id,
            "panel_action_id": panel_action_id,
            "operation_id": operation_id,
            "expected_revision": expected_revision,
            "selection": selection,
            "session_id": session_id,
        }),
    )
    .await
}

#[tauri::command]
pub async fn character_offer(
    window: WebviewWindow,
    campaign_id: String,
    character: String,
    picks: Value,
    recommended: Option<bool>,
    between_levels: Option<bool>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "character_offer",
        json!({
            "campaign_id": campaign_id, "character": character, "picks": picks,
            "recommended": recommended.unwrap_or(false),
            "between_levels": between_levels.unwrap_or(false),
        }),
    )
    .await
}

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is one named argument the page sends; a struct would change that"
)]
pub async fn execute_player_action(
    window: WebviewWindow,
    campaign_id: String,
    session_id: String,
    operation_id: String,
    expected_revision: u64,
    source: Value,
    selection: Option<Value>,
    confirmation: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "execute_player_action",
        json!({
            "campaign_id": campaign_id,
            "session_id": session_id,
            "operation_id": operation_id,
            "expected_revision": expected_revision,
            "source": source,
            "selection": selection,
            "confirmation": confirmation,
        }),
    )
    .await
}

#[tauri::command]
pub async fn preview_player_action(
    window: WebviewWindow,
    campaign_id: String,
    session_id: String,
    operation_id: String,
    expected_revision: u64,
    source: Value,
    selection: Option<Value>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "preview_player_action",
        json!({
            "campaign_id": campaign_id,
            "session_id": session_id,
            "operation_id": operation_id,
            "expected_revision": expected_revision,
            "source": source,
            "selection": selection,
        }),
    )
    .await
}

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is one named argument the page sends; a struct would change that"
)]
pub async fn resolve_mechanics_choice(
    window: WebviewWindow,
    campaign_id: String,
    action_id: String,
    resolution_id: String,
    expected_revision: u64,
    choice_id: String,
    option_id: String,
    session_id: Option<String>,
    choice_sequence: Option<u32>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "resolve_mechanics_choice",
        json!({
            "campaign_id": campaign_id,
            "action_id": action_id,
            "resolution_id": resolution_id,
            "expected_revision": expected_revision,
            "choice_id": choice_id,
            "option_id": option_id,
            "session_id": session_id,
            "choice_sequence": choice_sequence.unwrap_or(0),
        }),
    )
    .await
}

#[tauri::command]
pub async fn set_mechanics_choice_aside(
    window: WebviewWindow,
    campaign_id: String,
    action_id: String,
    request_id: String,
    choice_id: String,
    session_id: Option<String>,
    choice_sequence: u32,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "set_mechanics_choice_aside",
        json!({
            "campaign_id": campaign_id,
            "action_id": action_id,
            "request_id": request_id,
            "choice_id": choice_id,
            "session_id": session_id,
            "choice_sequence": choice_sequence,
        }),
    )
    .await
}
