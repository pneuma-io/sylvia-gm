//! The owner's request methods, parsed once from the request's `method` text, with whether the
//! WebUI host admits each and whether local diagnostics records it by name.

macro_rules! methods {
    ($($variant:ident = $name:literal [$($flag:ident)*],)+) => {
        /// A method the owner knows. Anything else is answered "Unsupported owner method".
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Method {
            $($variant,)+
        }

        impl Method {
            pub fn parse(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$variant),)+
                    _ => None,
                }
            }

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)+
                }
            }

            /// The browser may call it through the WebUI host.
            pub fn webui(self) -> bool {
                match self {
                    $(Self::$variant => has!(webui; $($flag)*),)+
                }
            }

            /// Local diagnostics records it under its own name.
            pub fn diagnostics(self) -> bool {
                match self {
                    $(Self::$variant => has!(diagnostics; $($flag)*),)+
                }
            }

            /// It works on a damaged campaign: it repairs one, keeps a copy of it or deletes it. Any
            /// other command for that campaign is refused.
            pub fn answers_damaged(self) -> bool {
                match self {
                    $(Self::$variant => has!(damaged; $($flag)*),)+
                }
            }

            /// It changes the campaign its `campaign_id` names, or its `session_id`'s campaign,
            /// so an open Builder repair of that campaign refuses it.
            pub fn writes(self) -> bool {
                match self {
                    $(Self::$variant => has!(writes; $($flag)*),)+
                }
            }
        }
    };
}

macro_rules! has {
    ($want:ident;) => {
        false
    };
    (webui; webui $($rest:ident)*) => {
        true
    };
    (diagnostics; diagnostics $($rest:ident)*) => {
        true
    };
    (writes; writes $($rest:ident)*) => {
        true
    };
    (damaged; damaged $($rest:ident)*) => {
        true
    };
    ($want:ident; $other:ident $($rest:ident)*) => {
        has!($want; $($rest)*)
    };
}

