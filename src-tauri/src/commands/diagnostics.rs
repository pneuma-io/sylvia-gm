//! Host commands: the Full Audit and local fault reports.

use serde_json::{json, Value};
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use crate::owner_bridge::{owner_call_async, owner_request_async};
use crate::trust::{trusted_caller, trusted_audit_reader};
use crate::commands::files::file_dialog;

#[tauri::command]
pub async fn admin_full_audit_status(window: WebviewWindow) -> Result<Value, String> {
    trusted_audit_reader(&window)?;
    owner_request_async(window, "admin_full_audit_status", json!({})).await
}

#[tauri::command]
pub async fn admin_full_audit_record(window: WebviewWindow, index: u64) -> Result<Value, String> {
    trusted_audit_reader(&window)?;
    owner_request_async(window, "admin_full_audit_record", json!({"index": index})).await
}

#[tauri::command]
pub async fn open_admin_audit_window(window: WebviewWindow) -> Result<Value, String> {
    trusted_caller(&window)?;
    let app = window.app_handle();
    if let Some(inspector) = app.get_webview_window("admin-audit") {
        inspector
            .unminimize()
            .map_err(|_| "Full Audit inspector could not be restored".to_string())?;
        inspector
            .show()
            .map_err(|_| "Full Audit inspector could not be shown".to_string())?;
        inspector
            .set_focus()
            .map_err(|_| "Full Audit inspector could not be focused".to_string())?;
        return Ok(json!({"status": "focused"}));
    }
    WebviewWindowBuilder::new(app, "admin-audit", WebviewUrl::App("audit.html".into()))
        .title("Sylvia GM — Full Audit")
        .inner_size(1180.0, 820.0)
        .min_inner_size(760.0, 520.0)
        .build()
        .map_err(|_| "Full Audit inspector could not be opened".to_string())?;
    Ok(json!({"status": "opened"}))
}

#[tauri::command]
pub async fn set_admin_full_audit(window: WebviewWindow, enabled: bool) -> Result<Value, String> {
    let result = owner_call_async(
        window.clone(),
        "set_admin_full_audit",
        json!({"enabled": enabled}),
    )
    .await?;
    let _ = window
        .app_handle()
        .emit_to("admin-audit", "admin-full-audit-changed", result.clone());
    Ok(result)
}

#[tauri::command]
pub async fn record_local_fault(
    window: WebviewWindow,
    category: String,
    delta: u32,
) -> Result<Value, String> {
    trusted_caller(&window)?;
    owner_call_async(
        window,
        "record_local_fault",
        json!({"category": category, "delta": delta}),
    )
    .await
}

#[tauri::command]
pub async fn preview_local_report(
    window: WebviewWindow,
    kind: String,
    reproduction: String,
    feedback: String,
) -> Result<Value, String> {
    trusted_caller(&window)?;
    owner_call_async(
        window,
        "preview_local_report",
        json!({
            "kind": kind, "reproduction": reproduction, "feedback": feedback,
        }),
    )
    .await
}

#[tauri::command]
pub async fn cancel_local_report(window: WebviewWindow, preview_id: String) -> Result<Value, String> {
    trusted_caller(&window)?;
    owner_call_async(
        window,
        "cancel_local_report",
        json!({"preview_id": preview_id}),
    )
    .await
}

#[tauri::command]
pub async fn save_local_report(window: WebviewWindow, preview_id: String) -> Result<Value, String> {
    trusted_caller(&window)?;
    let Some(destination) = file_dialog(&window)
        .add_filter("Sylvia local report JSON", &["json"])
        .set_file_name("sylvia-local-report.json")
        .save_file()
        .await
    else {
        owner_call_async(
            window,
            "cancel_local_report",
            json!({"preview_id": preview_id}),
        )
        .await?;
        return Ok(json!({"status": "cancelled"}));
    };
    owner_call_async(
        window,
        "save_local_report",
        json!({
            "preview_id": preview_id, "destination_path": destination.path().to_string_lossy(),
        }),
    )
    .await
}

#[tauri::command]
pub async fn export_admin_audit_file(window: WebviewWindow) -> Result<Value, String> {
    trusted_caller(&window)?;
    // Audit has a passive spoilers notice; only the ordinary save chooser is needed here.
    let Some(destination) = file_dialog(&window)
        .add_filter("Sylvia GM Audit JSON", &["json"])
        .set_file_name("sylvia-gm-admin-audit.json")
        .save_file()
        .await
    else {
        return Ok(json!({"status": "cancelled"}));
    };
    let export = owner_call_async(
        window,
        "export_admin_full_audit",
        json!({"destination_path": destination.path().to_string_lossy()}),
    )
    .await?;
    Ok(json!({
        "status": "exported",
        "file_name": destination.file_name(),
        "trace_count": export.get("trace_count"),
        "bytes": export.get("bytes"),
    }))
}
