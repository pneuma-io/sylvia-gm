//! Host commands: campaigns, from creation and ready campaigns to lifecycle, export and recovery.

use crate::commands::files::{
    campaign_export_file_name, export_finished, export_started, file_dialog, handoff_export_archive,
};
use crate::owner_bridge::{owner_call_async, OwnerBridge};
use crate::trust::trusted_caller;
use serde_json::{json, Value};
use tauri::{Emitter, State, WebviewWindow};

#[tauri::command]
pub async fn campaign_index(window: WebviewWindow) -> Result<Value, String> {
    owner_call_async(window.clone(), "campaign_index", json!({})).await
}

#[tauri::command]
pub async fn campaign_creation_catalog(
    window: WebviewWindow,
    include_participants: Option<bool>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "campaign_creation_catalog",
        json!({ "include_participants": include_participants.unwrap_or(true) }),
    )
    .await
}

#[tauri::command]
pub async fn campaign_sequel_context(window: WebviewWindow, request: Value) -> Result<Value, String> {
    owner_call_async(window, "campaign_sequel_context", request).await
}

#[tauri::command]
pub async fn preview_campaign_sequel(window: WebviewWindow, request: Value) -> Result<Value, String> {
    owner_call_async(window, "preview_campaign_sequel", request).await
}

#[tauri::command]
pub async fn append_campaign_sequel(window: WebviewWindow, request: Value) -> Result<Value, String> {
    owner_call_async(window, "append_campaign_sequel", request).await
}

#[tauri::command]
pub async fn delete_reusable_library_entry(
    window: WebviewWindow,
    kind: String,
    artifact_id: String,
    expected_content_sha256: String,
    confirmation: String,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "delete_reusable_library_entry",
        json!({
            "kind": kind,
            "artifact_id": artifact_id,
            "expected_content_sha256": expected_content_sha256,
            "confirmation": confirmation,
        }),
    )
    .await
}

#[tauri::command]
pub async fn show_character_picture(
    window: WebviewWindow,
    artifact_id: String,
    shown: bool,
) -> Result<Value, String> {
    owner_call_async(window, "show_character_picture", json!({"artifact_id": artifact_id, "shown": shown})).await
}

#[tauri::command]
pub async fn saved_lorebook(
    window: WebviewWindow,
    artifact_id: String,
    content_sha256: String,
) -> Result<Value, String> {
    let chosen = json!({"artifact_id": artifact_id, "content_sha256": content_sha256});
    owner_call_async(window, "saved_lorebook", chosen).await
}

#[tauri::command]
pub async fn read_imported_chat(
    window: WebviewWindow,
    artifact_id: String,
    content_sha256: String,
    from: i64,
) -> Result<Value, String> {
    let page = json!({"artifact_id": artifact_id, "content_sha256": content_sha256, "from": from});
    owner_call_async(window, "read_imported_chat", page).await
}

#[tauri::command]
pub async fn create_guided_campaign_draft(
    window: WebviewWindow,
    operation_id: String,
    display_name: String,
    provider_id: String,
    model_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "create_guided_campaign_draft",
        json!({
            "operation_id": operation_id,
            "display_name": display_name,
            "provider_id": provider_id,
            "model_id": model_id,
        }),
    )
    .await
}

#[tauri::command]
pub async fn navigate_guided_campaign_draft(
    window: WebviewWindow,
    operation_id: String,
    campaign_id: String,
    builder_session_id: String,
    expected_construction_revision: u64,
    target_step: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "navigate_guided_campaign_draft",
        json!({
            "operation_id": operation_id,
            "campaign_id": campaign_id,
            "builder_session_id": builder_session_id,
            "expected_construction_revision": expected_construction_revision,
            "target_step": target_step,
        }),
    )
    .await
}

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is one named argument the page sends; a struct would change that"
)]
pub async fn advance_guided_campaign_draft(
    window: WebviewWindow,
    operation_id: String,
    campaign_id: String,
    builder_session_id: String,
    expected_construction_revision: u64,
    current_step: String,
    visible_answer: String,
    answer: Value,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "advance_guided_campaign_draft",
        json!({
            "operation_id": operation_id,
            "campaign_id": campaign_id,
            "builder_session_id": builder_session_id,
            "expected_construction_revision": expected_construction_revision,
            "current_step": current_step,
            "visible_answer": visible_answer,
            "answer": answer,
        }),
    )
    .await
}

