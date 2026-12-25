use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use tauri::webview::PageLoadEvent;
use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

mod commands;
mod desktop_storage;
mod desktop_update;
mod desktop_update_process;
mod dictation;
mod exports;
mod instance_policy;
mod owner_bridge;
#[cfg(all(test, windows))]
mod owner_shutdown_tests;
mod panel_drag;
mod panel_windows;
mod splash;
mod startup;
mod trust;
use commands::updates::{desktop_update_start_arguments, DesktopUpdateLaunch};
pub use owner_bridge::OwnerBridge;
use owner_bridge::{OWNER_CLOSE_NO_ACK, OWNER_CLOSE_PENDING, OWNER_CLOSE_PIPE_CLOSED};
use panel_windows::PanelWindows;

// Declared, not read from the version; `cargo xtask check-release source` holds it to the owner's.
const RELEASE_CHANNEL: &str = "alpha";

/// The owner the checkout's workspace builds (`cargo build -p sylvia-owner`). Development builds
/// only: the shipped desktop always starts its bundled owner.
#[cfg(debug_assertions)]
pub fn development_rust_owner() -> Result<PathBuf, String> {
    Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| "Sylvia GM repository root is unavailable".to_string())?
        .join("target")
        .join("debug")
        .join(owner_bridge::OWNER_EXECUTABLE))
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
        let root =
            std::env::temp_dir().join(format!("sylvia-rust-owner-switch-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let bridge = OwnerBridge::spawn_default(&root.join("authority.sqlite3"), false, None);
        let bridge = bridge.expect("the development build starts the Rust owner");
        assert_eq!(bridge.request("campaign_index", json!({})).unwrap(), json!([]));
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

/// What a message box says and asks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BoxKind {
    Error,
    Information,
    /// Yes or No.
    Question,
}

/// Shows a message box and waits until it is dismissed. A question returns `true` for Yes.
///
/// On Linux a dialog is drawn by the GTK main loop. `rfd` queues its dialogs for that loop, so
/// a blocking box asked for on the thread that runs the loop would wait for itself and never
/// appear. On that thread the box is shown directly with GTK, which runs the loop while the
/// box is open. Every other caller, and every other platform, uses `rfd`.
fn message_box(kind: BoxKind, title: &str, description: impl Into<String>) -> bool {
    let description = description.into();
    #[cfg(target_os = "linux")]
    if gtk::is_initialized_main_thread() {
        use gtk::prelude::*;
        let (message_type, buttons) = match kind {
            BoxKind::Error => (gtk::MessageType::Error, gtk::ButtonsType::Ok),
            BoxKind::Information => (gtk::MessageType::Info, gtk::ButtonsType::Ok),
            BoxKind::Question => (gtk::MessageType::Question, gtk::ButtonsType::YesNo),
        };
        let dialog = gtk::MessageDialog::new(
            None::<&gtk::Window>,
            gtk::DialogFlags::MODAL,
            message_type,
            buttons,
            title,
        );
        dialog.set_title(title);
        dialog.set_secondary_text(Some(&description));
        let response = dialog.run();
        dialog.hide();
        // SAFETY: the dialog was created here, on the GTK thread, and is not used again.
        unsafe { dialog.destroy() };
        while gtk::events_pending() {
            gtk::main_iteration();
        }
        return response == gtk::ResponseType::Yes;
    }
    let (level, buttons) = match kind {
        BoxKind::Error => (rfd::MessageLevel::Error, rfd::MessageButtons::Ok),
        BoxKind::Information => (rfd::MessageLevel::Info, rfd::MessageButtons::Ok),
        BoxKind::Question => (rfd::MessageLevel::Warning, rfd::MessageButtons::YesNo),
    };
    rfd::MessageDialog::new()
        .set_title(title)
        .set_description(description)
        .set_level(level)
        .set_buttons(buttons)
        .show()
        == rfd::MessageDialogResult::Yes
}

/// Shows an error box and waits until it is dismissed.
fn error_box(title: &str, description: impl Into<String>) {
    message_box(BoxKind::Error, title, description);
}

/// A second start of a copy that is already open: bring its window forward, or say so.
fn already_open() {
    if !instance_policy::focus_running_copy() {
        message_box(BoxKind::Information, startup::TITLE_ALREADY_OPEN, startup::ALREADY_OPEN_TEXT);
    }
}

/// How long the main window may stay hidden waiting for its page before it is shown anyway.
const MAIN_WINDOW_FALLBACK: std::time::Duration = std::time::Duration::from_secs(30);

/// Shows the main window. Once its page has loaded, the "Starting Sylvia…" window stays up until the
/// page has painted (`main_window_painted`), and then closes; with no page after
/// `MAIN_WINDOW_FALLBACK` it closes at once.
fn reveal_main_window(app: &tauri::AppHandle, window: &tauri::WebviewWindow, page_loaded: bool) {
    if !window.is_visible().unwrap_or(true) {
        let _ = window.show();
        let _ = window.set_focus();
    }
    if page_loaded {
        splash::main_window_loaded(app);
    } else {
        splash::close(app);
    }
}

/// The main window's page has painted its first frame: the "Starting Sylvia…" window can close.
/// Other windows' signals are ignored.
#[tauri::command]
fn main_window_painted(app: tauri::AppHandle, window: tauri::WebviewWindow) {
    if window.label() == "main" {
        splash::main_window_painted(&app);
    }
}

/// The exit code of the exit request the app last let through. Tauri's runtime ends its event loop with
/// `ControlFlow::Exit`, which exits the process with 0 and loses the code passed to `AppHandle::exit`
/// (1 after "owner close failed"), so `RunEvent::Exit` applies it.
static GRANTED_EXIT_CODE: AtomicI32 = AtomicI32::new(0);

pub fn run() {
    let portable = match std::env::current_exe()
        .map_err(|error| format!("Sylvia GM executable path is unavailable: {error}"))
        .and_then(|executable| desktop_storage::portable_data(&executable))
    {
        Ok(portable) => portable,
        Err(error) => {
            error_box("Sylvia GM - storage unavailable", error);
            return;
        }
    };
    // An installation without its owner (an interrupted install, or the program started from
    // inside its ZIP) says so before anything is written anywhere.
    if let Some((folder, owner, resources)) = OwnerBridge::bundled_owner_program(portable.is_some()) {
        if let Some(missing) = startup::missing_installation_part(&folder, &owner, resources) {
            error_box(
                startup::TITLE_INSTALLATION_INCOMPLETE,
                startup::installation_incomplete_text(&folder, &missing),
            );
            std::process::exit(1);
        }
    }
    let explicit_database = std::env::var_os("SYLVIA_GM_AUTHORITY_DATABASE");
    // A portable copy's data folder is known now. When a running copy holds it, this is a second
    // start of that copy: bring it forward instead of starting another.
    if portable.is_some() || explicit_database.is_some() {
        let selected = desktop_storage::database_path(portable.as_deref(), explicit_database.clone(), || {
            Err("installed data is not selected here".into())
        });
        if selected.is_ok_and(|database| startup::owner_lock_held(&database)) {
            already_open();
            return;
        }
    }
    if let Some(data) = &portable {
        if let Err(error) = desktop_storage::configure_portable(data) {
            error_box("Sylvia GM - storage unavailable", error);
            return;
        }
    }
    let mut builder = tauri::Builder::default();
    if instance_policy::use_installed_focus(portable.is_some(), explicit_database.is_some()) {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _arguments, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            } else {
                splash::focus(app);
            }
        }));
    }
    builder
        .manage(PanelWindows::default())
        .manage(panel_drag::PanelDrags::default())
        .manage(exports::Exports::default())
        .setup(move |app| {
            let handle = app.handle().clone();
            let database = desktop_storage::database_path(portable.as_deref(), explicit_database, || {
                app.path().app_local_data_dir().map_err(|error| error.to_string())
            });
            let database = match database {
                Ok(database) => database,
                Err(error) => {
                    error_box("Sylvia GM - storage unavailable", error);
                    handle.exit(1);
                    return Ok(());
                }
            };
            let data = database.parent().map(Path::to_path_buf).unwrap_or_default();
            if let Err(error) = desktop_storage::create_data_directory(&data) {
                error_box(
                    startup::TITLE_DATA_UNAVAILABLE,
                    startup::data_refused_text(&data, Some(&error.to_string())),
                );
                handle.exit(1);
                return Ok(());
            }
            app.manage(dictation::Dictation::new(data.join("dictation-models/base-ebe41f70")));
            let startup =
                match desktop_update_start_arguments(&std::env::args_os().skip(1).collect::<Vec<_>>()) {
                    Ok(startup) => startup,
                    Err(error) => {
                        error_box("Sylvia GM - update restart unavailable", error);
                        handle.exit(1);
                        return Ok(());
                    }
                };
            // The owner starts off the main thread, so the starting window shows and the event
            // loop keeps running until the main window opens. With no database yet this is the
            // first start on this computer, which takes longest; the window says so.
            splash::show(&handle, !database.is_file());
            let portable = portable.is_some();
            std::thread::Builder::new()
                .name("sylvia-gm-owner-start".into())
                .spawn(move || start_owner(handle, database, data, portable, startup))?;
            Ok(())
        })
        .invoke_handler(invoke_handler())
        .build(tauri::generate_context!())
        .expect("error while building Sylvia GM")
        .run(on_run_event);
}

