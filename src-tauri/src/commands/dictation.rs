//! Host commands: dictation.

use crate::dictation;
use crate::trust::trusted_caller;
use serde_json::Value;
use tauri::{Manager, WebviewWindow};

#[tauri::command]
pub async fn dictation_capabilities(window: WebviewWindow, id: Option<String>) -> Result<Value, String> {
    trusted_caller(&window)?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<dictation::Dictation>().capabilities_for(id.as_deref())
    })
    .await
    .map_err(|_| "unavailable".to_string())?
}

#[tauri::command]
pub async fn dictation_start(
    window: WebviewWindow,
    id: String,
    engine: String,
    device: Option<String>,
) -> Result<(), String> {
    trusted_caller(&window)?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<dictation::Dictation>().start(&id, &engine, device.as_deref().unwrap_or("default"))
    })
    .await
    .map_err(|_| "unavailable".to_string())?
}

#[tauri::command]
pub async fn dictation_prepare(window: WebviewWindow, id: String) -> Result<Value, String> {
    trusted_caller(&window)?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || app.state::<dictation::Dictation>().prepare(&id))
        .await
        .map_err(|_| "download".to_string())?
}

#[tauri::command]
pub async fn dictation_stop(window: WebviewWindow, id: String) -> Result<String, String> {
    trusted_caller(&window)?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || app.state::<dictation::Dictation>().stop(&id))
        .await
        .map_err(|_| "provider".to_string())?
}

#[tauri::command]
pub async fn dictation_cancel(window: WebviewWindow, id: String) -> Result<(), String> {
    trusted_caller(&window)?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || app.state::<dictation::Dictation>().cancel(&id))
        .await
        .map_err(|_| "provider".to_string())
}
