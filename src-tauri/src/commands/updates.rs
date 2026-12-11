//! Host commands: the application's version and the desktop update.

use crate::owner_bridge::{owner_request_async, OwnerBridge};
use crate::trust::{trusted_caller, trusted_recovery_caller};
use crate::{desktop_update, dictation};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{Manager, WebviewWindow};

pub(crate) struct DesktopUpdateLaunch {
    pub(crate) portable: bool,
    pub(crate) startup: Option<Value>,
    pub(crate) data: PathBuf,
    pub(crate) live: PathBuf,
    pub(crate) applying: AtomicBool,
}

pub(crate) fn desktop_update_start_arguments(
    arguments: &[std::ffi::OsString],
) -> Result<Option<Value>, String> {
    let is_start = |part: &std::ffi::OsString| {
        part == "--sylvia-update-start" || part == "--sylvia-update-recovery-start"
    };
    if !arguments.iter().any(is_start) {
        return Ok(None);
    }
    if arguments.len() != 4 || !is_start(&arguments[0]) {
        return Err("The update restart arguments are incomplete".into());
    }
    let mut ids = Vec::new();
    for part in &arguments[1..] {
        let value = part.to_str().ok_or("The update restart identity is invalid")?;
        if value.len() != 32 || !value.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return Err("The update restart identity is invalid".into());
        }
        ids.push(value);
    }
    let mut request = json!({"operation_id": ids[0], "attempt": ids[1], "nonce": ids[2]});
    if arguments[0] == "--sylvia-update-recovery-start" {
        request["recovery"] = Value::Bool(true);
    }
    Ok(Some(request))
}

// Captured on the private launch pipe, never from renderer paths or per-request retargeting.
pub(crate) fn desktop_update_launch_context(
    application: &Path,
    database: &Path,
    portable: bool,
) -> Result<Value, String> {
    let app_root =
        application.parent().ok_or_else(|| "Sylvia GM application folder is unavailable".to_string())?;
    let data_root = database.parent().ok_or_else(|| "Sylvia GM data folder is unavailable".to_string())?;
    if !app_root.is_absolute() || !data_root.is_absolute() {
        return Err("Sylvia GM update folders must be absolute".to_string());
    }
    Ok(json!({
        "live": app_root,
        "data_root": data_root,
        "version": env!("CARGO_PKG_VERSION"),
        "target": format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        "distribution": if portable { "portable" } else { "installed" },
    }))
}

pub(crate) fn application_info_projection() -> Value {
    json!({
        "product_name": "Sylvia GM",
        "version": env!("CARGO_PKG_VERSION"),
        "release_channel": crate::RELEASE_CHANNEL,
        "signing_status": "unsigned",
        // Lets the page word the few sentences that name the operating system.
        "platform": std::env::consts::OS,
    })
}

#[tauri::command]
pub fn application_info(window: WebviewWindow) -> Result<Value, String> {
    trusted_caller(&window)?;
    Ok(application_info_projection())
}

// Only the native host supplies version, architecture and distribution. The renderer
// can select an operation ID but cannot select an artifact, URL, key, path or command.
pub(crate) async fn desktop_update_call(
    window: WebviewWindow,
    action: &'static str,
    operation_id: Option<String>,
) -> Result<Value, String> {
    trusted_caller(&window)?;
    if window.label() != "main" {
        return Err("Application updates are available from the main Settings window".into());
    }
    let portable = window.state::<DesktopUpdateLaunch>().portable;
    let mut params = json!({ "host": {
        "version": env!("CARGO_PKG_VERSION"),
        "target": format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        "distribution": if portable { "portable" } else { "installed" },
    }});
    if let Some(identity) = operation_id {
        params["operation_id"] = Value::String(identity);
    }
    owner_request_async(window, action, params).await
}

#[tauri::command]
pub async fn desktop_update_state(window: WebviewWindow) -> Result<Value, String> {
    desktop_update_call(window, "desktop_update_state", None).await
}

#[tauri::command]
pub async fn desktop_update_check(window: WebviewWindow) -> Result<Value, String> {
    desktop_update_call(window, "desktop_update_check", None).await
}

