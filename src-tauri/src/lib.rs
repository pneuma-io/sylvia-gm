use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

mod desktop_storage;
mod desktop_update;
mod desktop_update_process;
mod dictation;
mod instance_policy;
mod panel_drag;
mod panel_windows;
mod commands;
mod owner_bridge;
mod trust;
#[cfg(all(test, windows))]
mod owner_shutdown_tests;
use panel_windows::PanelWindows;
use commands::updates::{desktop_update_start_arguments, DesktopUpdateLaunch};
pub use owner_bridge::OwnerBridge;
use owner_bridge::{OWNER_CLOSE_NO_ACK, OWNER_CLOSE_PENDING, OWNER_CLOSE_PIPE_CLOSED, OWNER_EXECUTABLE};

// The release channel is declared, not read from the version. It must match
// RELEASE_CHANNEL in crates/sylvia-owner/src/desktop_update/manifest.rs; the release version check
// (`cargo xtask check-release source`) compares them.
const RELEASE_CHANNEL: &str = "alpha";

/// The Rust port's owner as the checkout's Cargo workspace builds it
/// (`cargo build -p sylvia-owner` at the repository root). Development builds only: a release
/// build never contains it, so the shipped desktop always starts its bundled owner.
#[cfg(debug_assertions)]
pub fn development_rust_owner() -> Result<PathBuf, String> {
    Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| "Sylvia GM repository root is unavailable".to_string())?
        .join("target")
        .join("debug")
        .join(OWNER_EXECUTABLE))
}