#[tauri::command]
pub async fn guided_campaign_contribution(
    window: WebviewWindow,
    builder_session_id: String,
    contribution_step: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "guided_campaign_contribution",
        json!({
            "builder_session_id": builder_session_id,
            "contribution_step": contribution_step,
        }),
    )
    .await
}

#[tauri::command]
pub async fn save_reusable_campaign_plan(
    window: WebviewWindow,
    operation_id: String,
    campaign_id: String,
    builder_session_id: String,
    expected_construction_revision: u64,
    title: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "save_reusable_campaign_plan",
        json!({
            "operation_id": operation_id,
            "campaign_id": campaign_id,
            "builder_session_id": builder_session_id,
            "expected_construction_revision": expected_construction_revision,
            "title": title,
        }),
    )
    .await
}

#[tauri::command]
pub async fn confirm_new_campaign(
    window: WebviewWindow,
    operation_id: String,
    display_name: String,
    candidate_id: Option<String>,
    turn_id: String,
    provider_id: String,
    model_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "confirm_new_campaign",
        json!({
            "operation_id": operation_id,
            "display_name": display_name,
            "candidate_id": candidate_id,
            "turn_id": turn_id,
            "provider_id": provider_id,
            "model_id": model_id,
        }),
    )
    .await
}

#[tauri::command]
pub async fn campaign_party_options(
    window: WebviewWindow,
    _state: State<'_, OwnerBridge>,
    ruleset_selection: String,
    setting_id: String,
    plan_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "campaign_party_options",
        json!({
            "ruleset_selection": ruleset_selection,
            "setting_id": setting_id,
            "plan_id": plan_id,
        }),
    )
    .await
}

#[tauri::command]
pub async fn ready_campaign_catalog(window: WebviewWindow) -> Result<Value, String> {
    owner_call_async(window, "ready_campaign_catalog", json!({})).await
}

#[tauri::command]
pub async fn start_ready_campaign(window: WebviewWindow, command: Value) -> Result<Value, String> {
    owner_call_async(window, "start_ready_campaign", command).await
}

#[tauri::command]
pub async fn customize_ready_campaign(window: WebviewWindow, command: Value) -> Result<Value, String> {
    owner_call_async(window, "customize_ready_campaign", command).await
}

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "each parameter is one named argument the page sends; a struct would change that"
)]
pub async fn start_guided_campaign(
    window: WebviewWindow,
    _state: State<'_, OwnerBridge>,
    operation_id: String,
    campaign_id: String,
    builder_session_id: String,
    display_name: String,
    candidate_id: Option<String>,
    premise: String,
    setting_id: Option<String>,
    plan_id: Option<String>,
    player_character_id: Option<String>,
    player_character: Option<Value>,
    companion_ids: Option<Vec<String>>,
    lorebooks: Option<Value>,
    construction_intent: Option<Value>,
) -> Result<Value, String> {
    let mut command = json!({
        "operation_id": operation_id,
        "campaign_id": campaign_id,
        "builder_session_id": builder_session_id,
        "display_name": display_name,
        "candidate_id": candidate_id,
        "premise": premise,
        "setting_id": setting_id,
        "plan_id": plan_id,
        "player_character_id": player_character_id,
        "companion_ids": companion_ids,
        "construction_intent": construction_intent,
    });
    // Only a No Ruleset campaign sends a typed Player Character.
    if let Some(player_character) = player_character {
        command["player_character"] = player_character;
    }
    if let Some(lorebooks) = lorebooks {
        command["lorebooks"] = lorebooks;
    }
    owner_call_async(window, "start_guided_campaign", command).await
}

#[tauri::command]
pub async fn begin_campaign_construction(
    window: WebviewWindow,
    _state: State<'_, OwnerBridge>,
    operation_id: String,
    campaign_id: String,
    lane: String,
    expected_revision: u64,
    canonical_input: Value,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "begin_campaign_construction",
        json!({
            "operation_id": operation_id,
            "campaign_id": campaign_id,
            "lane": lane,
            "expected_revision": expected_revision,
            "canonical_input": canonical_input,
        }),
    )
    .await
}

