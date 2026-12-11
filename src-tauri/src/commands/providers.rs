//! Host commands: model providers, models and per-session model choices.

use crate::owner_bridge::owner_call_async;
use serde_json::{json, Value};
use tauri::WebviewWindow;

#[tauri::command]
pub async fn model_choices(window: WebviewWindow) -> Result<Value, String> {
    owner_call_async(window.clone(), "model_choices", json!({})).await
}

#[tauri::command]
pub async fn provider_settings(window: WebviewWindow) -> Result<Value, String> {
    owner_call_async(window.clone(), "provider_settings", json!({})).await
}

#[tauri::command]
pub async fn open_provider_setup(window: WebviewWindow, preset_id: String) -> Result<Value, String> {
    owner_call_async(window, "open_provider_setup", json!({"preset_id": preset_id})).await
}

#[tauri::command]
pub async fn chatgpt_connection(
    window: WebviewWindow,
    action: String,
    model: Option<Value>,
) -> Result<Value, String> {
    owner_call_async(window, "chatgpt_connection", json!({"action": action, "model": model})).await
}

#[tauri::command]
pub async fn claude_connection(
    window: WebviewWindow,
    action: String,
    options: Option<Value>,
) -> Result<Value, String> {
    owner_call_async(window, "claude_connection", json!({"action": action, "options": options})).await
}

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is one named argument the page sends; a struct would change that"
)]
pub async fn discover_provider_models(
    window: WebviewWindow,
    provider_id: String,
    preset_id: Option<String>,
    base_url: String,
    credential: String,
    headers: Option<Value>,
    query: Option<String>,
    offset: Option<u64>,
    limit: Option<u64>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "discover_provider_models",
        json!({
            "provider_id": provider_id,
            "preset_id": preset_id,
            "base_url": base_url,
            "credential": credential,
            "headers": headers,
            "query": query,
            "offset": offset,
            "limit": limit,
        }),
    )
    .await
}

#[tauri::command]
pub async fn detect_local_providers(window: WebviewWindow) -> Result<Value, String> {
    owner_call_async(window.clone(), "detect_local_providers", json!({})).await
}

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is one named argument the page sends; a struct would change that"
)]
pub async fn validate_provider_model(
    window: WebviewWindow,
    provider_id: String,
    preset_id: Option<String>,
    base_url: String,
    credential: String,
    model_id: String,
    transport: String,
    headers: Option<Value>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "validate_provider_model",
        json!({
            "provider_id": provider_id,
            "preset_id": preset_id,
            "base_url": base_url,
            "credential": credential,
            "model_id": model_id,
            "transport": transport,
            "headers": headers,
        }),
    )
    .await
}

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is one named argument the page sends; a struct would change that"
)]
pub async fn save_provider_settings(
    window: WebviewWindow,
    provider_id: String,
    preset_id: Option<String>,
    display_name: Option<String>,
    base_url: String,
    credential: String,
    model_id: String,
    model_name: String,
    context_window: Option<u64>,
    declared_context_window: Option<u64>,
    declared_context_source: Option<String>,
    runtime_context_window: Option<u64>,
    runtime_context_source: Option<String>,
    configured_context_window: Option<u64>,
    context_observed_at: Option<String>,
    declared_context_observed_at: Option<String>,
    runtime_context_observed_at: Option<String>,
    configured_context_observed_at: Option<String>,
    max_output_tokens: Option<u64>,
    declared_max_output_tokens: Option<u64>,
    builder_output_tokens: Option<u64>,
    transport: String,
    headers: Option<Value>,
    supports_streaming: Option<bool>,
    supports_tools: Option<bool>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "save_provider_settings",
        json!({
            "provider_id": provider_id,
            "preset_id": preset_id,
            "display_name": display_name,
            "base_url": base_url,
            "credential": credential,
            "model_id": model_id,
            "model_name": model_name,
            "context_window": context_window,
            "declared_context_window": declared_context_window,
            "declared_context_source": declared_context_source,
            "runtime_context_window": runtime_context_window,
            "runtime_context_source": runtime_context_source,
            "configured_context_window": configured_context_window,
            "context_observed_at": context_observed_at,
            "declared_context_observed_at": declared_context_observed_at,
            "runtime_context_observed_at": runtime_context_observed_at,
            "configured_context_observed_at": configured_context_observed_at,
            "max_output_tokens": max_output_tokens,
            "declared_max_output_tokens": declared_max_output_tokens,
            "builder_output_tokens": builder_output_tokens,
            "transport": transport,
            "headers": headers,
            "supports_streaming": supports_streaming,
            "supports_tools": supports_tools,
        }),
    )
    .await
}

#[tauri::command]
pub async fn switch_session_reasoning(
    window: WebviewWindow,
    session_id: String,
    effort: Option<String>,
    mode: String,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "switch_session_reasoning",
        json!({"session_id": session_id, "effort": effort, "mode": mode}),
    )
    .await
}

#[tauri::command]
pub async fn switch_session_speed(
    window: WebviewWindow,
    session_id: String,
    speed: Option<String>,
) -> Result<Value, String> {
    owner_call_async(window, "switch_session_speed", json!({"session_id": session_id, "speed": speed})).await
}

#[tauri::command]
pub async fn set_chat_defaults(
    window: WebviewWindow,
    provider_id: String,
    model_id: String,
    reasoning_effort: Option<String>,
    speed: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "set_chat_defaults",
        json!({
            "provider_id": provider_id,
            "model_id": model_id,
            "reasoning_effort": reasoning_effort,
            "speed": speed,
        }),
    )
    .await
}

#[tauri::command]
pub async fn switch_session_model(
    window: WebviewWindow,
    session_id: String,
    provider_id: String,
    model_id: String,
    mode: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "switch_session_model",
        json!({
            "session_id": session_id,
            "provider_id": provider_id,
            "model_id": model_id,
            "mode": mode,
        }),
    )
    .await
}

#[tauri::command]
pub async fn set_default_model(
    window: WebviewWindow,
    provider_id: String,
    model_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "set_default_model",
        json!({"provider_id": provider_id, "model_id": model_id}),
    )
    .await
}

#[tauri::command]
pub async fn remove_provider_settings(window: WebviewWindow, provider_id: String) -> Result<Value, String> {
    owner_call_async(window.clone(), "remove_provider_settings", json!({"provider_id": provider_id})).await
}