#[cfg(test)]
mod rust_owner_switch_tests {
    use super::{development_rust_owner, OwnerBridge};
    use serde_json::json;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    #[test]
    #[ignore = "needs the Rust owner: cargo build -p sylvia-owner at the repository root"]
    fn a_development_build_starts_the_rust_owner() {
        assert!(development_rust_owner().unwrap().is_file(), "build the Rust owner first");
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("sylvia-rust-owner-switch-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let bridge = OwnerBridge::spawn_default(&root.join("authority.sqlite3"), false, None);
        let bridge = bridge.expect("the development build starts the Rust owner");
        assert_eq!(bridge.request("campaign_index", json!({})).unwrap(), json!([]));
        // Every owner command is ported, so the Rust owner answers this one too.
        assert!(bridge.request("package_candidates", json!({})).is_ok());
        let deadline = Instant::now() + Duration::from_secs(8);
        while let Err(error) = bridge.shutdown() {
            assert!(Instant::now() < deadline, "owner was not collected: {error}");
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(bridge);
        std::fs::remove_dir_all(&root).unwrap();
    }
}

/// Shows an error box and waits until it is dismissed.
///
/// On Linux a dialog is drawn by the GTK main loop. `rfd` queues its dialogs for that loop, so
/// a blocking box asked for on the thread that runs the loop would wait for itself and never
/// appear. On that thread the box is shown directly with GTK, which runs the loop while the
/// box is open. Every other caller, and every other platform, uses `rfd`.
fn error_box(title: &str, description: impl Into<String>) {
    let description = description.into();
    #[cfg(target_os = "linux")]
    if gtk::is_initialized_main_thread() {
        use gtk::prelude::*;
        let dialog = gtk::MessageDialog::new(
            None::<&gtk::Window>,
            gtk::DialogFlags::MODAL,
            gtk::MessageType::Error,
            gtk::ButtonsType::Ok,
            title,
        );
        dialog.set_title(title);
        dialog.set_secondary_text(Some(&description));
        dialog.run();
        dialog.hide();
        // SAFETY: the dialog was created here, on the GTK thread, and is not used again.
        unsafe { dialog.destroy() };
        while gtk::events_pending() {
            gtk::main_iteration();
        }
        return;
    }
    rfd::MessageDialog::new()
        .set_title(title)
        .set_description(description)
        .set_level(rfd::MessageLevel::Error)
        .show();
}

/// The exit code of the exit request the app last let through. Tauri's runtime ends its event loop with
/// `ControlFlow::Exit`, which exits the process with 0, so a code passed to `AppHandle::exit` (1 after
/// "owner close failed") was lost; `RunEvent::Exit` applies it instead.
static GRANTED_EXIT_CODE: AtomicI32 = AtomicI32::new(0);

pub fn run() {
    let portable = std::env::current_exe()
        .map_err(|error| format!("Sylvia GM executable path is unavailable: {error}"))
        .and_then(|executable| desktop_storage::portable_data(&executable))
        .and_then(|portable| {
            if let Some(data) = &portable {
                desktop_storage::configure_portable(data)?;
            }
            Ok(portable)
        });
    let portable = match portable {
        Ok(portable) => portable,
        Err(error) => {
            error_box("Sylvia GM - storage unavailable", error);
            return;
        }
    };
    let explicit_database = std::env::var_os("SYLVIA_GM_AUTHORITY_DATABASE");
    let mut builder = tauri::Builder::default();
    if instance_policy::use_installed_focus(portable.is_some(), explicit_database.is_some()) {
        builder = builder.plugin(tauri_plugin_single_instance::init(
            |app, _arguments, _cwd| {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.unminimize();
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            },
        ));
    }
    builder
        .manage(PanelWindows::default())
        .manage(panel_drag::PanelDrags::default())
        .setup(move |app| {
            let database = desktop_storage::database_path(
                portable.as_deref(),
                explicit_database,
                || {
                    app.path()
                        .app_local_data_dir()
                        .map_err(|error| error.to_string())
                },
            )
            .map_err(std::io::Error::other)?;
            if let Some(parent) = database.parent() {
                desktop_storage::create_data_directory(parent)?;
                app.manage(dictation::Dictation::new(parent.join("dictation-models/base-ebe41f70")));
            }
            let startup = desktop_update_start_arguments(&std::env::args_os().skip(1).collect::<Vec<_>>())
                .map_err(std::io::Error::other)?;
            let bridge = OwnerBridge::spawn_default(&database, portable.is_some(), startup.clone()).map_err(|error| {
                let interrupted = startup.is_some() || database.parent().map(|root| {
                    root.join(".application-updates/current.json").is_file()
                }).unwrap_or(false);
                let description = if interrupted {
                    "Sylvia could not start the update recovery component. Keep saved data and retained update files intact. Repair with the same or a newer compatible official Sylvia version. For an installed copy, use its ordinary installer. For a portable copy, replace only application files and keep isolated-data in place. Do not open an older app against migrated data; use checkpoint recovery after repairing the application."
                } else {
                    "Sylvia cannot open the selected data folder. Close any other Sylvia copy using that same folder, then try again. A different installed or portable copy keeps its own data."
                };
                error_box(
                    if interrupted { "Sylvia GM - update repair required" } else { "Sylvia GM - selected data unavailable" },
                    description,
                );
                std::io::Error::other(error)
            })?;
            let recovery_only = bridge.recovery_only;
            app.manage(bridge);
            // Retain the distribution that selected this launch's data root.
            let application = std::env::current_exe()?;
            app.manage(DesktopUpdateLaunch {
                portable: portable.is_some(), startup,
                data: database.parent().ok_or_else(|| std::io::Error::other("Data root unavailable"))?.into(),
                live: application.parent().ok_or_else(|| std::io::Error::other("Application root unavailable"))?.into(),
                applying: AtomicBool::new(false),
            });
            let main = WebviewWindowBuilder::new(app, "main", WebviewUrl::App(
                if recovery_only { "update-recovery.html" } else { "app.html" }.into(),
            ))
                .title("Sylvia GM")
                .inner_size(1400.0, 900.0)
                .min_inner_size(960.0, 640.0)
                .disable_drag_drop_handler()
                .build()?;
            let exit_notice = app.state::<OwnerBridge>().exit_notice.lock()
                .map_err(|_| std::io::Error::other("Owner collection notice unavailable"))?
                .take().ok_or_else(|| std::io::Error::other("Owner collection notice already taken"))?;
            let close_requested = Arc::clone(&app.state::<OwnerBridge>().close_requested);
            let exit_app = app.handle().clone();
            std::thread::Builder::new().name("sylvia-gm-owner-close-observer".into())
                .spawn(move || {
                    if let Ok(result) = exit_notice.recv() {
                        if close_requested.swap(false, Ordering::AcqRel) {
                            if result == Ok(0) {
                                if let Some(window) = exit_app.get_webview_window("main") { let _ = window.close(); }
                            } else {
                                error_box(
                                    "Sylvia GM - owner close failed",
                                    "The owner did not close cleanly. Keep saved campaign data and application files intact; this was not a clean shutdown.",
                                );
                                if exit_app.state::<OwnerBridge>().poll_owner_exit().ok().flatten().is_some() {
                                    exit_app.exit(1);
                                }
                            }
                        }
                    }
                })?;
            let panel_app = app.handle().clone();
            main.on_window_event(move |event| {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    if panel_app.state::<DesktopUpdateLaunch>().applying.load(Ordering::Acquire) {
                        api.prevent_close();
                        let _ = panel_app.emit("desktop_update_close_blocked", json!({}));
                        return;
                    }
                    panel_app.state::<dictation::Dictation>().close();
                    let owner = panel_app.state::<OwnerBridge>();
                    owner.close_requested.store(true, Ordering::Release);
                    if let Err(error) = owner.shutdown() {
                        match owner.poll_owner_exit() {
                            Ok(Some(0)) => {}
                            Ok(Some(_)) => {
                                api.prevent_close();
                                if owner.close_requested.swap(false, Ordering::AcqRel) {
                                    error_box("Sylvia GM - owner close failed", &error);
                                    panel_app.exit(1);
                                }
                                return;
                            }
                            _ => {
                                api.prevent_close();
                                if error == OWNER_CLOSE_PENDING || error == OWNER_CLOSE_PIPE_CLOSED {
                                    if let Some(window) = panel_app.get_webview_window("main") {
                                        let _ = window.set_title("Sylvia GM - waiting for owner cleanup");
                                    }
                                } else {
                                    if error != OWNER_CLOSE_NO_ACK { owner.close_requested.store(false, Ordering::Release); }
                                    error_box(
                                        "Sylvia GM - close not completed",
                                        format!("{error}. Sylvia is staying open because the owner has not been collected. Keep saved campaign data and application files in place."),
                                    );
                                }
                                return;
                            }
                        }
                    }
                }
                if matches!(
                    event,
                    tauri::WindowEvent::Destroyed | tauri::WindowEvent::CloseRequested { .. }
                ) {
                    panel_app.state::<dictation::Dictation>().close();
                    panel_app
                        .state::<panel_drag::PanelDrags>()
                        .cancel_window("main");
                }
                if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
                    let state = panel_app.state::<PanelWindows>();
                    let _ = panel_windows::close_all(&panel_app, &state);
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            panel_windows::sync_panel_windows,
            panel_windows::publish_panel_workspace,
            panel_windows::focus_panel_window,
            panel_windows::panel_window_message,
            panel_windows::panel_window_reply,
            panel_drag::begin_panel_drag,
            panel_drag::finish_panel_drag,
            commands::updates::application_info,
            commands::updates::desktop_update_state,
            commands::updates::desktop_update_check,
            commands::updates::desktop_update_download,
            commands::updates::desktop_update_cancel,
            commands::updates::desktop_update_defer,
            commands::updates::desktop_update_startup_state,
            commands::updates::desktop_update_confirm_startup,
            commands::updates::desktop_update_recovery_state,
            commands::updates::desktop_update_recover,
            commands::updates::desktop_update_install,
            commands::drafts::load_desktop_drafts,
            commands::drafts::save_desktop_drafts,
            commands::dictation::dictation_capabilities,
            commands::dictation::dictation_prepare,
            commands::dictation::dictation_start,
            commands::dictation::dictation_stop,
            commands::dictation::dictation_cancel,
            commands::campaigns::campaign_index,
            commands::campaigns::campaign_creation_catalog,
            commands::campaigns::campaign_sequel_context,
            commands::campaigns::preview_campaign_sequel,
            commands::campaigns::append_campaign_sequel,
            commands::campaigns::delete_reusable_library_entry,
            commands::builder::builder_chat_index,
            commands::builder::create_builder_chat,
            commands::builder::rename_builder_chat,
            commands::builder::archive_builder_chat,
            commands::builder::restore_builder_chat,
            commands::builder::delete_builder_chat,
            commands::sessions::snapshot,
            commands::sessions::display_snapshot,
            commands::sessions::player_projection,
            commands::sessions::player_projection_page,
            commands::sessions::cancel_display_load,
            commands::panels::campaign_panels,
            commands::panels::action_sequence,
            commands::panels::compose_action_sequence,
            commands::panels::execute_action_sequence,
            commands::panels::player_action_availability,
            commands::panels::execute_panel_action,
            commands::panels::preview_panel_action,
            commands::panels::panel_action_receipt,
            commands::panels::execute_player_action,
            commands::panels::preview_player_action,
            commands::panels::resolve_mechanics_choice,
            commands::sessions::session_context,
            commands::sessions::session_history_page,
            commands::sessions::inspect_provider_thinking,
            commands::sessions::steer_session,
            commands::packages::package_candidates,
            commands::packages::campaign_rules_update_options,
            commands::packages::preview_campaign_rules_update,
            commands::packages::adopt_campaign_rules_update,
            commands::packages::inspect_package_candidate,
            commands::packages::package_candidate_text,
            commands::packages::compare_package_candidates,
            commands::packages::export_package_candidate_file,
            commands::packages::export_campaign_plan_file,
            commands::sessions::submit_session_input,
            commands::sessions::interrupt_stream,
            commands::sessions::interrupt_provider_stream,
            commands::sessions::disconnect_stream,
            commands::sessions::disconnect_provider_stream,
            commands::sessions::stream_heartbeat,
            commands::sessions::provider_stream_heartbeat,
            commands::sessions::narration_attempt_status,
            commands::sessions::provider_stream_status,
            commands::sessions::retryable_interruption,
            commands::sessions::manual_retry_session,
            commands::sessions::reconnect_stream,
            commands::sessions::reconnect_provider_stream,
            commands::providers::model_choices,
            commands::providers::provider_settings,
            commands::providers::chatgpt_connection,
            commands::providers::claude_connection,
            commands::diagnostics::admin_full_audit_status,
            commands::diagnostics::admin_full_audit_record,
            commands::diagnostics::open_admin_audit_window,
            commands::diagnostics::set_admin_full_audit,
            commands::providers::discover_provider_models,
            commands::providers::open_provider_setup,
            commands::providers::detect_local_providers,
            commands::providers::validate_provider_model,
            commands::providers::save_provider_settings,
            commands::providers::remove_provider_settings,
            commands::providers::switch_session_model,
            commands::providers::switch_session_reasoning,
            commands::providers::switch_session_speed,
            commands::providers::set_default_model,
            commands::providers::set_chat_defaults,
            commands::packages::install_package,
            commands::packages::install_package_file,
            commands::builder::preview_character_card_file,
            commands::builder::confirm_character_card_import,
            commands::builder::start_import_repair,
            commands::builder::ingest_builder_sources,
            commands::campaigns::campaign_party_options,
            commands::campaigns::ready_campaign_catalog,
            commands::campaigns::start_ready_campaign,
            commands::campaigns::customize_ready_campaign,
            commands::builder::character_chat,
            commands::builder::send_character_chat_message,
            commands::campaigns::start_guided_campaign,
            commands::campaigns::create_guided_campaign_draft,
            commands::campaigns::advance_guided_campaign_draft,
            commands::campaigns::navigate_guided_campaign_draft,
            commands::campaigns::guided_campaign_contribution,
            commands::campaigns::save_reusable_campaign_plan,
            commands::builder::start_guided_creation_subflow,
            commands::builder::return_guided_creation_subflow,
            commands::campaigns::confirm_new_campaign,
            commands::campaigns::begin_campaign_construction,
            commands::campaigns::finalize_campaign_construction,
            commands::sessions::start_dm_session,
            commands::campaigns::model_guidance,
            commands::campaigns::catalog,
            commands::sessions::stop_agent_session,
            commands::sessions::resume_agent_session,
            commands::campaigns::archive_campaign,
            commands::campaigns::restore_archived_campaign,
            commands::campaigns::trash_campaign,
            commands::campaigns::restore_trashed_campaign,
            commands::campaigns::rename_campaign,
            commands::campaigns::purge_campaign,
            commands::campaigns::backup_authority,
            commands::campaigns::export_campaign,
            commands::campaigns::export_campaign_file,
            commands::campaigns::recover_campaign,
            commands::campaigns::recover_campaign_file,
            commands::diagnostics::export_admin_audit_file,
            commands::diagnostics::preview_local_report,
            commands::diagnostics::record_local_fault,
            commands::diagnostics::cancel_local_report,
            commands::diagnostics::save_local_report,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Sylvia GM")
        .run(|app, event| {
            // A failed or pending close retains the desktop and its positively owned job.
            if let tauri::RunEvent::ExitRequested { api, code, .. } = &event {
                let owner = app.state::<OwnerBridge>();
                owner.close_requested.store(true, Ordering::Release);
                let result = owner.shutdown();
                let collected = owner.poll_owner_exit().ok().flatten();
                if matches!(collected, Some(status) if status != 0) && *code != Some(1) {
                    api.prevent_exit();
                    owner.close_requested.store(false, Ordering::Release);
                    error_box(
                        "Sylvia GM - owner close failed",
                        "The owner exited unsuccessfully. Saved campaign data and application files have been retained; this was not a clean shutdown.",
                    );
                    app.exit(1);
                } else if collected.is_none() {
                    api.prevent_exit();
                    if let Err(error) = result {
                        if error == OWNER_CLOSE_PENDING || error == OWNER_CLOSE_PIPE_CLOSED {
                            if let Some(window) = app.get_webview_window("main") {
                                let _ = window.set_title("Sylvia GM - waiting for owner cleanup");
                            }
                        } else {
                            if error != OWNER_CLOSE_NO_ACK { owner.close_requested.store(false, Ordering::Release); }
                            error_box(
                                "Sylvia GM - exit not completed",
                                format!("{error}. Sylvia retains the owner and saved data; exit has been stopped."),
                            );
                        }
                    }
                } else if let Some(granted) = code {
                    GRANTED_EXIT_CODE.store(*granted, Ordering::Release);
                }
            }
            if matches!(event, tauri::RunEvent::Exit) {
                app.state::<dictation::Dictation>().close();
                let owner = app.state::<OwnerBridge>();
                let _ = owner.poll_owner_exit();
                let granted = GRANTED_EXIT_CODE.load(Ordering::Acquire);
                if granted != 0 {
                    // Tauri would finish with exit code 0 after this callback: do its cleanup and keep the code.
                    app.cleanup_before_exit();
                    std::process::exit(granted);
                }
            }
        });
}
