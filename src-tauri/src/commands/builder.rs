//! Host commands: Builder chats, guided creation, import repair and character cards.

use crate::commands::files::file_dialog;
use crate::owner_bridge::owner_call_async;
use crate::trust::trusted_caller;
use serde_json::{json, Value};
use std::path::PathBuf;
use tauri::WebviewWindow;

/// What the file dialog calls the files an import reads.
const CHARACTER_FILES: &str = "Characters and lorebooks (JSON, PNG)";

#[tauri::command]
pub async fn builder_chat_index(window: WebviewWindow) -> Result<Value, String> {
    owner_call_async(window.clone(), "builder_chat_index", json!({})).await
}

#[tauri::command]
pub async fn create_builder_chat(
    window: WebviewWindow,
    operation_id: String,
    provider_id: Option<String>,
    model_id: Option<String>,
    display_name: Option<String>,
    reasoning_effort: Option<String>,
    speed: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "create_builder_chat",
        json!({
            "operation_id": operation_id,
            "provider_id": provider_id,
            "model_id": model_id,
            "display_name": display_name,
            "reasoning_effort": reasoning_effort,
            "speed": speed,
        }),
    )
    .await
}

#[tauri::command]
pub async fn rename_builder_chat(
    window: WebviewWindow,
    session_id: String,
    display_name: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "rename_builder_chat",
        json!({"session_id": session_id, "display_name": display_name}),
    )
    .await
}

#[tauri::command]
pub async fn archive_builder_chat(window: WebviewWindow, session_id: String) -> Result<Value, String> {
    owner_call_async(window, "archive_builder_chat", json!({"session_id": session_id})).await
}

#[tauri::command]
pub async fn restore_builder_chat(window: WebviewWindow, session_id: String) -> Result<Value, String> {
    owner_call_async(window, "restore_builder_chat", json!({"session_id": session_id})).await
}

#[tauri::command]
pub async fn delete_builder_chat(
    window: WebviewWindow,
    session_id: String,
    confirmation: String,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "delete_builder_chat",
        json!({"session_id": session_id, "confirmation": confirmation}),
    )
    .await
}

#[tauri::command]
pub async fn preview_character_card_file(window: WebviewWindow) -> Result<Value, String> {
    trusted_caller(&window)?;
    let Some(source) = file_dialog(&window).add_filter(CHARACTER_FILES, &["json", "png"]).pick_file().await
    else {
        return Ok(json!({"status":"cancelled"}));
    };
    owner_call_async(window, "preview_character_card_file", json!({"source_path":source.path()})).await
}

/// The files the player chooses, or every file in the folder they choose, listed for a review.
#[tauri::command]
pub async fn open_import_review(window: WebviewWindow, folder: bool) -> Result<Value, String> {
    trusted_caller(&window)?;
    let dialog = file_dialog(&window);
    let chosen = if folder {
        dialog.pick_folder().await.map(|folder| vec![folder])
    } else {
        dialog.add_filter(CHARACTER_FILES, &["json", "png"]).pick_files().await
    };
    let Some(chosen) = chosen else {
        return Ok(json!({"status":"cancelled"}));
    };
    let paths: Vec<PathBuf> = chosen.iter().map(|file| file.path().to_path_buf()).collect();
    owner_call_async(window, "open_import_review", json!({"source_paths": paths, "folder": folder})).await
}

#[tauri::command]
pub async fn read_import_review(window: WebviewWindow, review_id: String) -> Result<Value, String> {
    owner_call_async(window, "read_import_review", json!({"review_id": review_id})).await
}

#[tauri::command]
pub async fn save_import_review_item(
    window: WebviewWindow,
    review_id: String,
    source_sha256: String,
    item: Option<i64>,
    name: Option<String>,
    character_note: Option<String>,
    lorebook: Option<bool>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "save_import_review_item",
        json!({
            "review_id": review_id, "source_sha256": source_sha256, "item": item, "name": name,
            "character_note": character_note, "lorebook": lorebook,
        }),
    )
    .await
}

#[tauri::command]
pub async fn close_import_review(window: WebviewWindow, review_id: String) -> Result<Value, String> {
    owner_call_async(window, "close_import_review", json!({"review_id": review_id})).await
}

#[tauri::command]
pub async fn confirm_character_card_import(
    window: WebviewWindow,
    source_sha256: String,
    item: Option<i64>,
    character_note: Option<String>,
    lorebook_name: Option<String>,
) -> Result<Value, String> {
    let mut chosen = json!({"source_sha256": source_sha256});
    if let Some(name) = lorebook_name {
        chosen["lorebook_name"] = name.into();
    }
    if let Some(item) = item {
        chosen["item"] = item.into();
    }
    if let Some(note) = character_note {
        chosen["character_note"] = note.into();
    }
    owner_call_async(window, "confirm_character_card_import", chosen).await
}