#[tauri::command]
pub async fn finalize_campaign_construction(
    window: WebviewWindow,
    _state: State<'_, OwnerBridge>,
    campaign_id: String,
    dm_provider_id: String,
    dm_model_id: String,
    reasoning_effort: Option<String>,
    speed: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "finalize_campaign_construction",
        json!({
            "campaign_id": campaign_id,
            "dm_provider_id": dm_provider_id,
            "dm_model_id": dm_model_id,
            "reasoning_effort": reasoning_effort,
            "speed": speed,
        }),
    )
    .await
}

#[tauri::command]
pub async fn catalog(window: WebviewWindow, campaign_id: String) -> Result<Value, String> {
    owner_call_async(window.clone(), "catalog", json!({"campaign_id": campaign_id})).await
}

pub(crate) async fn lifecycle_call(
    window: &WebviewWindow,
    method: &'static str,
    operation_id: String,
    campaign_id: String,
    expected_revision: u64,
    designated_session_id: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        method,
        json!({
            "operation_id": operation_id,
            "campaign_id": campaign_id,
            "expected_revision": expected_revision,
            "designated_session_id": designated_session_id,
        }),
    )
    .await
}

#[tauri::command]
pub async fn archive_campaign(
    window: WebviewWindow,
    operation_id: String,
    campaign_id: String,
    expected_revision: u64,
    designated_session_id: Option<String>,
) -> Result<Value, String> {
    lifecycle_call(
        &window,
        "archive_campaign",
        operation_id,
        campaign_id,
        expected_revision,
        designated_session_id,
    )
    .await
}

#[tauri::command]
pub async fn restore_archived_campaign(
    window: WebviewWindow,
    operation_id: String,
    campaign_id: String,
    expected_revision: u64,
    session_id: Option<String>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "restore_archived_campaign",
        json!({
            "operation_id": operation_id,
            "campaign_id": campaign_id,
            "expected_revision": expected_revision,
            "session_id": session_id,
        }),
    )
    .await
}

#[tauri::command]
pub async fn trash_campaign(
    window: WebviewWindow,
    operation_id: String,
    campaign_id: String,
    expected_revision: u64,
    designated_session_id: Option<String>,
) -> Result<Value, String> {
    lifecycle_call(
        &window,
        "trash_campaign",
        operation_id,
        campaign_id,
        expected_revision,
        designated_session_id,
    )
    .await
}

#[tauri::command]
pub async fn restore_trashed_campaign(
    window: WebviewWindow,
    operation_id: String,
    campaign_id: String,
    expected_revision: u64,
) -> Result<Value, String> {
    lifecycle_call(&window, "restore_trashed_campaign", operation_id, campaign_id, expected_revision, None)
        .await
}

#[tauri::command]
pub async fn rename_campaign(
    window: WebviewWindow,
    operation_id: String,
    campaign_id: String,
    display_name: String,
    expected_revision: u64,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "rename_campaign",
        json!({
            "operation_id": operation_id,
            "campaign_id": campaign_id,
            "display_name": display_name,
            "expected_revision": expected_revision,
        }),
    )
    .await
}

#[tauri::command]
pub async fn purge_campaign(
    window: WebviewWindow,
    operation_id: String,
    campaign_id: String,
    expected_revision: u64,
    confirmation: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "purge_campaign",
        json!({
            "operation_id": operation_id,
            "campaign_id": campaign_id,
            "expected_revision": expected_revision,
            "confirmation": confirmation,
        }),
    )
    .await
}

#[tauri::command]
pub async fn backup_authority(window: WebviewWindow, backup_id: String) -> Result<Value, String> {
    owner_call_async(window.clone(), "backup_database", json!({"backup_id": backup_id})).await
}

#[tauri::command]
pub async fn export_campaign(
    window: WebviewWindow,
    export_id: String,
    operation_id: String,
    campaign_id: String,
    include_thinking: Option<bool>,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "export_campaign",
        json!({
            "export_id": export_id,
            "operation_id": operation_id,
            "campaign_id": campaign_id,
            "include_thinking": include_thinking.unwrap_or(false),
        }),
    )
    .await
}