/// Starts the owner, then opens the main window on the main thread; or, when the owner can't
/// start, says why and exits.
fn start_owner(
    app: tauri::AppHandle,
    database: PathBuf,
    data: PathBuf,
    portable: bool,
    startup: Option<serde_json::Value>,
) {
    match OwnerBridge::spawn_default(&database, portable, startup.clone()) {
        Ok(bridge) => {
            let main_app = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Err(error) = open_main_window(&main_app, bridge, data, portable, startup) {
                    splash::close(&main_app);
                    error_box(
                        "Sylvia GM - window unavailable",
                        format!("Sylvia could not open its window: {error}"),
                    );
                    main_app.exit(1);
                }
            });
        }
        Err(error) => {
            let interrupted = startup.is_some() || data.join(".application-updates/current.json").is_file();
            let refused = startup::refused_drive(&error);
            let failure = startup::classify_start_failure(
                interrupted,
                startup::owner_lock_held(&database),
                portable,
                refused.as_ref().map(|(drive, _)| *drive),
            );
            splash::close(&app);
            match failure {
                startup::StartFailure::AlreadyOpen => {
                    already_open();
                    app.exit(0);
                    return;
                }
                startup::StartFailure::DataInUse => {
                    error_box(startup::TITLE_DATA_IN_USE, startup::data_in_use_text(&data));
                }
                startup::StartFailure::UpdateRepair => {
                    error_box(startup::TITLE_UPDATE_REPAIR, startup::UPDATE_REPAIR_TEXT);
                }
                startup::StartFailure::DriveRefused(drive) => {
                    let filesystem = refused.and_then(|(_, filesystem)| filesystem);
                    error_box(
                        startup::TITLE_DATA_UNAVAILABLE,
                        startup::drive_refused_text(&data, drive, filesystem.as_deref(), portable),
                    );
                }
                startup::StartFailure::DataRefused if startup::newer_data_refused(&error) => {
                    error_box(startup::TITLE_NEWER_DATA, startup::newer_data_text(&data));
                }
                startup::StartFailure::DataRefused => {
                    error_box(startup::TITLE_DATA_UNAVAILABLE, startup::data_refused_text(&data, None));
                }
            }
            app.exit(1);
        }
    }
}

