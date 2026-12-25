// @ts-check
/* ============================================================
   Sylvia GM — the desktop host's commands
   ============================================================
   Every page reaches the desktop host (or the local WebUI, which takes the same commands) only
   through this file, window.SylviaHost:
     - COMMANDS lists every command the desktop host registers (src-tauri's generate_handler!)
       with the arguments it takes, in camelCase as Tauri maps Rust's snake_case parameters. A
       trailing "?" marks an argument the host takes as optional (Option<…>).
     - using(invoke) sends only commands in that list; an unknown name is refused before it
       reaches the host.
     - createBridge() is the main window's bridge: one method per owner command, each turning
       the page's arguments into the command's.
   src-tauri's host_command_contract test compares COMMANDS with the host's #[tauri::command]
   functions, and tests/frontend_host_commands.test.cjs checks every call the page makes against
   COMMANDS, so a renamed or dropped command or argument fails the check run instead of a click.
   ============================================================ */

(() => {
  'use strict';

  /** @typedef {(command: string, args?: Record<string, unknown>) => Promise<any>} HostInvoke */

  // ---- Host commands ----
  // One entry per command: name: [arguments]. Keep in step with src-tauri/src.
  /** @type {Readonly<Record<string, readonly string[]>>} */
  const COMMANDS = Object.freeze({
    main_window_painted: [],
    sync_panel_windows: ['context?', 'windows', 'restoreLayout?'],
    publish_panel_workspace: ['context', 'payload'],
    focus_panel_window: ['context', 'windowId'],
    panel_window_message: ['context', 'payload'],
    panel_window_reply: ['context', 'windowId', 'requestId', 'result?', 'error?'],
    begin_panel_drag: ['context', 'dragId', 'width', 'height'],
    finish_panel_drag: ['context', 'dragId', 'cancelled'],
    application_info: [],
    desktop_update_state: [],
    desktop_update_check: [],
    desktop_update_download: ['operationId'],
    desktop_update_cancel: ['operationId'],
    desktop_update_defer: ['operationId'],
    desktop_update_startup_state: [],
    desktop_update_confirm_startup: [],
    desktop_update_recovery_state: [],
    desktop_update_recover: ['operationId', 'choice', 'restartNonce?'],
    desktop_update_install: ['operationId'],
    load_desktop_drafts: [],
    save_desktop_drafts: ['drafts'],
    dictation_capabilities: ['id?'],
    dictation_prepare: ['id'],
    dictation_start: ['id', 'engine', 'device?'],
    dictation_stop: ['id'],
    dictation_cancel: ['id'],
    campaign_index: [],
    campaign_creation_catalog: ['includeParticipants?'],
    campaign_sequel_context: ['request'],
    preview_campaign_sequel: ['request'],
    append_campaign_sequel: ['request'],
    delete_reusable_library_entry: ['kind', 'artifactId', 'expectedContentSha256', 'confirmation'],
    saved_lorebook: ['artifactId', 'contentSha256'],
    builder_chat_index: [],
    create_builder_chat: ['operationId', 'providerId?', 'modelId?', 'displayName?', 'reasoningEffort?', 'speed?'],
    rename_builder_chat: ['sessionId', 'displayName'],
    archive_builder_chat: ['sessionId'],
    restore_builder_chat: ['sessionId'],
    delete_builder_chat: ['sessionId', 'confirmation'],
    snapshot: ['campaignId'],
    display_snapshot: ['campaignId', 'loadId?'],
    player_projection: ['campaignId', 'loadId?'],
    player_projection_page: ['campaignId', 'afterSequence?', 'loadId?'],
    player_projection_update: ['campaignId', 'afterSequence?', 'key?', 'keptCards', 'loadId?'],
    cancel_display_load: ['loadId'],
    campaign_panels: ['campaignId', 'afterRevision?', 'loadId?'],
    campaign_portraits: ['campaignId', 'loadId?'],
    portrait_image: ['artId'],
    display_changes: ['campaignId', 'sessionId'],
    action_sequence: ['sessionId', 'sequenceId?'],
    compose_action_sequence: ['command'],
    execute_action_sequence: ['command'],
    player_options: ['campaignId', 'queued'],
    player_action_availability: ['campaignId', 'expectedRevision', 'requests', 'queued'],
    execute_panel_action: [
      'campaignId',
      'surfaceId',
      'panelActionId',
      'operationId',
      'expectedRevision',
      'selection?',
      'sessionId?',
      'confirmation?',
    ],
    preview_panel_action: [
      'campaignId',
      'surfaceId',
      'panelActionId',
      'operationId',
      'expectedRevision',
      'selection?',
      'sessionId?',
    ],
    panel_action_receipt: [
      'campaignId',
      'surfaceId',
      'panelActionId',
      'operationId',
      'expectedRevision',
      'selection?',
      'sessionId?',
    ],
    execute_player_action: [
      'campaignId',
      'sessionId',
      'operationId',
      'expectedRevision',
      'source',
      'selection?',
      'confirmation?',
    ],
    preview_player_action: ['campaignId', 'sessionId', 'operationId', 'expectedRevision', 'source', 'selection?'],
    resolve_mechanics_choice: [
      'campaignId',
      'actionId',
      'resolutionId',
      'expectedRevision',
      'choiceId',
      'optionId',
      'sessionId?',
      'choiceSequence?',
    ],
    set_mechanics_choice_aside: ['campaignId', 'actionId', 'requestId', 'choiceId', 'choiceSequence', 'sessionId?'],
    session_context: ['sessionId'],
    session_history_page: ['sessionId', 'beforeSequence?', 'limit?'],
    inspect_provider_thinking: ['sessionId', 'attemptId', 'responseId'],
    steer_session: ['sessionId', 'messageId', 'text'],
    package_candidates: [],
    campaign_rules_update_options: ['campaignId'],
    preview_campaign_rules_update: ['campaignId', 'candidateId'],
    adopt_campaign_rules_update: [
      'campaignId',
      'candidateId',
      'activationId',
      'expectedRevision',
      'expectedLockId',
      'confirmation',
    ],
    inspect_package_candidate: ['candidateId'],
    package_candidate_text: ['candidateId', 'packageId', 'path'],
    compare_package_candidates: ['leftCandidateId', 'rightCandidateId'],
    export_package_candidate_file: ['exportId', 'candidateId'],
    export_campaign_plan_file: ['exportId', 'planId', 'expectedContentSha256'],
    submit_session_input: [
      'sessionId',
      'turnId?',
      'attemptId',
      'messageId',
      'userText',
      'oocText?',
      'allowPublicWeb',
      'builderStart?',
      'playerActionId?',
      'automaticResponse?',
      'redirectInterruptionId?',
      'discardInterruption?',
      'campaignEndingChoice?',
      'levelUpChoice?',
      'builderQuestionAnswers?',
    ],
    interrupt_stream: ['campaignId', 'attemptId'],
    interrupt_provider_stream: ['campaignId', 'attemptId'],
    disconnect_stream: ['campaignId', 'attemptId', 'attachmentGeneration'],
    disconnect_provider_stream: ['campaignId', 'attemptId', 'attachmentGeneration?'],
    stream_heartbeat: ['campaignId', 'attemptId', 'attachmentGeneration?'],
    provider_stream_heartbeat: ['campaignId', 'attemptId', 'attachmentGeneration?'],
    narration_attempt_status: ['campaignId', 'attemptId'],
    provider_stream_status: ['campaignId', 'attemptId'],
    retryable_interruption: ['campaignId', 'failedAttemptId'],
    manual_retry_session: ['sessionId', 'interruptionId', 'retryId'],
    reconnect_stream: ['campaignId', 'attemptId', 'acknowledgedSequence', 'attachmentGeneration'],
    reconnect_provider_stream: ['campaignId', 'attemptId', 'attachmentGeneration?'],
    model_choices: [],
    provider_settings: [],
    chatgpt_connection: ['action', 'model?'],
    claude_connection: ['action', 'options?'],
    admin_full_audit_status: [],
    admin_full_audit_record: ['index'],
    open_admin_audit_window: [],
    set_admin_full_audit: ['enabled'],
    discover_provider_models: [
      'providerId',
      'presetId?',
      'baseUrl',
      'credential',
      'headers?',
      'query?',
      'offset?',
      'limit?',
    ],
    open_provider_setup: ['presetId'],
    detect_local_providers: [],
    validate_provider_model: ['providerId', 'presetId?', 'baseUrl', 'credential', 'modelId', 'transport', 'headers?'],
    save_provider_settings: [
      'providerId',
      'presetId?',
      'displayName?',
      'baseUrl',
      'credential',
      'modelId',
      'modelName',
      'contextWindow?',
      'declaredContextWindow?',
      'declaredContextSource?',
      'runtimeContextWindow?',
      'runtimeContextSource?',
      'configuredContextWindow?',
      'contextObservedAt?',
      'declaredContextObservedAt?',
      'runtimeContextObservedAt?',
      'configuredContextObservedAt?',
      'maxOutputTokens?',
      'declaredMaxOutputTokens?',
      'builderOutputTokens?',
      'transport',
      'headers?',
      'supportsStreaming?',
      'supportsTools?',
    ],
    remove_provider_settings: ['providerId'],
    switch_session_model: ['sessionId', 'providerId', 'modelId', 'mode'],
    switch_session_reasoning: ['sessionId', 'effort?', 'mode'],
    switch_session_speed: ['sessionId', 'speed?'],
    set_default_model: ['providerId', 'modelId'],
    set_chat_defaults: ['providerId', 'modelId', 'reasoningEffort?', 'speed?'],
    install_package: ['installId', 'archiveBase64'],
    install_package_file: ['installId'],
    preview_character_card_file: [],
    confirm_character_card_import: ['sourceSha256', 'item?', 'characterNote?', 'lorebookName?'],
    start_import_repair: ['repairId', 'operationId', 'providerId?', 'modelId?', 'reasoningEffort?', 'speed?'],
    start_campaign_repair: [
      'campaignId',
      'operationId',
      'entry',
      'providerId?',
      'modelId?',
      'reasoningEffort?',
      'speed?',
    ],
    campaign_repair_review: ['sessionId'],
    cancel_campaign_repair: ['campaignId'],
    apply_campaign_repair: ['campaignId'],
    campaign_file_repair_offer: ['recoveryId'],
    start_campaign_file_repair: [
      'recoveryId',
      'operationId',
      'providerId?',
      'modelId?',
      'reasoningEffort?',
      'speed?',
    ],
    apply_campaign_file_repair: ['sessionId'],
    list_repair_backups: ['campaignId'],
    restore_repair_backup: ['campaignId', 'backupId', 'operationId'],
    delete_repair_backup: ['campaignId', 'backupId'],
    ingest_builder_sources: ['sessionId', 'ingestionId'],
    campaign_party_options: ['rulesetSelection', 'settingId', 'planId'],
    ready_campaign_catalog: [],
    start_ready_campaign: ['command'],
    customize_ready_campaign: ['command'],
    character_chat: [
      'action',
      'chatId?',
      'operationId?',
      'artifactId?',
      'expectedContentSha256?',
      'providerId?',
      'modelId?',
      'userName?',
    ],
    send_character_chat_message: ['chatId', 'operationId', 'text', 'expectedMessageCount'],
    start_guided_campaign: [
      'operationId',
      'campaignId',
      'builderSessionId',
      'displayName',
      'candidateId?',
      'premise',
      'settingId?',
      'planId?',
      'playerCharacterId?',
      'playerCharacter?',
      'companionIds?',
      'lorebooks?',
      'constructionIntent?',
    ],
    create_guided_campaign_draft: ['operationId', 'displayName', 'providerId', 'modelId'],
    advance_guided_campaign_draft: [
      'operationId',
      'campaignId',
      'builderSessionId',
      'expectedConstructionRevision',
      'currentStep',
      'visibleAnswer',
      'answer',
    ],
    navigate_guided_campaign_draft: [
      'operationId',
      'campaignId',
      'builderSessionId',
      'expectedConstructionRevision',
      'targetStep',
    ],
    guided_campaign_contribution: ['builderSessionId', 'contributionStep'],
    save_reusable_campaign_plan: [
      'operationId',
      'campaignId',
      'builderSessionId',
      'expectedConstructionRevision',
      'title',
    ],
    start_guided_creation_subflow: [
      'operationId',
      'campaignId',
      'parentSessionId',
      'expectedConstructionRevision',
      'purpose',
      'visibleAnswer',
      'triggerMessageId?',
      'characterProfileId?',
      'characterProfileSha256?',
      'characterArtifactId?',
      'characterArtifactSha256?',
      'providerId?',
      'modelId?',
      'reasoningEffort?',
      'speed?',
      'onePrompt?',
    ],
    one_prompt_build_status: ['campaignId', 'builderSessionId'],
    adopt_proposed_characters: ['operationId', 'campaignId', 'builderSessionId', 'choices'],
    return_guided_creation_subflow: [
      'operationId',
      'campaignId',
      'parentSessionId',
      'childSessionId',
      'expectedConstructionRevision',
      'useResult',
    ],
    confirm_new_campaign: ['operationId', 'displayName', 'candidateId?', 'turnId', 'providerId', 'modelId'],
    begin_campaign_construction: ['operationId', 'campaignId', 'lane', 'expectedRevision', 'canonicalInput'],
    finalize_campaign_construction: ['campaignId', 'dmProviderId', 'dmModelId', 'reasoningEffort?', 'speed?'],
    start_dm_session: ['campaignId', 'sessionId', 'turnId', 'levelUpChoice?'],
    catalog: ['campaignId'],
    stop_agent_session: ['sessionId'],
    resume_agent_session: ['sessionId'],
    archive_campaign: ['operationId', 'campaignId', 'expectedRevision', 'designatedSessionId?'],
    restore_archived_campaign: ['operationId', 'campaignId', 'expectedRevision', 'sessionId?'],
    trash_campaign: ['operationId', 'campaignId', 'expectedRevision', 'designatedSessionId?'],
    restore_trashed_campaign: ['operationId', 'campaignId', 'expectedRevision'],
    rename_campaign: ['operationId', 'campaignId', 'displayName', 'expectedRevision'],
    purge_campaign: ['operationId', 'campaignId', 'expectedRevision', 'confirmation'],
    backup_authority: ['backupId'],
    export_campaign: ['exportId', 'operationId', 'campaignId', 'includeThinking?'],
    export_campaign_file: ['exportId', 'operationId', 'campaignId', 'includeThinking?'],
    recover_campaign: ['exportId', 'recoveryId'],
    recover_campaign_file: ['recoveryId'],
    export_admin_audit_file: [],
    preview_local_report: ['kind', 'reproduction', 'feedback'],
    record_local_fault: ['category', 'delta'],
    cancel_local_report: ['previewId'],
    save_local_report: ['previewId'],
  });
  // ---- End of host commands ----

  /**
   * The main window's owner transport. The desktop host provides Tauri's invoke and the local
   * WebUI provides window.__sylviaBrowserInvoke; both take the same command names and camelCase
   * arguments, resolve with the owner's result and reject with "code: message". Anything that
   * keeps that contract can stand in for the desktop host by setting window.__TAURI__.core.invoke
   * before the page's scripts run, as the Stop and resume browser journeys do with
   * tests/stop_resume/scripted-owner.cjs.
   * @returns {HostInvoke | null}
   */
  function transport() {
    const page = /** @type {any} */ (window);
    return page.__TAURI__?.core?.invoke || page.__sylviaBrowserInvoke || null;
  }

  /**
   * A transport that sends only the host's commands: an unknown name is refused, as the host
   * would refuse it, without reaching the host.
   * @param {HostInvoke} invoke
   * @returns {HostInvoke}
   */
  function using(invoke) {
    return (command, args) => {
      if (!Object.hasOwn(COMMANDS, command)) {
        return Promise.reject(new Error(`unknown_host_command: ${command} is not a desktop host command`));
      }
      return args === undefined ? invoke(command) : invoke(command, args);
    };
  }

  /**
   * @typedef {object} CharacterChatCommand
   * @property {string} action
   * @property {string | null} [chat_id]
   * @property {string | null} [operation_id]
   * @property {string | null} [artifact_id]
   * @property {string | null} [expected_content_sha256]
   * @property {string | null} [provider_id]
   * @property {string | null} [model_id]
   * @property {string | null} [user_name]
   */

  /**
   * @typedef {object} SendCharacterChatMessageCommand
   * @property {string} chat_id
   * @property {string} operation_id
   * @property {string} text
   * @property {number} expected_message_count
   */

  /**
   * @typedef {object} DeleteReusableLibraryEntryCommand
   * @property {string} kind
   * @property {string} artifact_id
   * @property {string} expected_content_sha256
   * @property {string} confirmation
   */

  /**
   * @typedef {object} CampaignPartyOptionsCommand
   * @property {string} ruleset_selection
   * @property {string} setting_id
   * @property {string} plan_id
   */

  /**
   * @typedef {object} CreateBuilderChatCommand
   * @property {string} operation_id
   * @property {string | null} [provider_id]
   * @property {string | null} [model_id]
   * @property {string | null} [display_name]
   * @property {string | null} [reasoning_effort]
   * @property {string | null} [speed]
   */

  /**
   * @typedef {object} ActionSequenceCommand
   * @property {string} session_id
   * @property {string | null} [sequence_id]
   */

  /**
   * @typedef {object} PlayerActionAvailabilityCommand
   * @property {string} campaign_id
   * @property {number} expected_revision
   * @property {unknown} requests
   * @property {unknown} [queued] the queued steps to count first
   */

  /**
   * @typedef {object} PlayerOptionsCommand
   * @property {string} campaign_id
   * @property {unknown} [queued] the queued steps to count first
   */

  /**
   * @typedef {object} ExecutePanelActionCommand
   * @property {string} campaign_id
   * @property {string} surface_id
   * @property {string} panel_action_id
   * @property {string} operation_id
   * @property {number} expected_revision
   * @property {unknown} [selection]
   * @property {string | null} [session_id]
   * @property {string | null} [confirmation]
   */

  /**
   * @typedef {object} PreviewPanelActionCommand
   * @property {string} campaign_id
   * @property {string} surface_id
   * @property {string} panel_action_id
   * @property {string} operation_id
   * @property {number} expected_revision
   * @property {unknown} [selection]
   * @property {string | null} [session_id]
   */

  /**
   * @typedef {object} PanelActionReceiptCommand
   * @property {string} campaign_id
   * @property {string} surface_id
   * @property {string} panel_action_id
   * @property {string} operation_id
   * @property {number} expected_revision
   * @property {unknown} [selection]
   * @property {string | null} [session_id]
   */

  /**
   * @typedef {object} ExecutePlayerActionCommand
   * @property {string} campaign_id
   * @property {string} session_id
   * @property {string} operation_id
   * @property {number} expected_revision
   * @property {unknown} source
   * @property {unknown} [selection]
   * @property {string | null} [confirmation]
   */

  /**
   * @typedef {object} PreviewPlayerActionCommand
   * @property {string} campaign_id
   * @property {string} session_id
   * @property {string} operation_id
   * @property {number} expected_revision
   * @property {unknown} source
   * @property {unknown} [selection]
   */

  /**
   * @typedef {object} AdoptCampaignRulesUpdateCommand
   * @property {string} campaign_id
   * @property {string} candidate_id
   * @property {string} activation_id
   * @property {number} expected_revision
   * @property {string} expected_lock_id
   * @property {string} confirmation
   */

  /**
   * @typedef {object} StartGuidedCampaignCommand
   * @property {string} operation_id
   * @property {string} campaign_id
   * @property {string} builder_session_id
   * @property {string} display_name
   * @property {string | null} [candidate_id]
   * @property {string} premise
   * @property {string | null} [setting_id]
   * @property {string | null} [plan_id]
   * @property {string | null} [player_character_id]
   * @property {{ name: string, description: string } | null} [player_character] A typed No Ruleset Player Character (#571).
   * @property {string[] | null} [companion_ids]
   * @property {{ lorebook_id?: string, character_id?: string, content_sha256: string }[] | null} [lorebooks]
   * @property {unknown} [construction_intent]
   */

  /**
   * @typedef {object} StartGuidedCreationSubflowCommand
   * @property {string} operation_id
   * @property {string} campaign_id
   * @property {string} parent_session_id
   * @property {number} expected_construction_revision
   * @property {string} purpose
   * @property {string} visible_answer
   * @property {string | null} [trigger_message_id]
   * @property {string | null} [character_profile_id]
   * @property {string | null} [character_profile_sha256]
   * @property {string | null} [character_artifact_id]
   * @property {string | null} [character_artifact_sha256]
   * @property {string | null} [provider_id]
   * @property {string | null} [model_id]
   * @property {string | null} [reasoning_effort]
   * @property {string | null} [speed]
   * @property {{text: string, research: boolean} | null} [one_prompt]
   */

  /**
   * @typedef {object} AdoptProposedCharactersCommand
   * @property {string} operation_id
   * @property {string} campaign_id
   * @property {string} builder_session_id
   * @property {string[]} choices
   */

  /**
   * @typedef {object} ReturnGuidedCreationSubflowCommand
   * @property {string} operation_id
   * @property {string} campaign_id
   * @property {string} parent_session_id
   * @property {string} child_session_id
   * @property {number} expected_construction_revision
   * @property {boolean} use_result
   */

  /**
   * @typedef {object} DiscoverProviderModelsCommand
   * @property {string} provider_id
   * @property {string | null} [preset_id]
   * @property {string} base_url
   * @property {string} credential
   * @property {unknown} [headers]
   * @property {string | null} [query]
   * @property {number | null} [offset]
   * @property {number | null} [limit]
   */

  /**
   * @typedef {object} ValidateProviderModelCommand
   * @property {string} provider_id
   * @property {string | null} [preset_id]
   * @property {string} base_url
   * @property {string} credential
   * @property {string} model_id
   * @property {string} transport
   * @property {unknown} [headers]
   */

  /**
   * @typedef {object} SaveProviderSettingsCommand
   * @property {string} provider_id
   * @property {string | null} [preset_id]
   * @property {string | null} [display_name]
   * @property {string} base_url
   * @property {string} credential
   * @property {string} model_id
   * @property {string} model_name
   * @property {number | null} [context_window]
   * @property {number | null} [declared_context_window]
   * @property {string | null} [declared_context_source]
   * @property {number | null} [runtime_context_window]
   * @property {string | null} [runtime_context_source]
   * @property {number | null} [configured_context_window]
   * @property {string | null} [context_observed_at]
   * @property {string | null} [declared_context_observed_at]
   * @property {string | null} [runtime_context_observed_at]
   * @property {string | null} [configured_context_observed_at]
   * @property {number | null} [max_output_tokens]
   * @property {number | null} [declared_max_output_tokens]
   * @property {number | null} [builder_output_tokens]
   * @property {string} transport
   * @property {unknown} [headers]
   * @property {boolean | null} [supports_streaming]
   * @property {boolean | null} [supports_tools]
   */

  /**
   * @typedef {object} SwitchSessionModelCommand
   * @property {string} session_id
   * @property {string} provider_id
   * @property {string} model_id
   * @property {string} mode
   */

  /**
   * @typedef {object} SwitchSessionReasoningCommand
   * @property {string} session_id
   * @property {string | null} [effort]
   * @property {string} mode
   */

  /**
   * @typedef {object} SwitchSessionSpeedCommand
   * @property {string} session_id
   * @property {string | null} [speed]
   */

  /**
   * @typedef {object} SetChatDefaultsCommand
   * @property {string} provider_id
   * @property {string} model_id
   * @property {string | null} [reasoning_effort]
   * @property {string | null} [speed]
   */

  /**
   * @typedef {object} SubmitSessionInputCommand
   * @property {string} session_id
   * @property {string | null} [turn_id]
   * @property {string} attempt_id
   * @property {string} message_id
   * @property {string} user_text
   * @property {string | null} [ooc_text]
   * @property {boolean} allow_public_web
   * @property {boolean | null} [builder_start]
   * @property {string | null} [player_action_id]
   * @property {boolean | null} [automatic_response]
   * @property {string | null} [redirect_interruption_id]
   * @property {boolean | null} [discard_interruption]
   * @property {unknown} [campaign_ending_choice]
   * @property {unknown} [level_up_choice]
   * @property {unknown} [builder_question_answers]
   */

  /**
   * @typedef {object} StartImportRepairCommand
   * @property {string} repair_id
   * @property {string} operation_id
   * @property {string | null} [provider_id]
   * @property {string | null} [model_id]
   * @property {string | null} [reasoning_effort]
   * @property {string | null} [speed]
   */

  /**
   * What the player starts a repair from: a campaign that won't open, one that opens with something
   * wrong, or a version an earlier repair kept.
   * @typedef {{ kind: 'open_failed' } | { kind: 'menu', description: string }
   *   | { kind: 'backup', backup_id: string } | { kind: 'rules_update', snapshot: string }} RepairEntry
   */
  /**
   * @typedef {object} RepairChatStart
   * @property {string} operation_id
   * @property {string | null} [provider_id]
   * @property {string | null} [model_id]
   * @property {string | null} [reasoning_effort]
   * @property {string | null} [speed]
   */
  /** @typedef {RepairChatStart & { campaign_id: string, entry: RepairEntry }} StartCampaignRepairCommand */
  /** @typedef {RepairChatStart & { recovery_id: string }} StartCampaignFileRepairCommand */

  /**
   * @typedef {object} CreateGuidedCampaignDraftCommand
   * @property {string} operation_id
   * @property {string} display_name
   * @property {string} provider_id
   * @property {string} model_id
   */

  /**
   * @typedef {object} NavigateGuidedCampaignDraftCommand
   * @property {string} operation_id
   * @property {string} campaign_id
   * @property {string} builder_session_id
   * @property {number} expected_construction_revision
   * @property {string} target_step
   */

  /**
   * @typedef {object} AdvanceGuidedCampaignDraftCommand
   * @property {string} operation_id
   * @property {string} campaign_id
   * @property {string} builder_session_id
   * @property {number} expected_construction_revision
   * @property {string} current_step
   * @property {string} visible_answer
   * @property {unknown} answer
   */

  /**
   * @typedef {object} SaveReusableCampaignPlanCommand
   * @property {string} operation_id
   * @property {string} campaign_id
   * @property {string} builder_session_id
   * @property {number} expected_construction_revision
   * @property {string} title
   */

  /**
   * @typedef {object} ConfirmNewCampaignCommand
   * @property {string} operation_id
   * @property {string} display_name
   * @property {string | null} [candidate_id]
   * @property {string} turn_id
   * @property {string} provider_id
   * @property {string} model_id
   */

  /**
   * @typedef {object} BeginCampaignConstructionCommand
   * @property {string} operation_id
   * @property {string} campaign_id
   * @property {string} lane
   * @property {number} expected_revision
   * @property {unknown} [canonical_input]
   */

  /**
   * @typedef {object} FinalizeCampaignConstructionStart
   * @property {string | null} [reasoning_effort]
   * @property {string | null} [speed]
   */

  /**
   * The main window's bridge over transport(), or null without one. Its methods map 1:1 to the
   * owner's commands and return the owner's projections.
   */
  function createBridge() {
    const transported = transport();
    if (!transported) return null;
    const invoke = using(transported);
    const bridge = {
      application_info: () => invoke('application_info'),
      desktop_update_state: () => invoke('desktop_update_state'),
      desktop_update_check: () => invoke('desktop_update_check'),
      /**
       * @param {string} operationId
       */
      desktop_update_download: (operationId) => invoke('desktop_update_download', { operationId }),
      /**
       * @param {string} operationId
       */
      desktop_update_cancel: (operationId) => invoke('desktop_update_cancel', { operationId }),
      /**
       * @param {string} operationId
       */
      desktop_update_defer: (operationId) => invoke('desktop_update_defer', { operationId }),
      desktop_update_startup_state: () => invoke('desktop_update_startup_state'),
      desktop_update_confirm_startup: () => invoke('desktop_update_confirm_startup'),
      /**
       * @param {string} operationId
       */
      desktop_update_install: (operationId) => invoke('desktop_update_install', { operationId }),
      load_desktop_drafts: () => invoke('load_desktop_drafts'),
      /**
       * @param {unknown} drafts
       */
      save_desktop_drafts: (drafts) => invoke('save_desktop_drafts', { drafts }),
      /**
       * @param {string} category
       * @param {number} delta
       */
      record_local_fault: (category, delta) => invoke('record_local_fault', { category, delta }),
      /**
       * @param {Record<string, unknown>} report
       */
      preview_local_report: (report) => invoke('preview_local_report', report),
      /**
       * @param {string} previewId
       */
      cancel_local_report: (previewId) => invoke('cancel_local_report', { previewId }),
      /**
       * @param {string} previewId
       */
      save_local_report: (previewId) => invoke('save_local_report', { previewId }),
      /**
       * @param {string | null} [id]
       */
      dictation_capabilities: (id = null) =>
        id ? invoke('dictation_capabilities', { id }) : invoke('dictation_capabilities'),
      /**
       * @param {string} id
       * @param {string} engine
       * @param {string | null} device
       */
      dictation_start: (id, engine, device) => invoke('dictation_start', { id, engine, device }),
      /**
       * @param {string} id
       */
      dictation_prepare: (id) => invoke('dictation_prepare', { id }),
      /**
       * @param {string} id
       */
      dictation_stop: (id) => invoke('dictation_stop', { id }),
      /**
       * @param {string} id
       */
      dictation_cancel: (id) => invoke('dictation_cancel', { id }),
      campaign_index: () => invoke('campaign_index'),
      ready_campaign_catalog: () => invoke('ready_campaign_catalog'),
      /**
       * @param {unknown} command
       */
      start_ready_campaign: (command) => invoke('start_ready_campaign', { command }),
      /**
       * @param {unknown} command
       */
      customize_ready_campaign: (command) => invoke('customize_ready_campaign', { command }),
      /**
       * @param {CharacterChatCommand} command
       */
      character_chat: (command) =>
        invoke('character_chat', {
          action: command.action,
          chatId: command.chat_id,
          operationId: command.operation_id,
          artifactId: command.artifact_id,
          expectedContentSha256: command.expected_content_sha256,
          providerId: command.provider_id,
          modelId: command.model_id,
          userName: command.user_name,
        }),
      /**
       * @param {SendCharacterChatMessageCommand} command
       */
      send_character_chat_message: (command) =>
        invoke('send_character_chat_message', {
          chatId: command.chat_id,
          operationId: command.operation_id,
          text: command.text,
          expectedMessageCount: command.expected_message_count,
        }),
      /**
       * @param {boolean | null} [includeParticipants]
       */
      campaign_creation_catalog: (includeParticipants = true) =>
        invoke('campaign_creation_catalog', { includeParticipants }),
      /**
       * @param {unknown} request
       */
      campaign_sequel_context: (request) => invoke('campaign_sequel_context', { request }),
      /**
       * @param {unknown} request
       */
      preview_campaign_sequel: (request) => invoke('preview_campaign_sequel', { request }),
      /**
       * @param {unknown} request
       */
      append_campaign_sequel: (request) => invoke('append_campaign_sequel', { request }),
      /**
       * @param {DeleteReusableLibraryEntryCommand} command
       */
      delete_reusable_library_entry: (command) =>
        invoke('delete_reusable_library_entry', {
          kind: command.kind,
          artifactId: command.artifact_id,
          expectedContentSha256: command.expected_content_sha256,
          confirmation: command.confirmation,
        }),
      /**
       * @param {string} artifactId
       * @param {string} contentSha256
       */
      saved_lorebook: (artifactId, contentSha256) => invoke('saved_lorebook', { artifactId, contentSha256 }),
      /**
       * @param {CampaignPartyOptionsCommand} command
       */
      campaign_party_options: (command) =>
        invoke('campaign_party_options', {
          rulesetSelection: command.ruleset_selection,
          settingId: command.setting_id,
          planId: command.plan_id,
        }),
      builder_chat_index: () => invoke('builder_chat_index'),
      /**
       * @param {CreateBuilderChatCommand} command
       */
      create_builder_chat: (command) =>
        invoke('create_builder_chat', {
          operationId: command.operation_id,
          providerId: command.provider_id,
          modelId: command.model_id,
          displayName: command.display_name,
          reasoningEffort: command.reasoning_effort || null,
          speed: command.speed || null,
        }),
      /**
       * @param {string} sessionId
       * @param {string} displayName
       */
      rename_builder_chat: (sessionId, displayName) => invoke('rename_builder_chat', { sessionId, displayName }),
      /**
       * @param {string} sessionId
       */
      archive_builder_chat: (sessionId) => invoke('archive_builder_chat', { sessionId }),
      /**
       * @param {string} sessionId
       */
      restore_builder_chat: (sessionId) => invoke('restore_builder_chat', { sessionId }),
      /**
       * @param {string} sessionId
       * @param {string} confirmation
       */
      delete_builder_chat: (sessionId, confirmation) => invoke('delete_builder_chat', { sessionId, confirmation }),
      /**
       * @param {string} campaignId
       * @param {string | null} [loadId]
       */
      snapshot: (campaignId, loadId = null) => invoke('display_snapshot', { campaignId, loadId }),
      /**
       * @param {string} campaignId
       * @param {string | null} [loadId]
       */
      player_projection: (campaignId, loadId = null) => invoke('player_projection', { campaignId, loadId }),
      /**
       * @param {string} campaignId
       * @param {number | null} afterSequence
       * @param {string | null} [loadId]
       */
      player_projection_page: (campaignId, afterSequence, loadId = null) =>
        invoke('player_projection_page', { campaignId, afterSequence, loadId }),
      /**
       * The projection after a page's newest event and its kept cards' buttons.
       * @param {string} campaignId
       * @param {number | null} afterSequence
       * @param {string | null} key
       * @param {string[]} keptCards
       * @param {string | null} [loadId]
       */
      player_projection_update: (campaignId, afterSequence, key, keptCards, loadId = null) =>
        invoke('player_projection_update', { campaignId, afterSequence, key, keptCards, loadId }),
      /**
       * @param {string} campaignId
       * @param {number | null} [afterRevision]
       * @param {string | null} [loadId]
       */
      campaign_panels: (campaignId, afterRevision = null, loadId = null) =>
        invoke('campaign_panels', { campaignId, afterRevision, loadId }),
      /**
       * Who in the campaign has a ready-made portrait: art ids and frames, never images.
       * @param {string} campaignId
       * @param {string | null} [loadId]
       */
      campaign_portraits: (campaignId, loadId = null) => invoke('campaign_portraits', { campaignId, loadId }),
      /**
       * One portrait image by art id: `{art_id, image}`, the image a `data:` URL or null.
       * @param {string} artId
       */
      portrait_image: (artId) => invoke('portrait_image', { artId }),
      /**
       * Whether the player's page needs to read again (the owner's `display_changes`).
       * @param {string} campaignId
       * @param {string} sessionId
       */
      display_changes: (campaignId, sessionId) => invoke('display_changes', { campaignId, sessionId }),
      /**
       * @param {string} loadId
       */
      cancel_display_load: (loadId) => invoke('cancel_display_load', { loadId }),
      /**
       * @param {ActionSequenceCommand} command
       */
      action_sequence: (command) =>
        invoke('action_sequence', { sessionId: command.session_id, sequenceId: command.sequence_id || null }),
      /**
       * @param {unknown} command
       */
      compose_action_sequence: (command) => invoke('compose_action_sequence', { command }),
      /**
       * @param {unknown} command
       */
      execute_action_sequence: (command) => invoke('execute_action_sequence', { command }),
      /**
       * @param {PlayerOptionsCommand} command
       */
      player_options: (command) =>
        invoke('player_options', { campaignId: command.campaign_id, queued: command.queued ?? [] }),
      /**
       * @param {PlayerActionAvailabilityCommand} command
       */
      player_action_availability: (command) =>
        invoke('player_action_availability', {
          campaignId: command.campaign_id,
          expectedRevision: command.expected_revision,
          requests: command.requests,
          queued: command.queued ?? [],
        }),
      /**
       * @param {ExecutePanelActionCommand} command
       */
      execute_panel_action: (command) =>
        invoke('execute_panel_action', {
          campaignId: command.campaign_id,
          surfaceId: command.surface_id,
          panelActionId: command.panel_action_id,
          operationId: command.operation_id,
          expectedRevision: command.expected_revision,
          selection: command.selection || null,
          sessionId: command.session_id || null,
          confirmation: command.confirmation || null,
        }),
      /**
       * @param {PreviewPanelActionCommand} command
       */
      preview_panel_action: (command) =>
        invoke('preview_panel_action', {
          campaignId: command.campaign_id,
          surfaceId: command.surface_id,
          panelActionId: command.panel_action_id,
          operationId: command.operation_id,
          expectedRevision: command.expected_revision,
          selection: command.selection || null,
          sessionId: command.session_id || null,
        }),
      /**
       * @param {PanelActionReceiptCommand} command
       */
      panel_action_receipt: (command) =>
        invoke('panel_action_receipt', {
          campaignId: command.campaign_id,
          surfaceId: command.surface_id,
          panelActionId: command.panel_action_id,
          operationId: command.operation_id,
          expectedRevision: command.expected_revision,
          selection: command.selection || null,
          sessionId: command.session_id || null,
        }),
      /**
       * @param {ExecutePlayerActionCommand} command
       */
      execute_player_action: (command) =>
        invoke('execute_player_action', {
          campaignId: command.campaign_id,
          sessionId: command.session_id,
          operationId: command.operation_id,
          expectedRevision: command.expected_revision,
          source: command.source,
          selection: command.selection,
          confirmation: command.confirmation || null,
        }),
      /**
       * @param {PreviewPlayerActionCommand} command
       */
      preview_player_action: (command) =>
        invoke('preview_player_action', {
          campaignId: command.campaign_id,
          sessionId: command.session_id,
          operationId: command.operation_id,
          expectedRevision: command.expected_revision,
          source: command.source,
          selection: command.selection,
        }),
      /**
       * @param {Record<string, unknown>} command
       */
      resolve_mechanics_choice: (command) => invoke('resolve_mechanics_choice', command),
      /**
       * @param {Record<string, unknown>} command
       */
      set_mechanics_choice_aside: (command) => invoke('set_mechanics_choice_aside', command),
      /**
       * @param {string} sessionId
       */
      session_context: (sessionId) => invoke('session_context', { sessionId }),
      /**
       * @param {string} sessionId
       * @param {string} attemptId
       * @param {string} responseId
       */
      inspect_provider_thinking: (sessionId, attemptId, responseId) =>
        invoke('inspect_provider_thinking', { sessionId, attemptId, responseId }),
      /**
       * @param {string} sessionId
       * @param {number | null} [beforeSequence]
       * @param {number} [limit]
       */
      session_history_page: (sessionId, beforeSequence = null, limit = 50) =>
        invoke('session_history_page', { sessionId, beforeSequence, limit }),
      /**
       * @param {string} sessionId
       * @param {string} messageId
       * @param {string} text
       */
      steer_session: (sessionId, messageId, text) =>
        invoke('steer_session', {
          sessionId,
          messageId,
          text,
        }),
      package_candidates: () => invoke('package_candidates'),
      /**
       * @param {string} campaignId
       */
      campaign_rules_update_options: (campaignId) => invoke('campaign_rules_update_options', { campaignId }),
      /**
       * @param {string} campaignId
       * @param {string} candidateId
       */
      preview_campaign_rules_update: (campaignId, candidateId) =>
        invoke('preview_campaign_rules_update', { campaignId, candidateId }),
      /**
       * @param {AdoptCampaignRulesUpdateCommand} command
       */
      adopt_campaign_rules_update: (command) =>
        invoke('adopt_campaign_rules_update', {
          campaignId: command.campaign_id,
          candidateId: command.candidate_id,
          activationId: command.activation_id,
          expectedRevision: command.expected_revision,
          expectedLockId: command.expected_lock_id,
          confirmation: command.confirmation,
        }),
      /**
       * @param {string} candidateId
       */
      inspect_package_candidate: (candidateId) =>
        invoke('inspect_package_candidate', {
          candidateId,
        }),
      /**
       * @param {string} candidateId
       * @param {string} packageId
       * @param {string} path
       */
      package_candidate_text: (candidateId, packageId, path) =>
        invoke('package_candidate_text', { candidateId, packageId, path }),
      /**
       * @param {string} leftCandidateId
       * @param {string} rightCandidateId
       */
      compare_package_candidates: (leftCandidateId, rightCandidateId) =>
        invoke('compare_package_candidates', { leftCandidateId, rightCandidateId }),
      /**
       * @param {string} exportId
       * @param {string} candidateId
       */
      export_package_candidate_file: (exportId, candidateId) =>
        invoke('export_package_candidate_file', { exportId, candidateId }),
      /**
       * @param {string} exportId
       * @param {string} planId
       * @param {string} expectedContentSha256
       */
      export_campaign_plan_file: (exportId, planId, expectedContentSha256) =>
        invoke('export_campaign_plan_file', { exportId, planId, expectedContentSha256 }),
      /**
       * @param {StartGuidedCampaignCommand} command
       */
      start_guided_campaign: (command) =>
        invoke('start_guided_campaign', {
          operationId: command.operation_id,
          campaignId: command.campaign_id,
          builderSessionId: command.builder_session_id,
          displayName: command.display_name,
          candidateId: command.candidate_id,
          premise: command.premise,
          settingId: command.setting_id,
          planId: command.plan_id,
          playerCharacterId: command.player_character_id,
          playerCharacter: command.player_character,
          companionIds: command.companion_ids,
          lorebooks: command.lorebooks,
          constructionIntent: command.construction_intent,
        }),
      /**
       * @param {StartGuidedCreationSubflowCommand} command
       */
      start_guided_creation_subflow: (command) =>
        invoke('start_guided_creation_subflow', {
          operationId: command.operation_id,
          campaignId: command.campaign_id,
          parentSessionId: command.parent_session_id,
          expectedConstructionRevision: command.expected_construction_revision,
          purpose: command.purpose,
          visibleAnswer: command.visible_answer,
          triggerMessageId: command.trigger_message_id || null,
          characterProfileId: command.character_profile_id || null,
          characterProfileSha256: command.character_profile_sha256 || null,
          characterArtifactId: command.character_artifact_id || null,
          characterArtifactSha256: command.character_artifact_sha256 || null,
          providerId: command.provider_id || null,
          modelId: command.model_id || null,
          reasoningEffort: command.reasoning_effort || null,
          speed: command.speed || null,
          onePrompt: command.one_prompt || null,
        }),
      /**
       * @param {string} campaignId
       * @param {string} builderSessionId
       */
      one_prompt_build_status: (campaignId, builderSessionId) =>
        invoke('one_prompt_build_status', {
          campaignId,
          builderSessionId,
        }),
      /**
       * @param {AdoptProposedCharactersCommand} command
       */
      adopt_proposed_characters: (command) =>
        invoke('adopt_proposed_characters', {
          operationId: command.operation_id,
          campaignId: command.campaign_id,
          builderSessionId: command.builder_session_id,
          choices: command.choices,
        }),
      /**
       * @param {ReturnGuidedCreationSubflowCommand} command
       */
      return_guided_creation_subflow: (command) =>
        invoke('return_guided_creation_subflow', {
          operationId: command.operation_id,
          campaignId: command.campaign_id,
          parentSessionId: command.parent_session_id,
          childSessionId: command.child_session_id,
          expectedConstructionRevision: command.expected_construction_revision,
          useResult: command.use_result,
        }),
      model_choices: () => invoke('model_choices'),
      provider_settings: () => invoke('provider_settings'),
      /**
       * @param {string} presetId
       */
      open_provider_setup: (presetId) => invoke('open_provider_setup', { presetId }),
      /**
       * @param {string} action
       * @param {unknown | null} [model]
       */
      chatgpt_connection: (action, model = null) => invoke('chatgpt_connection', { action, model }),
      /**
       * @param {string} action
       * @param {unknown | null} [options]
       */
      claude_connection: (action, options = null) => invoke('claude_connection', { action, options }),
      admin_full_audit_status: () => invoke('admin_full_audit_status'),
      /**
       * @param {number} index
       */
      admin_full_audit_record: (index) => invoke('admin_full_audit_record', { index }),
      open_admin_audit_window: () => invoke('open_admin_audit_window'),
      export_admin_audit_file: () => invoke('export_admin_audit_file'),
      /**
       * @param {boolean} enabled
       */
      set_admin_full_audit: (enabled) => invoke('set_admin_full_audit', { enabled }),
      /**
       * @param {DiscoverProviderModelsCommand} command
       */
      discover_provider_models: (command) =>
        invoke('discover_provider_models', {
          providerId: command.provider_id,
          presetId: command.preset_id,
          baseUrl: command.base_url,
          credential: command.credential,
          headers: command.headers,
          query: command.query,
          offset: command.offset,
          limit: command.limit,
        }),
      detect_local_providers: () => invoke('detect_local_providers'),
      /**
       * @param {ValidateProviderModelCommand} command
       */
      validate_provider_model: (command) =>
        invoke('validate_provider_model', {
          providerId: command.provider_id,
          presetId: command.preset_id,
          baseUrl: command.base_url,
          credential: command.credential,
          modelId: command.model_id,
          transport: command.transport,
          headers: command.headers,
        }),
      /**
       * @param {SaveProviderSettingsCommand} command
       */
      save_provider_settings: (command) =>
        invoke('save_provider_settings', {
          providerId: command.provider_id,
          presetId: command.preset_id,
          displayName: command.display_name,
          baseUrl: command.base_url,
          credential: command.credential,
          modelId: command.model_id,
          modelName: command.model_name,
          contextWindow: command.context_window,
          declaredContextWindow: command.declared_context_window,
          declaredContextSource: command.declared_context_source,
          runtimeContextWindow: command.runtime_context_window,
          runtimeContextSource: command.runtime_context_source,
          configuredContextWindow: command.configured_context_window,
          contextObservedAt: command.context_observed_at,
          declaredContextObservedAt: command.declared_context_observed_at,
          runtimeContextObservedAt: command.runtime_context_observed_at,
          configuredContextObservedAt: command.configured_context_observed_at,
          maxOutputTokens: command.max_output_tokens,
          declaredMaxOutputTokens: command.declared_max_output_tokens,
          builderOutputTokens: command.builder_output_tokens,
          transport: command.transport,
          headers: command.headers,
          supportsStreaming: command.supports_streaming,
          supportsTools: command.supports_tools,
        }),
      /**
       * @param {string} providerId
       */
      remove_provider_settings: (providerId) => invoke('remove_provider_settings', { providerId }),
      /**
       * @param {SwitchSessionModelCommand} command
       */
      switch_session_model: (command) =>
        invoke('switch_session_model', {
          sessionId: command.session_id,
          providerId: command.provider_id,
          modelId: command.model_id,
          mode: command.mode,
        }),
      /**
       * @param {SwitchSessionReasoningCommand} command
       */
      switch_session_reasoning: (command) =>
        invoke('switch_session_reasoning', {
          sessionId: command.session_id,
          effort: command.effort,
          mode: command.mode,
        }),
      /**
       * @param {SwitchSessionSpeedCommand} command
       */
      switch_session_speed: (command) =>
        invoke('switch_session_speed', {
          sessionId: command.session_id,
          speed: command.speed,
        }),
      /**
       * @param {string} providerId
       * @param {string} modelId
       */
      set_default_model: (providerId, modelId) =>
        invoke('set_default_model', {
          providerId,
          modelId,
        }),
      /**
       * @param {SetChatDefaultsCommand} command
       */
      set_chat_defaults: (command) =>
        invoke('set_chat_defaults', {
          providerId: command.provider_id,
          modelId: command.model_id,
          reasoningEffort: command.reasoning_effort,
          speed: command.speed,
        }),
      /**
       * @param {SubmitSessionInputCommand} command
       */
      submit_session_input: (command) =>
        invoke('submit_session_input', {
          sessionId: command.session_id,
          turnId: command.turn_id,
          attemptId: command.attempt_id,
          messageId: command.message_id,
          userText: command.user_text,
          oocText: command.ooc_text || null,
          allowPublicWeb: command.allow_public_web,
          builderStart: Boolean(command.builder_start),
          playerActionId: command.player_action_id || null,
          automaticResponse: Boolean(command.automatic_response),
          redirectInterruptionId: command.redirect_interruption_id || null,
          discardInterruption: Boolean(command.discard_interruption),
          campaignEndingChoice: command.campaign_ending_choice || null,
          ...(command.level_up_choice ? { levelUpChoice: command.level_up_choice } : {}),
          ...(command.builder_question_answers ? { builderQuestionAnswers: command.builder_question_answers } : {}),
        }),
      /**
       * @param {string} campaignId
       * @param {string} sessionId
       * @param {string} turnId
       * @param {unknown} [levelUpChoice] the level-up card's choices before the start
       */
      start_dm_session: (campaignId, sessionId, turnId, levelUpChoice = null) =>
        invoke('start_dm_session', {
          campaignId,
          sessionId,
          turnId,
          ...(levelUpChoice ? { levelUpChoice } : {}),
        }),
      /**
       * @param {string} sessionId
       * @param {string} ingestionId
       */
      ingest_builder_sources: (sessionId, ingestionId) =>
        invoke('ingest_builder_sources', {
          sessionId,
          ingestionId,
        }),
      /**
       * @param {string} campaignId
       * @param {string} attemptId
       */
      interrupt_stream: (campaignId, attemptId) =>
        invoke('interrupt_stream', {
          campaignId,
          attemptId,
        }),
      /**
       * @param {string} campaignId
       * @param {string} attemptId
       */
      interrupt_provider_stream: (campaignId, attemptId) =>
        invoke('interrupt_provider_stream', { campaignId, attemptId }),
      /**
       * @param {string} campaignId
       * @param {string} attemptId
       * @param {number} attachmentGeneration
       */
      disconnect_stream: (campaignId, attemptId, attachmentGeneration) =>
        invoke('disconnect_stream', {
          campaignId,
          attemptId,
          attachmentGeneration,
        }),
      /**
       * @param {string} campaignId
       * @param {string} attemptId
       * @param {number | null} attachmentGeneration
       */
      disconnect_provider_stream: (campaignId, attemptId, attachmentGeneration) =>
        invoke('disconnect_provider_stream', { campaignId, attemptId, attachmentGeneration }),
      /**
       * @param {string} campaignId
       * @param {string} attemptId
       * @param {number | null} attachmentGeneration
       */
      stream_heartbeat: (campaignId, attemptId, attachmentGeneration) =>
        invoke('stream_heartbeat', {
          campaignId,
          attemptId,
          attachmentGeneration,
        }),
      /**
       * @param {string} campaignId
       * @param {string} attemptId
       * @param {number | null} attachmentGeneration
       */
      provider_stream_heartbeat: (campaignId, attemptId, attachmentGeneration) =>
        invoke('provider_stream_heartbeat', { campaignId, attemptId, attachmentGeneration }),
      /**
       * @param {string} campaignId
       * @param {string} attemptId
       */
      narration_attempt_status: (campaignId, attemptId) =>
        invoke('narration_attempt_status', { campaignId, attemptId }),
      /**
       * @param {string} campaignId
       * @param {string} attemptId
       */
      provider_stream_status: (campaignId, attemptId) => invoke('provider_stream_status', { campaignId, attemptId }),
      /**
       * @param {string} campaignId
       * @param {string} failedAttemptId
       */
      retryable_interruption: (campaignId, failedAttemptId) =>
        invoke('retryable_interruption', {
          campaignId,
          failedAttemptId,
        }),
      /**
       * @param {string} sessionId
       * @param {string} interruptionId
       * @param {string} retryId
       */
      manual_retry_session: (sessionId, interruptionId, retryId) =>
        invoke('manual_retry_session', { sessionId, interruptionId, retryId }),
      /**
       * @param {string} campaignId
       * @param {string} attemptId
       * @param {number} acknowledgedSequence
       * @param {number} attachmentGeneration
       */
      reconnect_stream: (campaignId, attemptId, acknowledgedSequence, attachmentGeneration) =>
        invoke('reconnect_stream', {
          campaignId,
          attemptId,
          acknowledgedSequence,
          attachmentGeneration,
        }),
      /**
       * @param {string} campaignId
       * @param {string} attemptId
       * @param {number | null} attachmentGeneration
       */
      reconnect_provider_stream: (campaignId, attemptId, attachmentGeneration) =>
        invoke('reconnect_provider_stream', { campaignId, attemptId, attachmentGeneration }),
      /**
       * @param {string} installId
       */
      install_package_file: (installId) => invoke('install_package_file', { installId }),
      preview_character_card_file: () => invoke('preview_character_card_file'),
      /**
       * @param {string} digest
       * @param {number | null} [item] which of a file's several characters
       * @param {string} [characterNote] the character's note as the player left it, when the file has one
       * @param {string} [lorebookName] the lorebook's name, when the file is one
       */
      confirm_character_card_import: (digest, item = null, characterNote = undefined, lorebookName = undefined) =>
        invoke('confirm_character_card_import', { sourceSha256: digest, item, characterNote, lorebookName }),
      /**
       * @param {StartImportRepairCommand} command
       */
      start_import_repair: (command) =>
        invoke('start_import_repair', {
          repairId: command.repair_id,
          operationId: command.operation_id,
          providerId: command.provider_id,
          modelId: command.model_id,
          reasoningEffort: command.reasoning_effort || null,
          speed: command.speed || null,
        }),
      /** @param {StartCampaignRepairCommand} command */
      start_campaign_repair: (command) =>
        invoke('start_campaign_repair', {
          campaignId: command.campaign_id,
          operationId: command.operation_id,
          entry: command.entry,
          providerId: command.provider_id,
          modelId: command.model_id,
          reasoningEffort: command.reasoning_effort || null,
          speed: command.speed || null,
        }),
      /** @param {string} sessionId */
      campaign_repair_review: (sessionId) => invoke('campaign_repair_review', { sessionId }),
      /** @param {string} campaignId */
      cancel_campaign_repair: (campaignId) => invoke('cancel_campaign_repair', { campaignId }),
      /** @param {string} campaignId */
      apply_campaign_repair: (campaignId) => invoke('apply_campaign_repair', { campaignId }),
      /** @param {string} recoveryId */
      campaign_file_repair_offer: (recoveryId) => invoke('campaign_file_repair_offer', { recoveryId }),
      /** @param {StartCampaignFileRepairCommand} command */
      start_campaign_file_repair: (command) =>
        invoke('start_campaign_file_repair', {
          recoveryId: command.recovery_id,
          operationId: command.operation_id,
          providerId: command.provider_id,
          modelId: command.model_id,
          reasoningEffort: command.reasoning_effort || null,
          speed: command.speed || null,
        }),
      /** @param {string} sessionId */
      apply_campaign_file_repair: (sessionId) => invoke('apply_campaign_file_repair', { sessionId }),
      /** @param {string} campaignId */
      list_repair_backups: (campaignId) => invoke('list_repair_backups', { campaignId }),
      /** @param {string} campaignId @param {string} backupId @param {string} operationId */
      restore_repair_backup: (campaignId, backupId, operationId) =>
        invoke('restore_repair_backup', { campaignId, backupId, operationId }),
      /** @param {string} campaignId @param {string} backupId */
      delete_repair_backup: (campaignId, backupId) => invoke('delete_repair_backup', { campaignId, backupId }),
      /**
       * @param {CreateGuidedCampaignDraftCommand} command
       */
      create_guided_campaign_draft: (command) =>
        invoke('create_guided_campaign_draft', {
          operationId: command.operation_id,
          displayName: command.display_name,
          providerId: command.provider_id,
          modelId: command.model_id,
        }),
      /**
       * @param {NavigateGuidedCampaignDraftCommand} command
       */
      navigate_guided_campaign_draft: (command) =>
        invoke('navigate_guided_campaign_draft', {
          operationId: command.operation_id,
          campaignId: command.campaign_id,
          builderSessionId: command.builder_session_id,
          expectedConstructionRevision: command.expected_construction_revision,
          targetStep: command.target_step,
        }),
      /**
       * @param {AdvanceGuidedCampaignDraftCommand} command
       */
      advance_guided_campaign_draft: (command) =>
        invoke('advance_guided_campaign_draft', {
          operationId: command.operation_id,
          campaignId: command.campaign_id,
          builderSessionId: command.builder_session_id,
          expectedConstructionRevision: command.expected_construction_revision,
          currentStep: command.current_step,
          visibleAnswer: command.visible_answer,
          answer: command.answer,
        }),
      /**
       * @param {string} builderSessionId
       * @param {string} contributionStep
       */
      guided_campaign_contribution: (builderSessionId, contributionStep) =>
        invoke('guided_campaign_contribution', {
          builderSessionId,
          contributionStep,
        }),
      /**
       * @param {SaveReusableCampaignPlanCommand} command
       */
      save_reusable_campaign_plan: (command) =>
        invoke('save_reusable_campaign_plan', {
          operationId: command.operation_id,
          campaignId: command.campaign_id,
          builderSessionId: command.builder_session_id,
          expectedConstructionRevision: command.expected_construction_revision,
          title: command.title,
        }),
      /**
       * @param {ConfirmNewCampaignCommand} command
       */
      confirm_new_campaign: (command) =>
        invoke('confirm_new_campaign', {
          operationId: command.operation_id,
          displayName: command.display_name,
          candidateId: command.candidate_id,
          turnId: command.turn_id,
          providerId: command.provider_id,
          modelId: command.model_id,
        }),
      /**
       * @param {BeginCampaignConstructionCommand} command
       */
      begin_campaign_construction: (command) =>
        invoke('begin_campaign_construction', {
          operationId: command.operation_id,
          campaignId: command.campaign_id,
          lane: command.lane,
          expectedRevision: command.expected_revision,
          canonicalInput: command.canonical_input || {},
        }),
      /**
       * @param {string} campaignId
       * @param {string} dmProviderId
       * @param {string} dmModelId
       * @param {FinalizeCampaignConstructionStart | null} [start]
       */
      finalize_campaign_construction: (campaignId, dmProviderId, dmModelId, start = null) =>
        invoke('finalize_campaign_construction', {
          campaignId,
          dmProviderId,
          dmModelId,
          reasoningEffort: start?.reasoning_effort || null,
          speed: start?.speed || null,
        }),
      /**
       * @param {string} campaignId
       */
      catalog: (campaignId) => invoke('catalog', { campaignId }),
      /**
       * @param {string} sessionId
       */
      stop_agent_session: (sessionId) => invoke('stop_agent_session', { sessionId }),
      /**
       * @param {string} sessionId
       */
      resume_agent_session: (sessionId) => invoke('resume_agent_session', { sessionId }),
      /**
       * @param {string} operationId
       * @param {string} campaignId
       * @param {string} displayName
       * @param {number} expectedRevision
       */
      rename_campaign: (operationId, campaignId, displayName, expectedRevision) =>
        invoke('rename_campaign', { operationId, campaignId, displayName, expectedRevision }),
      /**
       * @param {string} operationId
       * @param {string} campaignId
       * @param {number} expectedRevision
       * @param {string | null} designatedSessionId
       */
      archive_campaign: (operationId, campaignId, expectedRevision, designatedSessionId) =>
        invoke('archive_campaign', { operationId, campaignId, expectedRevision, designatedSessionId }),
      /**
       * @param {string} operationId
       * @param {string} campaignId
       * @param {number} expectedRevision
       * @param {string | null} sessionId
       */
      restore_archived_campaign: (operationId, campaignId, expectedRevision, sessionId) =>
        invoke('restore_archived_campaign', { operationId, campaignId, expectedRevision, sessionId }),
      /**
       * @param {string} operationId
       * @param {string} campaignId
       * @param {number} expectedRevision
       * @param {string | null} designatedSessionId
       */
      trash_campaign: (operationId, campaignId, expectedRevision, designatedSessionId) =>
        invoke('trash_campaign', { operationId, campaignId, expectedRevision, designatedSessionId }),
      /**
       * @param {string} operationId
       * @param {string} campaignId
       * @param {number} expectedRevision
       */
      restore_trashed_campaign: (operationId, campaignId, expectedRevision) =>
        invoke('restore_trashed_campaign', { operationId, campaignId, expectedRevision }),
      /**
       * @param {string} operationId
       * @param {string} campaignId
       * @param {number} expectedRevision
       * @param {string} confirmation
       */
      purge_campaign: (operationId, campaignId, expectedRevision, confirmation) =>
        invoke('purge_campaign', { operationId, campaignId, expectedRevision, confirmation }),
      /**
       * @param {string} backupId
       */
      backup_authority: (backupId) => invoke('backup_authority', { backupId }),
      /**
       * @param {string} exportId
       * @param {string} operationId
       * @param {string} campaignId
       * @param {boolean | null} [includeThinking]
       */
      export_campaign: (exportId, operationId, campaignId, includeThinking = false) =>
        invoke('export_campaign', {
          exportId,
          operationId,
          campaignId,
          includeThinking,
        }),
      /**
       * @param {string} exportId
       * @param {string} operationId
       * @param {string} campaignId
       * @param {boolean | null} [includeThinking]
       */
      export_campaign_file: (exportId, operationId, campaignId, includeThinking = false) =>
        invoke('export_campaign_file', { exportId, operationId, campaignId, includeThinking }),
      /**
       * @param {string} exportId
       * @param {string} recoveryId
       */
      recover_campaign: (exportId, recoveryId) =>
        invoke('recover_campaign', {
          exportId,
          recoveryId,
        }),
      /**
       * @param {string} recoveryId
       */
      recover_campaign_file: (recoveryId) => invoke('recover_campaign_file', { recoveryId }),
    };
    const page = /** @type {any} */ (window);
    return page.__sylviaBrowserInvoke ? page.SylviaWebUI.decorateBridge(bridge) : bridge;
  }

  // ---- Public API ----
  /** @type {any} */ (window).SylviaHost = Object.freeze({ COMMANDS, transport, using, createBridge });
})();
