//! Command dispatch: each method's handler.

use crate::commands::params::parse;
use crate::commands::{
    actions, builder, campaigns, character_chat, packages, portraits, providers, sessions,
};
pub use crate::dispatch_types::{DispatchContext, DispatchResult, Failure};
use crate::method::Method;
use sylvia_base::{CodedResult, Json, JsonMap};

/// Answer one command. The run loop answers its own methods before this.
pub async fn dispatch(context: &DispatchContext, method: Method, params: &JsonMap) -> DispatchResult {
    use Method as M;
    let handled: CodedResult<Json> = match method {
        // These answer provider errors with the provider-error reply, so they return a
        // `Failure` themselves.
        M::FinalizeCampaignConstruction => {
            return campaigns::construction::handle_finalize_campaign_construction(
                context,
                parse(params)?,
                parse(params)?,
            )
            .await
        }
        M::SubmitSessionInput => {
            return sessions::run_control::handle_submit_session_input(context, params).await
        }
        M::CharacterChat => return character_chat::handle_character_chat(context, parse(params)?).await,
        M::SendCharacterChatMessage => {
            return character_chat::handle_send_character_chat_message(context, parse(params)?).await
        }
        M::StartDmSession => {
            return sessions::run_control::handle_start_dm_session(
                context,
                parse(params)?,
                sessions::run_control::level_up_choice(params)?.map(Json::from),
            )
            .await
        }
        M::ManualRetrySession => {
            return sessions::run_control::handle_manual_retry_session(context, parse(params)?).await
        }
        M::HandshakeStatus => campaigns::opening::handle_handshake_status().await,
        M::CampaignIndex => campaigns::library::handle_campaign_index(context).await,
        M::PlayerProjectionPage => {
            campaigns::opening::handle_player_projection_page(context, parse(params)?).await
        }
        M::PlayerProjectionUpdate => {
            campaigns::opening::handle_player_projection_update(context, parse(params)?).await
        }
        M::Catalog => campaigns::opening::handle_catalog(context, parse(params)?).await,
        M::ExecuteAction => actions::handle_execute_action(context, parse(params)?).await,
        M::ResolveMechanicsChoice => actions::handle_resolve_mechanics_choice(context, parse(params)?).await,
        M::ExecutePlayerAction => actions::handle_execute_player_action(context, parse(params)?, false).await,
        M::PreviewPlayerAction => actions::handle_execute_player_action(context, parse(params)?, true).await,
        M::CampaignPanels => actions::handle_campaign_panels(context, parse(params)?).await,
        M::CampaignPortraits => portraits::handle_campaign_portraits(context, parse(params)?).await,
        M::PortraitImage => portraits::handle_portrait_image(context, parse(params)?).await,
        M::DisplayChanges => sessions::reads::handle_display_changes(context, parse(params)?).await,
        M::ActionSequence => actions::handle_action_sequence(context, parse(params)?).await,
        M::ComposeActionSequence => actions::handle_compose_action_sequence(context, parse(params)?).await,
        M::ExecuteActionSequence => actions::handle_execute_action_sequence(context, parse(params)?).await,
        M::PreviewPanelAction => {
            actions::handle_panel_action(context, parse(params)?, actions::PanelMode::Preview).await
        }
        M::ExecutePanelAction => {
            let action = parse(params)?;
            let confirmation = parse(params)?;
            actions::handle_panel_action(context, action, actions::PanelMode::Execute(confirmation)).await
        }
        M::PanelActionReceipt => actions::handle_panel_action_receipt(context, parse(params)?).await,
        M::PlayerActionAvailability => {
            actions::handle_player_action_availability(context, parse(params)?).await
        }
        M::OpenTurn => actions::handle_open_turn(context, parse(params)?).await,
        M::CompleteTurn => actions::handle_complete_turn(context, parse(params)?).await,
        M::RetryableInterruption => actions::handle_retryable_interruption(context, parse(params)?).await,
        M::ConfirmNewCampaign => {
            campaigns::construction::handle_confirm_new_campaign(context, parse(params)?, parse(params)?)
                .await
        }
        M::CompleteCampaignConstruction => {
            campaigns::construction::handle_complete_campaign_construction(context, parse(params)?).await
        }
        M::BeginCampaignConstruction => {
            campaigns::construction::handle_begin_campaign_construction(context, parse(params)?).await
        }
        M::Snapshot => campaigns::opening::handle_snapshot(context, parse(params)?, false).await,
        M::DisplaySnapshot => campaigns::opening::handle_snapshot(context, parse(params)?, true).await,
        M::BackupDatabase => campaigns::opening::handle_backup_database(context, parse(params)?).await,
        M::CampaignCreationCatalog => {
            campaigns::guided::handle_campaign_creation_catalog(context, parse(params)?).await
        }
        M::ReadyCampaignCatalog => campaigns::ready::handle_ready_campaign_catalog(context).await,
        M::CustomizeReadyCampaign => {
            campaigns::ready::handle_customize_ready_campaign(context, parse(params)?).await
        }
        M::StartReadyCampaign => {
            campaigns::ready::handle_start_ready_campaign(context, parse(params)?, parse(params)?).await
        }
        M::CampaignPartyOptions => {
            campaigns::guided::handle_campaign_party_options(context, parse(params)?).await
        }
        M::AdvanceGuidedCampaignDraft => {
            campaigns::guided::handle_advance_guided_campaign_draft(context, parse(params)?).await
        }
        M::StartGuidedCampaign => {
            campaigns::guided::handle_start_guided_campaign(context, parse(params)?, params).await
        }
        M::CreateGuidedCampaignDraft => {
            campaigns::guided::handle_create_guided_campaign_draft(context, parse(params)?, parse(params)?)
                .await
        }
        M::RenameCampaign => campaigns::library::handle_rename_campaign(context, parse(params)?).await,
        M::ArchiveCampaign => campaigns::library::handle_archive_campaign(context, parse(params)?).await,
        M::RestoreArchivedCampaign => {
            campaigns::library::handle_restore_archived_campaign(context, parse(params)?).await
        }
        M::TrashCampaign => campaigns::library::handle_trash_campaign(context, parse(params)?).await,
        M::PurgeCampaign => campaigns::library::handle_purge_campaign(context, parse(params)?).await,
        M::ExportCampaignPlanFile => {
            campaigns::library::handle_export_campaign_plan_file(context, parse(params)?).await
        }
        M::ExportCampaign => campaigns::library::handle_export_campaign(context, parse(params)?, false).await,
        M::ExportCampaignFile => {
            campaigns::library::handle_export_campaign(context, parse(params)?, true).await
        }
        M::CampaignRulesUpdateOptions => {
            campaigns::ready::handle_campaign_rules_update_options(context, parse(params)?).await
        }
        M::PreviewCampaignRulesUpdate => {
            campaigns::ready::handle_preview_campaign_rules_update(context, parse(params)?).await
        }
        M::AdoptCampaignRulesUpdate => {
            campaigns::ready::handle_adopt_campaign_rules_update(context, parse(params)?).await
        }
        M::PackageCandidates => packages::handle_package_candidates(context).await,
        M::InspectPackageCandidate => {
            packages::handle_inspect_package_candidate(context, parse(params)?).await
        }
        M::PackageCandidateText => packages::handle_package_candidate_text(context, parse(params)?).await,
        M::ComparePackageCandidates => {
            packages::handle_compare_package_candidates(context, parse(params)?).await
        }
        M::InstallPackage => packages::handle_install_package(context, parse(params)?).await,
        M::InstallPackageFile => packages::handle_install_package_file(context, parse(params)?).await,
        M::PreviewCharacterCardFile => {
            packages::handle_character_card_import(context, packages::CardImport::Preview(parse(params)?))
                .await
        }
        M::ConfirmCharacterCardImport => {
            packages::handle_character_card_import(context, packages::CardImport::Confirm(parse(params)?))
                .await
        }
        M::ExportPackageCandidate => {
            packages::handle_export_package_candidate(context, parse(params)?, false).await
        }
        M::ExportPackageCandidateFile => {
            packages::handle_export_package_candidate(context, parse(params)?, true).await
        }
        M::RecoverCampaign => campaigns::library::handle_recover_campaign(context, parse(params)?).await,
        M::RecoverCampaignFile => {
            campaigns::library::handle_recover_campaign_file(context, parse(params)?).await
        }
        M::RestoreTrashedCampaign => {
            campaigns::library::handle_restore_trashed_campaign(context, parse(params)?).await
        }
        M::BuilderChatIndex => builder::handle_builder_chat_index(context).await,
        M::StartImportRepair => {
            builder::handle_start_import_repair(context, parse(params)?, parse(params)?).await
        }
        M::CreateBuilderChat => {
            builder::handle_create_builder_chat(context, parse(params)?, parse(params)?).await
        }
        M::ResumeAgentSession => sessions::reads::handle_resume_agent_session(context, parse(params)?).await,
        M::SwitchSessionReasoning => {
            sessions::model_settings::handle_switch_session_reasoning(context, parse(params)?).await
        }
        M::SwitchSessionSpeed => {
            sessions::model_settings::handle_switch_session_speed(context, parse(params)?).await
        }
        M::SteerSession => sessions::run_control::handle_steer_session(context, parse(params)?).await,
        M::SwitchSessionModel => {
            sessions::model_settings::handle_switch_session_model(context, parse(params)?).await
        }
        M::StopAgentSession => {
            sessions::run_control::handle_stop_agent_session(context, parse(params)?).await
        }
        M::InterruptStream => sessions::run_control::handle_interrupt_stream(context, parse(params)?).await,
        M::DisconnectStream => sessions::run_control::handle_disconnect_stream(context, parse(params)?).await,
        M::StreamHeartbeat => sessions::run_control::handle_stream_heartbeat(context, parse(params)?).await,
        M::NarrationAttemptStatus => {
            sessions::reads::handle_narration_attempt_status(context, parse(params)?).await
        }
        M::ReconnectStream => sessions::run_control::handle_reconnect_stream(context, parse(params)?).await,
        M::InterruptProviderStream => {
            providers::handle_interrupt_provider_stream(context, parse(params)?).await
        }
        M::DisconnectProviderStream => {
            providers::handle_disconnect_provider_stream(context, parse(params)?).await
        }
        M::ProviderStreamHeartbeat => {
            providers::handle_provider_stream_heartbeat(context, parse(params)?).await
        }
        M::ProviderStreamStatus => providers::handle_provider_stream_status(context, parse(params)?).await,
        M::ReconnectProviderStream => {
            providers::handle_reconnect_provider_stream(context, parse(params)?).await
        }
        M::SessionContext => {
            sessions::reads::handle_session_context(
                context,
                sessions::reads::SessionRead::Context(parse(params)?),
            )
            .await
        }
        M::SessionHistoryPage => {
            let read = sessions::reads::SessionRead::HistoryPage(parse(params)?);
            sessions::reads::handle_session_context(context, read).await
        }
        M::IngestBuilderSources => builder::handle_ingest_builder_sources(context, parse(params)?).await,
        M::ArchiveBuilderChat => builder::handle_archive_builder_chat(context, parse(params)?, true).await,
        M::RestoreBuilderChat => builder::handle_archive_builder_chat(context, parse(params)?, false).await,
        M::NavigateGuidedCampaignDraft => {
            campaigns::guided::handle_navigate_guided_campaign_draft(context, parse(params)?).await
        }
        M::PlayerProjection => campaigns::opening::handle_player_projection(context, parse(params)?).await,
        M::CampaignSequelContext => {
            campaigns::ready::handle_campaign_sequel_context(context, parse(params)?).await
        }
        M::PreviewCampaignSequel => {
            campaigns::ready::handle_preview_campaign_sequel(context, parse(params)?).await
        }
        M::AppendCampaignSequel => {
            campaigns::ready::handle_append_campaign_sequel(context, parse(params)?).await
        }
        M::StartGuidedCreationSubflow => {
            campaigns::guided::handle_start_guided_creation_subflow(context, parse(params)?, parse(params)?)
                .await
        }
        M::ReturnGuidedCreationSubflow => {
            campaigns::guided::handle_return_guided_creation_subflow(context, parse(params)?).await
        }
        M::OnePromptBuildStatus => {
            campaigns::one_prompt::handle_one_prompt_build_status(context, parse(params)?).await
        }
        M::AdoptProposedCharacters => {
            campaigns::one_prompt::handle_adopt_proposed_characters(context, parse(params)?).await
        }
        M::DeleteReusableLibraryEntry => {
            campaigns::library::handle_delete_reusable_library_entry(context, parse(params)?).await
        }
        M::InspectProviderThinking => {
            providers::handle_inspect_provider_thinking(context, parse(params)?).await
        }
        M::GuidedCampaignContribution => {
            campaigns::guided::handle_guided_campaign_contribution(context, parse(params)?).await
        }
        M::SaveReusableCampaignPlan => {
            campaigns::library::handle_save_reusable_campaign_plan(context, parse(params)?).await
        }
        M::RenameBuilderChat => builder::handle_rename_builder_chat(context, parse(params)?).await,
        M::DeleteBuilderChat => builder::handle_delete_builder_chat(context, parse(params)?).await,
        M::ModelChoices => providers::handle_model_choices(context).await,
        M::ProviderSettings => providers::handle_provider_settings(context).await,
        M::DetectLocalProviders => providers::handle_detect_local_providers().await,
        M::DiscoverProviderModels => providers::handle_discover_provider_models(context, params).await,
        M::ValidateProviderModel => providers::handle_validate_provider_model(context, params).await,
        M::SaveProviderSettings => providers::handle_save_provider_settings(context, params).await,
        M::OpenProviderSetup => providers::handle_open_provider_setup(context, params).await,
        M::AdminFullAuditStatus => providers::handle_admin_full_audit_status(context).await,
        M::AdminFullAuditRecord => providers::handle_admin_full_audit_record(context, parse(params)?).await,
        M::ExportAdminFullAudit => providers::handle_export_admin_full_audit(context, parse(params)?).await,
        M::SetAdminFullAudit => providers::handle_set_admin_full_audit(context, parse(params)?).await,
        M::ClaudeConnection => providers::handle_claude_connection(context, params).await,
        M::ChatgptConnection => providers::handle_chatgpt_connection(context, params).await,
        M::RemoveProviderSettings => providers::handle_remove_provider_settings(context, params).await,
        M::SetDefaultModel => providers::handle_set_default_model(context, params).await,
        M::SetChatDefaults => providers::handle_set_chat_defaults(context, params).await,
        M::Renderer
        | M::CancelDisplayLoad
        | M::CancelLocalReport
        | M::LoadDesktopDrafts
        | M::PreviewLocalReport
        | M::RecordLocalFault
        | M::SaveDesktopDrafts
        | M::SaveLocalReport
        | M::Shutdown
        | M::DesktopUpdateConfirmStartup
        | M::DesktopUpdateState
        | M::DesktopUpdateCheck
        | M::DesktopUpdateDownload
        | M::DesktopUpdateCancel
        | M::DesktopUpdateDefer
        | M::DesktopUpdatePrepare
        | M::DesktopUpdateHandoff
        | M::DesktopUpdateReserve
        | M::DesktopUpdateAbort
        | M::DesktopUpdateShutdown => return Err(unsupported(method.name())),
    };
    handled.map_err(Failure::from)
}

/// The reply to a method no handler answers.
pub fn unsupported(method: &str) -> Failure {
    Failure::protocol(format!("Unsupported owner method: {method}"))
}
