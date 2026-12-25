//! Host commands: Builder's repair of a damaged campaign or campaign file, and the versions its
//! repairs kept.

use crate::owner_bridge::owner_call_async;
use serde_json::{json, Value};
use tauri::WebviewWindow;

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is one named argument the page sends; a struct would change that"
)]
pub async fn start_campaign_repair(
    window: WebviewWindow,
    campaign_id: String,
    operation_id: String,
    entry: Value,
    provider_id: Option<String>,
    model_id: Option<String>,
    reasoning_effort: Option<String>,
    speed: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "start_campaign_repair",
        json!({
            "campaign_id": campaign_id, "operation_id": operation_id, "entry": entry,
            "provider_id": provider_id, "model_id": model_id,
            "reasoning_effort": reasoning_effort, "speed": speed,
        }),
    )
    .await
}

#[tauri::command]
pub async fn campaign_repair_review(window: WebviewWindow, session_id: String) -> Result<Value, String> {
    owner_call_async(window, "campaign_repair_review", json!({"session_id": session_id})).await
}

#[tauri::command]
pub async fn cancel_campaign_repair(window: WebviewWindow, campaign_id: String) -> Result<Value, String> {
    owner_call_async(window, "cancel_campaign_repair", json!({"campaign_id": campaign_id})).await
}

#[tauri::command]
pub async fn apply_campaign_repair(window: WebviewWindow, campaign_id: String) -> Result<Value, String> {
    owner_call_async(window, "apply_campaign_repair", json!({"campaign_id": campaign_id})).await
}

#[tauri::command]
pub async fn campaign_file_repair_offer(window: WebviewWindow, recovery_id: String) -> Result<Value, String> {
    owner_call_async(window, "campaign_file_repair_offer", json!({"recovery_id": recovery_id})).await
}

#[tauri::command]
pub async fn start_campaign_file_repair(
    window: WebviewWindow,
    recovery_id: String,
    operation_id: String,
    provider_id: Option<String>,
    model_id: Option<String>,
    reasoning_effort: Option<String>,
    speed: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "start_campaign_file_repair",
        json!({
            "recovery_id": recovery_id, "operation_id": operation_id,
            "provider_id": provider_id, "model_id": model_id,
            "reasoning_effort": reasoning_effort, "speed": speed,
        }),
    )
    .await
}

#[tauri::command]
pub async fn apply_campaign_file_repair(window: WebviewWindow, session_id: String) -> Result<Value, String> {
    owner_call_async(window, "apply_campaign_file_repair", json!({"session_id": session_id})).await
}

#[tauri::command]
pub async fn list_repair_backups(window: WebviewWindow, campaign_id: String) -> Result<Value, String> {
    owner_call_async(window, "list_repair_backups", json!({"campaign_id": campaign_id})).await
}

#[tauri::command]
pub async fn restore_repair_backup(
    window: WebviewWindow,
    campaign_id: String,
    backup_id: String,
    operation_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "restore_repair_backup",
        json!({"campaign_id": campaign_id, "backup_id": backup_id, "operation_id": operation_id}),
    )
    .await
}

#[tauri::command]
pub async fn delete_repair_backup(
    window: WebviewWindow,
    campaign_id: String,
    backup_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "delete_repair_backup",
        json!({"campaign_id": campaign_id, "backup_id": backup_id}),
    )
    .await
}