#[tauri::command]
pub async fn desktop_update_download(window: WebviewWindow, operation_id: String) -> Result<Value, String> {
    desktop_update_call(window, "desktop_update_download", Some(operation_id)).await
}

#[tauri::command]
pub async fn desktop_update_cancel(window: WebviewWindow, operation_id: String) -> Result<Value, String> {
    desktop_update_call(window, "desktop_update_cancel", Some(operation_id)).await
}

#[tauri::command]
pub async fn desktop_update_defer(window: WebviewWindow, operation_id: String) -> Result<Value, String> {
    desktop_update_call(window, "desktop_update_defer", Some(operation_id)).await
}

#[tauri::command]
pub fn desktop_update_startup_state(window: WebviewWindow) -> Result<Value, String> {
    trusted_caller(&window)?;
    if window.label() != "main" {
        return Err("Only the main window confirms application startup".into());
    }
    let launch = window.state::<DesktopUpdateLaunch>();
    Ok(json!({"pending": launch.startup.is_some(),
              "operation_id": launch.startup.as_ref().and_then(|start| start.get("operation_id"))}))
}

#[tauri::command]
pub async fn desktop_update_confirm_startup(window: WebviewWindow) -> Result<Value, String> {
    trusted_caller(&window)?;
    if window.label() != "main" {
        return Err("Only the main window confirms application startup".into());
    }
    if window.state::<DesktopUpdateLaunch>().startup.is_none() {
        return Ok(json!({"status": "ordinary_startup"}));
    }
    desktop_update_call(window, "desktop_update_confirm_startup", None).await
}

pub(crate) fn desktop_update_host(portable: bool) -> Value {
    json!({"version": env!("CARGO_PKG_VERSION"),
           "target": format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
           "distribution": if portable { "portable" } else { "installed" }})
}