#[tauri::command]
pub async fn start_import_repair(
    window: WebviewWindow,
    repair_id: String,
    operation_id: String,
    provider_id: Option<String>,
    model_id: Option<String>,
    reasoning_effort: Option<String>,
    speed: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "start_import_repair",
        json!({
            "repair_id": repair_id, "operation_id": operation_id,
            "provider_id": provider_id, "model_id": model_id,
            "reasoning_effort": reasoning_effort, "speed": speed,
        }),
    )
    .await
}

#[tauri::command]
pub async fn ingest_builder_sources(
    window: WebviewWindow,
    session_id: String,
    ingestion_id: String,
) -> Result<Value, String> {
    trusted_caller(&window)?;
    let Some(sources) = file_dialog(&window)
        .add_filter("Builder sources", &["txt", "md", "json", "yaml", "yml", "csv", "pdf"])
        .pick_files()
        .await
    else {
        return Ok(json!({"status": "cancelled"}));
    };
    let sources: Vec<PathBuf> = sources.iter().map(|source| source.path().to_path_buf()).collect();
    owner_call_async(
        window,
        "ingest_builder_sources",
        json!({
            "session_id": session_id,
            "ingestion_id": ingestion_id,
            "source_paths": sources,
        }),
    )
    .await
}

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is one named argument the page sends; a struct would change that"
)]
pub async fn start_guided_creation_subflow(
    window: WebviewWindow,
    operation_id: String,
    campaign_id: String,
    parent_session_id: String,
    expected_construction_revision: u64,
    purpose: String,
    visible_answer: String,
    trigger_message_id: Option<String>,
    character_profile_id: Option<String>,
    character_profile_sha256: Option<String>,
    character_artifact_id: Option<String>,
    character_artifact_sha256: Option<String>,
    provider_id: Option<String>,
    model_id: Option<String>,
    reasoning_effort: Option<String>,
    speed: Option<String>,
    one_prompt: Option<Value>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "start_guided_creation_subflow",
        json!({
            "operation_id": operation_id,
            "campaign_id": campaign_id,
            "parent_session_id": parent_session_id,
            "expected_construction_revision": expected_construction_revision,
            "purpose": purpose,
            "visible_answer": visible_answer,
            "trigger_message_id": trigger_message_id,
            "character_profile_id": character_profile_id,
            "character_profile_sha256": character_profile_sha256,
            "character_artifact_id": character_artifact_id,
            "character_artifact_sha256": character_artifact_sha256,
            "provider_id": provider_id,
            "model_id": model_id,
            "reasoning_effort": reasoning_effort,
            "speed": speed,
            "one_prompt": one_prompt,
        }),
    )
    .await
}

/// A one-prompt build's progress, read from the Interview's Plan chat.
#[tauri::command]
pub async fn one_prompt_build_status(
    window: WebviewWindow,
    campaign_id: String,
    builder_session_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "one_prompt_build_status",
        json!({"campaign_id": campaign_id, "builder_session_id": builder_session_id}),
    )
    .await
}

/// Save the proposal cards the player kept as character cards.
#[tauri::command]
pub async fn adopt_proposed_characters(
    window: WebviewWindow,
    operation_id: String,
    campaign_id: String,
    builder_session_id: String,
    choices: Vec<String>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "adopt_proposed_characters",
        json!({
            "operation_id": operation_id,
            "campaign_id": campaign_id,
            "builder_session_id": builder_session_id,
            "choices": choices,
        }),
    )
    .await
}

#[tauri::command]
pub async fn return_guided_creation_subflow(
    window: WebviewWindow,
    operation_id: String,
    campaign_id: String,
    parent_session_id: String,
    child_session_id: String,
    expected_construction_revision: u64,
    use_result: bool,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "return_guided_creation_subflow",
        json!({
            "operation_id": operation_id,
            "campaign_id": campaign_id,
            "parent_session_id": parent_session_id,
            "child_session_id": child_session_id,
            "expected_construction_revision": expected_construction_revision,
            "use_result": use_result,
        }),
    )
    .await
}

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is one named argument the page sends; a struct would change that"
)]
pub async fn character_chat(
    window: WebviewWindow,
    action: String,
    chat_id: Option<String>,
    operation_id: Option<String>,
    artifact_id: Option<String>,
    expected_content_sha256: Option<String>,
    provider_id: Option<String>,
    model_id: Option<String>,
    user_name: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "character_chat",
        json!({
            "action": action,
            "chat_id": chat_id,
            "operation_id": operation_id,
            "artifact_id": artifact_id,
            "expected_content_sha256": expected_content_sha256,
            "provider_id": provider_id,
            "model_id": model_id,
            "user_name": user_name,
        }),
    )
    .await
}

#[tauri::command]
pub async fn send_character_chat_message(
    window: WebviewWindow,
    chat_id: String,
    operation_id: String,
    text: String,
    expected_message_count: i64,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "send_character_chat_message",
        json!({
            "chat_id": chat_id,
            "operation_id": operation_id,
            "text": text,
            "expected_message_count": expected_message_count,
        }),
    )
    .await
}
