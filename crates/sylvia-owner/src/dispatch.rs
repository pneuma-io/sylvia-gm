//! Command dispatch: where a ported command gets its handler.
//!
//! Python's `_dispatch_selected` looks the method up in `COMMAND_REGISTRY` and calls the handler
//! with a `DispatchContext`. The Rust owner does the same through [`dispatch`]. Until a command
//! is ported it answers with the code `rust_port_pending`, which no Python owner ever returns,
//! so a comparison run shows exactly which commands are still missing.

use crate::commands::{self, Status};
pub use crate::dispatch_types::{required_text, DispatchContext, DispatchResult, Failure, PORT_PENDING};
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};

/// Answer one registry command.
pub async fn dispatch(context: &DispatchContext, method: &str, params: &JsonMap) -> DispatchResult {
    let unsupported = || Failure::protocol(format!("Unsupported owner method: {method}"));
    let Some(command) = commands::find(method) else { return Err(unsupported()) };
    // Run-loop entries have no handler; one that reaches dispatch (`renderer`) is unsupported.
    if command.topic.is_empty() {
        return Err(unsupported());
    }
    if command.status == Status::Pending {
        return Err(
            CodedError::new(PORT_PENDING, format!("The Rust owner does not answer {method} yet.")).into()
        );
    }
    // Its preflight's provider errors keep Python's provider-error reply, so it answers a
    // `Failure` itself.
    if method == "finalize_campaign_construction" {
        return commands::campaigns::construction::handle_finalize_campaign_construction(context, params)
            .await;
    }
    // A submitted turn's provider errors keep Python's provider-error reply too.
    if method == "submit_session_input" {
        return commands::sessions::run_control::handle_submit_session_input(context, params).await;
    }
    // A character's reply keeps Python's provider-error reply too.
    if method == "character_chat" {
        return commands::character_chat::handle_character_chat(context, params).await;
    }
    if method == "send_character_chat_message" {
        return commands::character_chat::handle_send_character_chat_message(context, params).await;
    }
    if method == "start_dm_session" {
        return commands::sessions::run_control::handle_start_dm_session(context, params).await;
    }
    if method == "manual_retry_session" {
        return commands::sessions::run_control::handle_manual_retry_session(context, params).await;
    }
    let handled: CodedResult<Json> = match method {
        "handshake_status" => commands::campaigns::opening::handle_handshake_status(context, params).await,
        "campaign_index" => commands::campaigns::library::handle_campaign_index(context, params).await,
        "player_projection_page" => {
            commands::campaigns::opening::handle_player_projection_page(context, params).await
        }
        "catalog" => commands::campaigns::opening::handle_catalog(context, params).await,
        "execute_action" => commands::actions::handle_execute_action(context, params).await,
        "resolve_mechanics_choice" => {
            commands::actions::handle_resolve_mechanics_choice(context, params).await
        }
        "execute_player_action" | "preview_player_action" => {
            commands::actions::handle_execute_player_action(context, params).await
        }
        "campaign_panels" => commands::actions::handle_campaign_panels(context, params).await,
        "action_sequence" => commands::actions::handle_action_sequence(context, params).await,
        "compose_action_sequence" | "execute_action_sequence" => {
            commands::actions::handle_compose_action_sequence(context, params).await
        }
        "execute_panel_action" | "preview_panel_action" | "panel_action_receipt" => {
            commands::actions::handle_execute_panel_action(context, params).await
        }
        "player_action_availability" => {
            commands::actions::handle_player_action_availability(context, params).await
        }
        "open_turn" => commands::actions::handle_open_turn(context, params).await,
        "complete_turn" => commands::actions::handle_complete_turn(context, params).await,
        "retryable_interruption" => commands::actions::handle_retryable_interruption(context, params).await,
        "confirm_new_campaign" => {
            commands::campaigns::construction::handle_confirm_new_campaign(context, params).await
        }
        "complete_campaign_construction" => {
            commands::campaigns::construction::handle_complete_campaign_construction(context, params).await
        }
        "begin_campaign_construction" => {
            commands::campaigns::construction::handle_begin_campaign_construction(context, params).await
        }
        "snapshot" | "display_snapshot" => {
            commands::campaigns::opening::handle_snapshot(context, params).await
        }
        "backup_database" => commands::campaigns::opening::handle_backup_database(context, params).await,
        "campaign_creation_catalog" => {
            commands::campaigns::guided::handle_campaign_creation_catalog(context, params).await
        }
        "ready_campaign_catalog" => {
            commands::campaigns::ready::handle_ready_campaign_catalog(context, params).await
        }
        "customize_ready_campaign" | "start_ready_campaign" => {
            commands::campaigns::ready::handle_customize_ready_campaign(context, params).await
        }
        "campaign_party_options" => {
            commands::campaigns::guided::handle_campaign_party_options(context, params).await
        }
        "advance_guided_campaign_draft" => {
            commands::campaigns::guided::handle_advance_guided_campaign_draft(context, params).await
        }
        "start_guided_campaign" => {
            commands::campaigns::guided::handle_start_guided_campaign(context, params).await
        }
        "create_guided_campaign_draft" => {
            commands::campaigns::guided::handle_create_guided_campaign_draft(context, params).await
        }
        "rename_campaign" => commands::campaigns::library::handle_rename_campaign(context, params).await,
        "archive_campaign" => commands::campaigns::library::handle_archive_campaign(context, params).await,
        "restore_archived_campaign" => {
            commands::campaigns::library::handle_restore_archived_campaign(context, params).await
        }
        "trash_campaign" => commands::campaigns::library::handle_trash_campaign(context, params).await,
        "purge_campaign" => commands::campaigns::library::handle_purge_campaign(context, params).await,
        "export_campaign_plan_file" => {
            commands::campaigns::library::handle_export_campaign_plan_file(context, params).await
        }
        "export_campaign" | "export_campaign_file" => {
            commands::campaigns::library::handle_export_campaign(context, params).await
        }
        "campaign_rules_update_options" => {
            commands::campaigns::ready::handle_campaign_rules_update_options(context, params).await
        }
        "preview_campaign_rules_update" => {
            commands::campaigns::ready::handle_preview_campaign_rules_update(context, params).await
        }
        "adopt_campaign_rules_update" => {
            commands::campaigns::ready::handle_adopt_campaign_rules_update(context, params).await
        }
        "package_candidates" => commands::packages::handle_package_candidates(context, params).await,
        "inspect_package_candidate" => {
            commands::packages::handle_inspect_package_candidate(context, params).await
        }
        "package_candidate_text" => commands::packages::handle_package_candidate_text(context, params).await,
        "compare_package_candidates" => {
            commands::packages::handle_compare_package_candidates(context, params).await
        }
        "install_package" => commands::packages::handle_install_package(context, params).await,
        "install_package_file" => commands::packages::handle_install_package_file(context, params).await,
        "preview_character_card_file" | "confirm_character_card_import" => {
            commands::packages::handle_confirm_character_card_import(context, params).await
        }
        "export_package_candidate" | "export_package_candidate_file" => {
            commands::packages::handle_export_package_candidate(context, params).await
        }
        "recover_campaign" => commands::campaigns::library::handle_recover_campaign(context, params).await,
        "recover_campaign_file" => {
            commands::campaigns::library::handle_recover_campaign_file(context, params).await
        }
        "restore_trashed_campaign" => {
            commands::campaigns::library::handle_restore_trashed_campaign(context, params).await
        }
        "builder_chat_index" => commands::builder::handle_builder_chat_index(context, params).await,
        "start_import_repair" => commands::builder::handle_start_import_repair(context, params).await,
        "create_builder_chat" => commands::builder::handle_create_builder_chat(context, params).await,
        "resume_agent_session" => {
            commands::sessions::reads::handle_resume_agent_session(context, params).await
        }
        "switch_session_reasoning" => {
            commands::sessions::model_settings::handle_switch_session_reasoning(context, params).await
        }
        "switch_session_speed" => {
            commands::sessions::model_settings::handle_switch_session_speed(context, params).await
        }
        "steer_session" => commands::sessions::run_control::handle_steer_session(context, params).await,
        "switch_session_model" => {
            commands::sessions::model_settings::handle_switch_session_model(context, params).await
        }
        "stop_agent_session" => {
            commands::sessions::run_control::handle_stop_agent_session(context, params).await
        }
        "interrupt_stream" => commands::sessions::run_control::handle_interrupt_stream(context, params).await,
        "disconnect_stream" => {
            commands::sessions::run_control::handle_disconnect_stream(context, params).await
        }
        "stream_heartbeat" => commands::sessions::run_control::handle_stream_heartbeat(context, params).await,
        "narration_attempt_status" => {
            commands::sessions::reads::handle_narration_attempt_status(context, params).await
        }
        "reconnect_stream" => commands::sessions::run_control::handle_reconnect_stream(context, params).await,
        "interrupt_provider_stream" => {
            commands::providers::handle_interrupt_provider_stream(context, params).await
        }
        "disconnect_provider_stream" => {
            commands::providers::handle_disconnect_provider_stream(context, params).await
        }
        "provider_stream_heartbeat" => {
            commands::providers::handle_provider_stream_heartbeat(context, params).await
        }
        "provider_stream_status" => commands::providers::handle_provider_stream_status(context, params).await,
        "reconnect_provider_stream" => {
            commands::providers::handle_reconnect_provider_stream(context, params).await
        }
        "session_context" | "session_history_page" => {
            commands::sessions::reads::handle_session_context(context, params).await
        }
        "ingest_builder_sources" => commands::builder::handle_ingest_builder_sources(context, params).await,
        "archive_builder_chat" | "restore_builder_chat" => {
            commands::builder::handle_archive_builder_chat(context, params).await
        }
        "navigate_guided_campaign_draft" => {
            commands::campaigns::guided::handle_navigate_guided_campaign_draft(context, params).await
        }
        "player_projection" => commands::campaigns::opening::handle_player_projection(context, params).await,
        "append_campaign_sequel" | "campaign_sequel_context" | "preview_campaign_sequel" => {
            commands::campaigns::ready::handle_append_campaign_sequel(context, params).await
        }
        "start_guided_creation_subflow" => {
            commands::campaigns::guided::handle_start_guided_creation_subflow(context, params).await
        }
        "return_guided_creation_subflow" => {
            commands::campaigns::guided::handle_return_guided_creation_subflow(context, params).await
        }
        "one_prompt_build_status" => {
            commands::campaigns::one_prompt::handle_one_prompt_build_status(context, params).await
        }
        "adopt_proposed_characters" => {
            commands::campaigns::one_prompt::handle_adopt_proposed_characters(context, params).await
        }
        "delete_reusable_library_entry" => {
            commands::campaigns::library::handle_delete_reusable_library_entry(context, params).await
        }
        "inspect_provider_thinking" => {
            commands::providers::handle_inspect_provider_thinking(context, params).await
        }
        "guided_campaign_contribution" => {
            commands::campaigns::guided::handle_guided_campaign_contribution(context, params).await
        }
        "save_reusable_campaign_plan" => {
            commands::campaigns::library::handle_save_reusable_campaign_plan(context, params).await
        }
        "rename_builder_chat" => commands::builder::handle_rename_builder_chat(context, params).await,
        "delete_builder_chat" => commands::builder::handle_delete_builder_chat(context, params).await,
        "model_choices" => commands::providers::handle_model_choices(context, params).await,
        "provider_settings" => commands::providers::handle_provider_settings(context, params).await,
        "detect_local_providers" => commands::providers::handle_detect_local_providers(context, params).await,
        "discover_provider_models" => {
            commands::providers::handle_discover_provider_models(context, params).await
        }
        "validate_provider_model" => {
            commands::providers::handle_validate_provider_model(context, params).await
        }
        "save_provider_settings" => commands::providers::handle_save_provider_settings(context, params).await,
        "open_provider_setup" => commands::providers::handle_open_provider_setup(context, params).await,
        "admin_full_audit_status" => {
            commands::providers::handle_admin_full_audit_status(context, params).await
        }
        "admin_full_audit_record" => {
            commands::providers::handle_admin_full_audit_record(context, params).await
        }
        "export_admin_full_audit" => {
            commands::providers::handle_export_admin_full_audit(context, params).await
        }
        "set_admin_full_audit" => commands::providers::handle_set_admin_full_audit(context, params).await,
        "claude_connection" => commands::providers::handle_claude_connection(context, params).await,
        "chatgpt_connection" => commands::providers::handle_chatgpt_connection(context, params).await,
        "remove_provider_settings" => {
            commands::providers::handle_remove_provider_settings(context, params).await
        }
        "set_default_model" => commands::providers::handle_set_default_model(context, params).await,
        "set_chat_defaults" => commands::providers::handle_set_chat_defaults(context, params).await,
        // A command marked Ported must have an arm above this one.
        _ => Err(CodedError::new("internal_error", format!("{method} is marked ported but has no handler."))),
    };
    handled.map_err(Failure::from)
}
