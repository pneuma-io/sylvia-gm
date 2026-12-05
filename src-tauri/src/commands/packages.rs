//! Host commands: packages, Ruleset updates and package exports.

use serde_json::{json, Value};
use tauri::WebviewWindow;
use crate::owner_bridge::owner_call_async;
use crate::trust::trusted_caller;
use crate::commands::files::{
    export_finished, export_started, file_dialog, handoff_content_archive, handoff_package_archive,
};

#[tauri::command]
pub async fn package_candidates(window: WebviewWindow) -> Result<Value, String> {
    owner_call_async(window.clone(), "package_candidates", json!({})).await
}

#[tauri::command]
pub async fn campaign_rules_update_options(
    window: WebviewWindow,
    campaign_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "campaign_rules_update_options",
        json!({"campaign_id": campaign_id}),
    )
    .await
}

#[tauri::command]
pub async fn preview_campaign_rules_update(
    window: WebviewWindow,
    campaign_id: String,
    candidate_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "preview_campaign_rules_update",
        json!({"campaign_id": campaign_id, "candidate_id": candidate_id}),
    )
    .await
}

#[tauri::command]
pub async fn adopt_campaign_rules_update(
    window: WebviewWindow,
    campaign_id: String,
    candidate_id: String,
    activation_id: String,
    expected_revision: u64,
    expected_lock_id: String,
    confirmation: String,
) -> Result<Value, String> {
    owner_call_async(
        window,
        "adopt_campaign_rules_update",
        json!({"campaign_id": campaign_id, "candidate_id": candidate_id,
            "activation_id": activation_id, "expected_revision": expected_revision,
            "expected_lock_id": expected_lock_id, "confirmation": confirmation}),
    )
    .await
}

#[tauri::command]
pub async fn inspect_package_candidate(
    window: WebviewWindow,
    candidate_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "inspect_package_candidate",
        json!({"candidate_id": candidate_id}),
    )
    .await
}

#[tauri::command]
pub async fn package_candidate_text(
    window: WebviewWindow,
    candidate_id: String,
    package_id: String,
    path: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "package_candidate_text",
        json!({
            "candidate_id": candidate_id,
            "package_id": package_id,
            "path": path,
        }),
    )
    .await
}

#[tauri::command]
pub async fn compare_package_candidates(
    window: WebviewWindow,
    left_candidate_id: String,
    right_candidate_id: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "compare_package_candidates",
        json!({
            "left_candidate_id": left_candidate_id,
            "right_candidate_id": right_candidate_id,
        }),
    )
    .await
}

#[tauri::command]
pub async fn install_package(
    window: WebviewWindow,
    install_id: String,
    archive_base64: String,
) -> Result<Value, String> {
    owner_call_async(
        window.clone(),
        "install_package",
        json!({"install_id": install_id, "archive_base64": archive_base64}),
    )
    .await
}

#[tauri::command]
pub async fn install_package_file(window: WebviewWindow, install_id: String) -> Result<Value, String> {
    trusted_caller(&window)?;
    let Some(source) = file_dialog(&window)
        .add_filter(
            "Sylvia GM Content",
            &["sylvia-gm-package", "sylvia-gm-plan", "zip"],
        )
        .pick_file()
        .await
    else {
        return Ok(json!({"status": "cancelled"}));
    };
    let source = source.path().to_path_buf();
    let candidate = owner_call_async(
        window,
        "install_package_file",
        json!({"install_id": install_id, "source_path": source}),
    )
    .await?;
    if candidate.get("status").and_then(Value::as_str) == Some("repairable") {
        return Ok(candidate);
    }
    Ok(json!({
        "status": "installed",
        "file_name": source.file_name().and_then(|value| value.to_str()),
        "candidate": candidate,
    }))
}

#[tauri::command]
pub async fn export_package_candidate_file(
    window: WebviewWindow,
    export_id: String,
    candidate_id: String,
) -> Result<Value, String> {
    trusted_caller(&window)?;
    let Some(destination) = file_dialog(&window)
        .add_filter("Sylvia GM Package", &["sylvia-gm-package"])
        .set_file_name("ruleset-package.sylvia-gm-package")
        .save_file()
        .await
    else {
        return Ok(json!({"status": "cancelled"}));
    };
    let destination = destination.path().to_path_buf();
    let mut export = export_started(&window, &destination);
    let exported = async {
        let payload = owner_call_async(
            window,
            "export_package_candidate_file",
            json!({"export_id": export_id, "candidate_id": candidate_id}),
        )
        .await?;
        tauri::async_runtime::spawn_blocking(move || handoff_package_archive(payload, &destination))
            .await
            .map_err(|error| format!("Export handoff failed: {error}"))?
    }
    .await;
    export_finished(export.as_mut(), &exported);
    exported
}

#[tauri::command]
pub async fn export_campaign_plan_file(
    window: WebviewWindow,
    export_id: String,
    plan_id: String,
    expected_content_sha256: String,
) -> Result<Value, String> {
    trusted_caller(&window)?;
    let Some(destination) = file_dialog(&window)
        .add_filter("Sylvia GM Campaign Plan", &["sylvia-gm-plan"])
        .set_file_name("campaign-plan.sylvia-gm-plan")
        .save_file()
        .await
    else {
        return Ok(json!({"status": "cancelled"}));
    };
    let destination = destination.path().to_path_buf();
    let mut export = export_started(&window, &destination);
    let exported = async {
        let payload = owner_call_async(
            window,
            "export_campaign_plan_file",
            json!({"export_id": export_id, "plan_id": plan_id,
                   "expected_content_sha256": expected_content_sha256}),
        )
        .await?;
        tauri::async_runtime::spawn_blocking(move || {
            handoff_content_archive(payload, &destination, "sylvia-gm-plan")
        })
        .await
        .map_err(|error| format!("Export handoff failed: {error}"))?
    }
    .await;
    export_finished(export.as_mut(), &exported);
    exported
}