methods! {
    HandshakeStatus = "handshake_status" [diagnostics],
    CampaignIndex = "campaign_index" [webui diagnostics],
    CampaignCreationCatalog = "campaign_creation_catalog" [webui diagnostics],
    ReadyCampaignCatalog = "ready_campaign_catalog" [webui],
    CustomizeReadyCampaign = "customize_ready_campaign" [webui],
    StartReadyCampaign = "start_ready_campaign" [webui],
    DeleteReusableLibraryEntry = "delete_reusable_library_entry" [webui diagnostics],
    SavedLorebook = "saved_lorebook" [webui diagnostics],
    CharacterChat = "character_chat" [webui diagnostics],
    SendCharacterChatMessage = "send_character_chat_message" [webui diagnostics],
    BuilderChatIndex = "builder_chat_index" [webui diagnostics],
    StartImportRepair = "start_import_repair" [webui diagnostics],
    StartCampaignRepair = "start_campaign_repair" [webui diagnostics damaged],
    CampaignRepairReview = "campaign_repair_review" [webui diagnostics],
    CancelCampaignRepair = "cancel_campaign_repair" [webui diagnostics damaged],
    ApplyCampaignRepair = "apply_campaign_repair" [webui diagnostics damaged],
    CampaignFileRepairOffer = "campaign_file_repair_offer" [webui diagnostics],
    StartCampaignFileRepair = "start_campaign_file_repair" [webui diagnostics],
    ApplyCampaignFileRepair = "apply_campaign_file_repair" [webui diagnostics],
    ListRepairBackups = "list_repair_backups" [webui diagnostics damaged],
    RestoreRepairBackup = "restore_repair_backup" [webui diagnostics writes damaged],
    DeleteRepairBackup = "delete_repair_backup" [webui diagnostics damaged],
    CreateBuilderChat = "create_builder_chat" [webui diagnostics],
    RenameBuilderChat = "rename_builder_chat" [webui diagnostics],
    DeleteBuilderChat = "delete_builder_chat" [webui diagnostics],
    ArchiveBuilderChat = "archive_builder_chat" [webui diagnostics],
    RestoreBuilderChat = "restore_builder_chat" [webui diagnostics],
    Snapshot = "snapshot" [diagnostics],
    DisplaySnapshot = "display_snapshot" [webui diagnostics],
    PlayerProjection = "player_projection" [webui diagnostics],
    PlayerProjectionPage = "player_projection_page" [webui diagnostics],
    PlayerProjectionUpdate = "player_projection_update" [webui diagnostics],
    CampaignPanels = "campaign_panels" [webui diagnostics],
    CampaignPortraits = "campaign_portraits" [webui diagnostics],
    PortraitImage = "portrait_image" [webui],
    DisplayChanges = "display_changes" [webui diagnostics],
    ActionSequence = "action_sequence" [webui diagnostics],
    ComposeActionSequence = "compose_action_sequence" [webui diagnostics writes],
    ExecuteActionSequence = "execute_action_sequence" [webui diagnostics writes],
    PlayerOptions = "player_options" [webui diagnostics],
    PlayerActionAvailability = "player_action_availability" [webui diagnostics],
    ExecutePlayerAction = "execute_player_action" [webui diagnostics writes],
    PreviewPlayerAction = "preview_player_action" [webui diagnostics],
    ExecutePanelAction = "execute_panel_action" [webui diagnostics writes],
    PanelActionReceipt = "panel_action_receipt" [webui diagnostics],
    PreviewPanelAction = "preview_panel_action" [webui diagnostics],
    AppendCampaignSequel = "append_campaign_sequel" [webui diagnostics writes],
    CampaignSequelContext = "campaign_sequel_context" [webui diagnostics],
    PreviewCampaignSequel = "preview_campaign_sequel" [webui diagnostics],
    PackageCandidates = "package_candidates" [webui diagnostics],
    CampaignRulesUpdateOptions = "campaign_rules_update_options" [webui],
    PreviewCampaignRulesUpdate = "preview_campaign_rules_update" [webui],
    AdoptCampaignRulesUpdate = "adopt_campaign_rules_update" [webui writes],
    InspectPackageCandidate = "inspect_package_candidate" [webui diagnostics],
    PackageCandidateText = "package_candidate_text" [webui diagnostics],
    ComparePackageCandidates = "compare_package_candidates" [webui diagnostics],
    CampaignPartyOptions = "campaign_party_options" [webui diagnostics],
    ModelChoices = "model_choices" [webui diagnostics],
    ProviderSettings = "provider_settings" [webui diagnostics],
    OpenProviderSetup = "open_provider_setup" [webui diagnostics],
    ChatgptConnection = "chatgpt_connection" [diagnostics],
    ClaudeConnection = "claude_connection" [diagnostics],
    AdminFullAuditStatus = "admin_full_audit_status" [webui diagnostics],
    AdminFullAuditRecord = "admin_full_audit_record" [webui diagnostics],
    ExportAdminFullAudit = "export_admin_full_audit" [diagnostics],
    SetAdminFullAudit = "set_admin_full_audit" [webui diagnostics],
    DetectLocalProviders = "detect_local_providers" [webui diagnostics],
    DiscoverProviderModels = "discover_provider_models" [webui diagnostics],
    ValidateProviderModel = "validate_provider_model" [webui diagnostics],
    SaveProviderSettings = "save_provider_settings" [webui diagnostics],
    RemoveProviderSettings = "remove_provider_settings" [webui diagnostics],
    SetDefaultModel = "set_default_model" [webui diagnostics],
    SetChatDefaults = "set_chat_defaults" [webui diagnostics],
    SwitchSessionModel = "switch_session_model" [webui diagnostics writes],
    SwitchSessionReasoning = "switch_session_reasoning" [webui diagnostics writes],
    SwitchSessionSpeed = "switch_session_speed" [webui diagnostics writes],
    InspectProviderThinking = "inspect_provider_thinking" [webui diagnostics],
    SessionContext = "session_context" [webui diagnostics],
    SessionHistoryPage = "session_history_page" [webui diagnostics],
    IngestBuilderSources = "ingest_builder_sources" [diagnostics],
    SteerSession = "steer_session" [webui diagnostics writes],
    SubmitSessionInput = "submit_session_input" [webui diagnostics writes],
    InterruptStream = "interrupt_stream" [webui diagnostics],
    InterruptProviderStream = "interrupt_provider_stream" [webui diagnostics],
    RetryableInterruption = "retryable_interruption" [webui diagnostics],
    ManualRetrySession = "manual_retry_session" [webui diagnostics writes],
    DisconnectStream = "disconnect_stream" [webui diagnostics],
    DisconnectProviderStream = "disconnect_provider_stream" [webui diagnostics],
    StreamHeartbeat = "stream_heartbeat" [webui diagnostics],
    ProviderStreamHeartbeat = "provider_stream_heartbeat" [webui diagnostics],
    NarrationAttemptStatus = "narration_attempt_status" [webui diagnostics],
    ProviderStreamStatus = "provider_stream_status" [webui diagnostics],
    ReconnectStream = "reconnect_stream" [webui diagnostics],
    ReconnectProviderStream = "reconnect_provider_stream" [webui diagnostics],
    InstallPackage = "install_package" [diagnostics],
    ConfirmCharacterCardImport = "confirm_character_card_import" [webui diagnostics],
    PreviewCharacterCardFile = "preview_character_card_file" [diagnostics],
    InstallPackageFile = "install_package_file" [diagnostics],
    StartGuidedCampaign = "start_guided_campaign" [webui diagnostics],
    CreateGuidedCampaignDraft = "create_guided_campaign_draft" [webui diagnostics],
    NavigateGuidedCampaignDraft = "navigate_guided_campaign_draft" [webui diagnostics writes],
    AdvanceGuidedCampaignDraft = "advance_guided_campaign_draft" [webui diagnostics writes],
    GuidedCampaignContribution = "guided_campaign_contribution" [webui diagnostics],
    SaveReusableCampaignPlan = "save_reusable_campaign_plan" [webui diagnostics],
    StartGuidedCreationSubflow = "start_guided_creation_subflow" [webui diagnostics writes],
    ReturnGuidedCreationSubflow = "return_guided_creation_subflow" [webui diagnostics writes],
    ConfirmNewCampaign = "confirm_new_campaign" [webui diagnostics],
    BeginCampaignConstruction = "begin_campaign_construction" [webui diagnostics writes],
    CompleteCampaignConstruction = "complete_campaign_construction" [diagnostics writes],
    FinalizeCampaignConstruction = "finalize_campaign_construction" [webui diagnostics writes],
    StartDmSession = "start_dm_session" [webui diagnostics writes],
    Catalog = "catalog" [webui diagnostics],
    ExecuteAction = "execute_action" [diagnostics writes],
    ResolveMechanicsChoice = "resolve_mechanics_choice" [webui diagnostics writes],
    SetMechanicsChoiceAside = "set_mechanics_choice_aside" [webui diagnostics writes],
    OpenTurn = "open_turn" [diagnostics writes],
    CompleteTurn = "complete_turn" [diagnostics writes],
    StopAgentSession = "stop_agent_session" [webui diagnostics writes],
    ResumeAgentSession = "resume_agent_session" [webui diagnostics writes],
    RenameCampaign = "rename_campaign" [webui diagnostics writes],
    ArchiveCampaign = "archive_campaign" [webui diagnostics],
    RestoreArchivedCampaign = "restore_archived_campaign" [webui diagnostics],
    TrashCampaign = "trash_campaign" [webui diagnostics writes],
    RestoreTrashedCampaign = "restore_trashed_campaign" [webui diagnostics writes],
    PurgeCampaign = "purge_campaign" [webui diagnostics writes damaged],
    BackupDatabase = "backup_database" [diagnostics],
    ExportCampaignPlanFile = "export_campaign_plan_file" [diagnostics],
    ExportPackageCandidate = "export_package_candidate" [diagnostics],
    ExportPackageCandidateFile = "export_package_candidate_file" [diagnostics],
    ExportCampaign = "export_campaign" [diagnostics damaged],
    ExportCampaignFile = "export_campaign_file" [diagnostics damaged],
    RecoverCampaign = "recover_campaign" [diagnostics],
    RecoverCampaignFile = "recover_campaign_file" [diagnostics],
    OnePromptBuildStatus = "one_prompt_build_status" [webui],
    AdoptProposedCharacters = "adopt_proposed_characters" [webui diagnostics writes],
    // Not a request: the operation client faults are recorded under. A request for it is
    // unsupported.
    Renderer = "renderer" [diagnostics],
    // Answered by the run loop itself, not by a command handler.
    CancelDisplayLoad = "cancel_display_load" [webui],
    CancelLocalReport = "cancel_local_report" [diagnostics],
    LoadDesktopDrafts = "load_desktop_drafts" [webui],
    PreviewLocalReport = "preview_local_report" [diagnostics],
    ProblemReport = "problem_report" [webui diagnostics],
    // The desktop only: a browser page opens the address itself, on the player's own device.
    OpenIssuePage = "open_issue_page" [diagnostics],
    RecordLocalFault = "record_local_fault" [webui diagnostics],
    SaveDesktopDrafts = "save_desktop_drafts" [webui],
    SaveLocalReport = "save_local_report" [diagnostics],
    Shutdown = "shutdown" [],
    DesktopUpdateConfirmStartup = "desktop_update_confirm_startup" [],
    DesktopUpdateState = "desktop_update_state" [],
    DesktopUpdateCheck = "desktop_update_check" [],
    DesktopUpdateDownload = "desktop_update_download" [],
    DesktopUpdateCancel = "desktop_update_cancel" [],
    DesktopUpdateDefer = "desktop_update_defer" [],
    DesktopUpdatePrepare = "desktop_update_prepare" [],
    DesktopUpdateHandoff = "desktop_update_handoff" [],
    DesktopUpdateReserve = "desktop_update_reserve" [],
    DesktopUpdateAbort = "desktop_update_abort" [],
    DesktopUpdateShutdown = "desktop_update_shutdown" [],
}
