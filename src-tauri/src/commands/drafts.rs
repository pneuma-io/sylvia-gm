//! Host commands: unsent drafts kept on disk.

use crate::owner_bridge::owner_request_async;
use crate::trust::trusted_caller;
use serde_json::{json, Value};
use tauri::WebviewWindow;

// Only the main composer persists drafts. Detached panel windows cannot replace its snapshot.
pub(crate) async fn desktop_drafts_call(
    window: WebviewWindow,
    method: &'static str,
    params: Value,
) -> Result<Value, String> {
    trusted_caller(&window)?;
    if window.label() != "main" {
        return Err("Unsent drafts belong to the main window".into());
    }
    owner_request_async(window, method, params).await
}

#[tauri::command]
pub async fn load_desktop_drafts(window: WebviewWindow) -> Result<Value, String> {
    desktop_drafts_call(window, "load_desktop_drafts", json!({})).await
}

#[tauri::command]
pub async fn save_desktop_drafts(window: WebviewWindow, drafts: Value) -> Result<Value, String> {
    desktop_drafts_call(window, "save_desktop_drafts", json!({"drafts": drafts})).await
}