#[tauri::command]
pub async fn export_campaign_file(
    window: WebviewWindow,
    export_id: String,
    operation_id: String,
    campaign_id: String,
    include_thinking: Option<bool>,
) -> Result<Value, String> {
    trusted_caller(&window)?;
    // The title is looked up while the confirmation is open. A busy owner (a large profile's first
    // reads take minutes on a slow disk) must not hold the dialogs back: after the confirmation the
    // save dialog waits at most TITLE_WAIT for it, then suggests a plain name.
    let (title_sender, title_receiver) = std::sync::mpsc::channel();
    let (lookup_window, lookup_campaign) = (window.clone(), campaign_id.clone());
    tauri::async_runtime::spawn(async move {
        let _ = title_sender.send(campaign_title(&lookup_window, &lookup_campaign).await);
    });
    // Explain the portable archive before opening its destination; never block renderer heartbeats.
    let confirmed = rfd::AsyncMessageDialog::new()
        .set_parent(&window)
        .set_title("Export campaign")
        .set_description(
            "This archive includes conversations, campaign preparation and other campaign material. \
             It is not encrypted. Share it only with people you want to see that content.",
        )
        .set_buttons(rfd::MessageButtons::OkCancel)
        .show()
        .await;
    if confirmed != rfd::MessageDialogResult::Ok {
        return Ok(json!({"status": "cancelled"}));
    }
    let title =
        tauri::async_runtime::spawn_blocking(move || title_receiver.recv_timeout(TITLE_WAIT).ok().flatten())
            .await
            .ok()
            .flatten();
    let suggested = campaign_export_file_name(title.as_deref());
    let Some(destination) = file_dialog(&window)
        .add_filter("Sylvia GM Campaign", &["sylvia-gm-campaign"])
        .set_file_name(&suggested)
        .save_file()
        .await
    else {
        return Ok(json!({"status": "cancelled"}));
    };
    let destination = destination.path().to_path_buf();
    // A close while this runs waits for it instead of reporting an unresponsive owner.
    let mut export = export_started(&window, &destination);
    // The page shows "Exporting…" from here until the command returns.
    let _ = window.emit("campaign-export-writing", json!({"export_id": &export_id}));
    let exported = async {
        let payload = owner_call_async(
            window,
            "export_campaign_file",
            json!({
                "export_id": export_id,
                "operation_id": operation_id,
                "campaign_id": campaign_id,
                "include_thinking": include_thinking.unwrap_or(false),
            }),
        )
        .await?;
        tauri::async_runtime::spawn_blocking(move || handoff_export_archive(payload, &destination))
            .await
            .map_err(|error| format!("Export handoff failed: {error}"))?
    }
    .await;
    export_finished(export.as_mut(), &exported);
    exported
}

/// How long the save dialog waits, after the confirmation, for the campaign's title.
const TITLE_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// The campaign's title as the campaign list shows it, for the suggested export file name.
async fn campaign_title(window: &WebviewWindow, campaign_id: &str) -> Option<String> {
    let campaigns = owner_call_async(window.clone(), "campaign_index", json!({})).await.ok()?;
    campaigns
        .as_array()?
        .iter()
        .find(|campaign| campaign.get("campaign_id").and_then(Value::as_str) == Some(campaign_id))?
        .get("display_name")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

#[tauri::command]
pub async fn recover_campaign(
    window: WebviewWindow,
    export_id: String,
    recovery_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "recover_campaign",
        json!({"export_id": export_id, "recovery_id": recovery_id}),
    )
    .await
}

#[tauri::command]
pub async fn recover_campaign_file(window: WebviewWindow, recovery_id: String) -> Result<Value, String> {
    trusted_caller(&window)?;
    let Some(source) =
        file_dialog(&window).add_filter("Sylvia GM Campaign", &["sylvia-gm-campaign"]).pick_file().await
    else {
        return Ok(json!({"status": "cancelled"}));
    };
    let source = source.path().to_path_buf();
    let recovery = owner_call_async(
        window,
        "recover_campaign_file",
        json!({"recovery_id": recovery_id, "source_path": source}),
    )
    .await?;
    Ok(json!({
        "status": "recovered",
        "file_name": source.file_name().and_then(|value| value.to_str()),
        "recovery": recovery,
    }))
}