/// The main window, after the owner's handshake: sized to fit its screen, hidden until its
/// page has loaded, then shown; the "Starting Sylvia…" window closes once the page has painted.
fn open_main_window(
    app: &tauri::AppHandle,
    bridge: OwnerBridge,
    data: PathBuf,
    portable: bool,
    startup: Option<serde_json::Value>,
) -> Result<(), Box<dyn std::error::Error>> {
    let recovery_only = bridge.recovery_only;
    app.manage(bridge);
    // Retain the distribution that selected this launch's data root.
    let application = std::env::current_exe()?;
    app.manage(DesktopUpdateLaunch {
        portable,
        startup,
        data,
        live: application
            .parent()
            .ok_or_else(|| std::io::Error::other("Application root unavailable"))?
            .into(),
        applying: AtomicBool::new(false),
    });
    let work_area = app.primary_monitor().ok().flatten().map(|monitor| {
        let scale = monitor.scale_factor();
        let area = monitor.work_area();
        (f64::from(area.size.width) / scale, f64::from(area.size.height) / scale)
    });
    let first = startup::first_window(work_area);
    let loaded_app = app.clone();
    let main = WebviewWindowBuilder::new(
        app,
        "main",
        WebviewUrl::App(if recovery_only { "update-recovery.html" } else { "app.html" }.into()),
    )
    .title(exports::MAIN_TITLE)
    .inner_size(first.width, first.height)
    .min_inner_size(first.min_width, first.min_height)
    .maximized(first.maximized)
    .center()
    .visible(false)
    .disable_drag_drop_handler()
    .on_page_load(move |window, payload| {
        if payload.event() == PageLoadEvent::Finished {
            reveal_main_window(&loaded_app, &window, true);
        }
    })
    .build()?;
    // A page that never reports its load still gets its window shown.
    let fallback_app = app.clone();
    std::thread::Builder::new().name("sylvia-gm-main-window-fallback".into()).spawn(move || {
        std::thread::sleep(MAIN_WINDOW_FALLBACK);
        if let Some(window) = fallback_app.get_webview_window("main") {
            reveal_main_window(&fallback_app, &window, false);
        }
    })?;
    let exit_notice = app
        .state::<OwnerBridge>()
        .exit_notice
        .lock()
        .map_err(|_| std::io::Error::other("Owner collection notice unavailable"))?
        .take()
        .ok_or_else(|| std::io::Error::other("Owner collection notice already taken"))?;
    let close_requested = Arc::clone(&app.state::<OwnerBridge>().close_requested);
    let exit_app = app.clone();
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
    let panel_app = app.clone();
    main.on_window_event(move |event| {
        if let tauri::WindowEvent::CloseRequested { api, .. } = event {
            if panel_app.state::<DesktopUpdateLaunch>().applying.load(Ordering::Acquire) {
                api.prevent_close();
                let _ = panel_app.emit("desktop_update_close_blocked", json!({}));
                return;
            }
            // An export still being saved: offer to close once it is.
            let exports = panel_app.state::<exports::Exports>();
            if let Some(file_name) = exports.running() {
                api.prevent_close();
                let title = if message_box(
                    BoxKind::Question,
                    "Sylvia GM - export still being saved",
                    exports::close_question(&file_name),
                ) {
                    if exports.close_when_saved() {
                        // It finished while the question was open.
                        let app = panel_app.clone();
                        let _ = panel_app.run_on_main_thread(move || {
                            if let Some(window) = app.get_webview_window("main") {
                                let _ = window.close();
                            }
                        });
                        return;
                    }
                    exports::WAITING_TITLE
                } else {
                    exports.keep_open();
                    exports::MAIN_TITLE
                };
                if let Some(window) = panel_app.get_webview_window("main") {
                    let _ = window.set_title(title);
                }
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
}

fn invoke_handler() -> impl Fn(tauri::ipc::Invoke<tauri::Wry>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        main_window_painted,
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
        commands::campaigns::saved_lorebook,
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
        commands::sessions::player_projection_update,
        commands::sessions::cancel_display_load,
        commands::panels::campaign_panels,
        commands::panels::campaign_portraits,
        commands::panels::portrait_image,
        commands::panels::display_changes,
        commands::panels::action_sequence,
        commands::panels::compose_action_sequence,
        commands::panels::execute_action_sequence,
        commands::panels::player_options,
        commands::panels::player_action_availability,
        commands::panels::execute_panel_action,
        commands::panels::preview_panel_action,
        commands::panels::panel_action_receipt,
        commands::panels::execute_player_action,
        commands::panels::preview_player_action,
        commands::panels::resolve_mechanics_choice,
        commands::panels::set_mechanics_choice_aside,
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
        commands::repairs::start_campaign_repair,
        commands::repairs::campaign_repair_review,
        commands::repairs::cancel_campaign_repair,
        commands::repairs::apply_campaign_repair,
        commands::repairs::campaign_file_repair_offer,
        commands::repairs::start_campaign_file_repair,
        commands::repairs::apply_campaign_file_repair,
        commands::repairs::list_repair_backups,
        commands::repairs::restore_repair_backup,
        commands::repairs::delete_repair_backup,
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
        commands::builder::one_prompt_build_status,
        commands::builder::adopt_proposed_characters,
        commands::campaigns::confirm_new_campaign,
        commands::campaigns::begin_campaign_construction,
        commands::campaigns::finalize_campaign_construction,
        commands::sessions::start_dm_session,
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
    ]
}

fn on_run_event(app: &tauri::AppHandle, event: tauri::RunEvent) {
    // A failed or pending close retains the desktop and its positively owned job.
    if let tauri::RunEvent::ExitRequested { api, code, .. } = &event {
        // Before the owner started (start-up failed and said why) there is nothing to close.
        let Some(owner) = app.try_state::<OwnerBridge>() else {
            GRANTED_EXIT_CODE.store(code.unwrap_or(0), Ordering::Release);
            return;
        };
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
                    if error != OWNER_CLOSE_NO_ACK {
                        owner.close_requested.store(false, Ordering::Release);
                    }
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
        splash::close(app);
        if let Some(dictation) = app.try_state::<dictation::Dictation>() {
            dictation.close();
        }
        if let Some(owner) = app.try_state::<OwnerBridge>() {
            let _ = owner.poll_owner_exit();
        }
        let granted = GRANTED_EXIT_CODE.load(Ordering::Acquire);
        if granted != 0 {
            // Tauri would finish with exit code 0 after this callback: do its cleanup and keep the code.
            app.cleanup_before_exit();
            std::process::exit(granted);
        }
    }
}