pub(crate) fn install_desktop_update(app: &tauri::AppHandle, identity: &str) -> Result<Value, String> {
    if !desktop_update::valid_id(identity) {
        return Err("Invalid update operation".into());
    }
    let launch = app.state::<DesktopUpdateLaunch>();
    let bridge = app.state::<OwnerBridge>();
    let host = desktop_update_host(launch.portable);
    let state = bridge.request("desktop_update_state", json!({"host": host}))?;
    // This remains false until the complete installed/portable lifecycle is qualified.
    // A renderer cannot enable apply by invoking the native command directly.
    if state.get("can_apply") != Some(&Value::Bool(true))
        || state.get("operation_id").and_then(Value::as_str) != Some(identity)
    {
        return Err("Application update installation is unavailable in this build".into());
    }
    if launch.applying.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return Err("Another update restart is already preparing".into());
    }
    let mut reserved = false;
    let result = (|| {
        bridge.request("desktop_update_reserve", json!({"operation_id": identity}))?;
        reserved = true;
        app.state::<dictation::Dictation>().park_for_update()?;
        bridge.request("desktop_update_prepare", json!({"host": host, "operation_id": identity}))?;
        loop {
            let status = bridge.request("desktop_update_state", json!({"host": host}))?;
            if status.get("operation_id").and_then(Value::as_str) != Some(identity) {
                return Err("The update selection changed during preparation".into());
            }
            if status.get("busy") != Some(&Value::Bool(true)) {
                if status.get("phase").and_then(Value::as_str) != Some("prepared") {
                    return Err("Update preparation failed; the current application is retained".into());
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let metadata =
            bridge.request("desktop_update_handoff", json!({"host": host, "operation_id": identity}))?;
        let spec = desktop_update::HelperSpec::from_prepared(
            &launch.data,
            &launch.live,
            launch.portable,
            &metadata,
        )?;
        if spec.operation != identity {
            return Err("The prepared update operation changed".into());
        }
        let helper = {
            let owner = bridge.child.lock().map_err(|_| "The owned authority handle is unavailable")?;
            desktop_update::Handoff::spawn(spec, &owner)?
        };
        // The helper is ready but cannot apply until this explicit commit. A rejected
        // shutdown closes its input by Drop, leaving application files untouched.
        bridge.shutdown_for_update(identity)?;
        let _committed_helper = helper.commit()?;
        app.exit(0); // All webviews belong to this desktop; the helper waits for its exact handle.
        Ok(json!({"status": "closing"}))
    })();
    if result.is_err() {
        launch.applying.store(false, Ordering::Release);
        if bridge.closed.load(Ordering::Acquire) {
            // Lost pipe contact is not proof of a clean process exit. Keep editing
            // frozen; the helper's retained handles still govern any replacement.
            return Ok(json!({"status": "owner_unavailable"}));
        }
        if reserved {
            let _ = bridge.request("desktop_update_abort", json!({"operation_id": identity}));
        }
        app.state::<dictation::Dictation>().resume_after_update_abort();
    }
    result
}

#[tauri::command]
pub async fn desktop_update_install(window: WebviewWindow, operation_id: String) -> Result<Value, String> {
    trusted_caller(&window)?;
    if window.label() != "main" {
        return Err("Application updates are available from the main Settings window".into());
    }
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || install_desktop_update(&app, &operation_id))
        .await
        .map_err(|_| "The native update worker could not complete".to_string())?
}

#[tauri::command]
pub async fn desktop_update_recovery_state(window: WebviewWindow) -> Result<Value, String> {
    trusted_recovery_caller(&window)?;
    let host = desktop_update_host(window.state::<DesktopUpdateLaunch>().portable);
    owner_request_async(window, "desktop_update_recovery_state", json!({"host": host})).await
}

pub(crate) fn recover_desktop_update(
    app: &tauri::AppHandle,
    identity: &str,
    choice: &str,
    restart_nonce: Option<&str>,
) -> Result<Value, String> {
    if !desktop_update::valid_id(identity)
        || !["keep", "restore"].contains(&choice)
        || restart_nonce.is_some_and(|nonce| !desktop_update::valid_id(nonce))
    {
        return Err("The recovery choice is invalid".into());
    }
    let bridge = app.state::<OwnerBridge>();
    if !bridge.recovery_only {
        return Err("This window is not in update recovery".into());
    }
    let launch = app.state::<DesktopUpdateLaunch>();
    let host = desktop_update_host(launch.portable);
    let status = bridge.request("desktop_update_recovery_state", json!({"host": host}))?;
    if status.get("can_recover") != Some(&Value::Bool(true))
        || status.get("operation_id").and_then(Value::as_str) != Some(identity)
        || (choice == "keep" && status.get("can_keep_data") != Some(&Value::Bool(true)))
        || status.get("restart_nonce").and_then(Value::as_str) != restart_nonce
    {
        return Err("Automatic recovery is unavailable for this selection".into());
    }
    if launch.applying.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return Err("Another recovery is already preparing".into());
    }
    let result = (|| {
        let metadata = bridge.request(
            "desktop_update_recovery_handoff",
            json!({
                "host": host, "operation_id": identity, "choice": choice, "restart_nonce": restart_nonce,
            }),
        )?;
        let spec = desktop_update::HelperSpec::from_recovery(
            &launch.data,
            &launch.live,
            launch.portable,
            &metadata,
        )?;
        if spec.operation != identity {
            return Err("The recovery selection changed".into());
        }
        let helper = {
            let owner = bridge.child.lock().map_err(|_| "The owned recovery handle is unavailable")?;
            desktop_update::Handoff::spawn_recovery(spec, &owner, choice)?
        };
        bridge.shutdown_for_recovery()?;
        let _committed_helper = helper.commit()?;
        app.exit(0);
        Ok(json!({"status": "closing"}))
    })();
    if result.is_err() {
        launch.applying.store(false, Ordering::Release);
        if bridge.closed.load(Ordering::Acquire) {
            return Ok(json!({"status": "owner_unavailable"}));
        }
    }
    result
}

#[tauri::command]
pub async fn desktop_update_recover(
    window: WebviewWindow,
    operation_id: String,
    choice: String,
    restart_nonce: Option<String>,
) -> Result<Value, String> {
    trusted_recovery_caller(&window)?;
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        recover_desktop_update(&app, &operation_id, &choice, restart_nonce.as_deref())
    })
    .await
    .map_err(|_| "The native recovery worker could not complete".to_string())?
}
