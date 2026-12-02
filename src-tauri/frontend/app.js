/* ============================================================
   Sylvia GM — Canonical Frontend (F6C tracer bullet)
   ============================================================
   The renderer is SECRETLESS:
     - No bearer token, port number, or database path appears here.
     - The bridge (createHostBridge) is a thin JS façade over one owner
       transport, invoke(command, args); host-commands.js (SylviaHost) says
       where that transport comes from.  Its methods map 1:1 to the authority
       commands and return authoritative projections only.
     - The frontend never invents client-side truth.  Every render is a
       verbatim projection of data the owner returned.
     - Stop, manual Retry, and reconnect/replay are invoked exclusively
       through bridge commands (interrupt_stream / manual_retry_session /
       reconnect_stream), never via local fallback logic.
     - No automatic retry/fallback.  No D&D/TTRPG assumptions in any
       global or no-rules surface.
   Private diagnostics are Inspector-only and never appear in the
   player-facing chronology.
   ============================================================ */

const SylviaGMFrontend = (() => {
  'use strict';

  // ---- Imports ----
  const { DISCONNECTED_STREAM_KEY, controllers, state } = window.SylviaState;
  const {
    $, escapeHtml, friendlyCommandError, narrationProjectionIdentity, ownerErrorText,
    renderNarrationMarkdown,
  } = window.SylviaDom;
  const {
    activityIsWorking, anySessionIsWorking, beginSessionActivity, currentActivity,
    ensureSessionActivity, selectedActivity, selectedActivityMatches, selectedSessionIsWorking,
    selectedStatus, setInlineStatus, setWebResearchPermission, webResearchPermission,
  } = window.SylviaSessionActivity;
  const { composerTextReplaced, currentDictation, initDictation } = window.SylviaDictationControls;
  const {
    beginModelConnection, chatgptAccountSnapshot, clearStaleDiscoveredProviderCapacity, closeSettings,
    continueModelConnection, copyVisibleAdminAudit, detectLocalProviders,
    discoverSelectedProviderModels, editConfiguredProvider, exportAdminAudit, initTheme,
    openAdminAuditWindow, openClaudeTerms, openProviderSetup, openSettings, refreshAdminAudit,
    refreshApplicationInfo, refreshProviderSettings, removeConfiguredProvider, renderAdminAuditTraces,
    renderChatGPTCapacity, renderProviderCapacity, renderSelectedProviderPreset, resetModelsPage,
    saveSelectedProvider, selectChatGPTModel, selectClaudeModel, selectDiscoveredProviderModel,
    selectedChatGPTFacts, setTheme, showAccountView, showAddModelChoices, showModelEditorStep,
    showModelsOverview, showSettingsTab, toggleAdminAudit, updateChatGPTConnection,
    updateClaudeConnection, updateConfiguredProviderCapacity, useExistingModelConnection,
    validateSelectedProvider,
  } = window.SylviaSettingsProviders;
  const {
    chooseChatStart, closeChatModelPicker, closeReasoningPicker, defaultModelChoice,
    refreshModelChoices, renderChatDefaultChoices, renderChatModelPicker, selectedModelChoice,
    setSelectedDefaultModel, switchSelectedSessionModel, switchSessionReasoning, switchSessionSpeed,
    updateModelSwitchButtons,
  } = window.SylviaSettingsModels;
  const {
    compareRulesetCandidates, confirmSelectedCharacterCard, exportRulesetCandidate,
    inspectSelectedRulesetCandidate, installSelectedPackage, previewRulesetFile,
    previewSelectedCharacterCard, refreshRulesetBrowser, selectRulesetPackage, startImportRepair,
    updateRulesetCompareButton,
  } = window.SylviaRulesetBrowser;
  const {
    campaignOpenSession, concisePackageLabel, openBuilderChat, recentCampaign, refreshBuilderChats,
    refreshCampaignIndex, refreshNavigationIndexes, renderBuilderChatRail, renderHome, showHome,
    updateCampaignSetupControl,
  } = window.SylviaCampaignIndex;
  const {
    ACTION_QUEUE_PANEL_ID, gamePanels, panelLayout, panelWindowBridge, publishPanelWorkspace,
    savePanelLayout,
  } = window.SylviaGamePanels;
  const { sequenceLanes } = window.SylviaActionQueue;
  const { openCampaign } = window.SylviaSessionView;
  const { toolResultMarkup } = window.SylviaResultCards;
  const {
    groupedAgentActivity, narrationNoticeKey, narrationNotices, renderBuilderSession,
    renderPlayerProjection, withActMarkers, withCampaignEnding,
  } = window.SylviaSessionRender;
  const {
    adaptSelectedCharacterProfile, advanceConstructionInterview, currentConstructionStepId,
    deleteReusableLibraryEntry, deleteSelectedReusablePlan, exportSelectedCampaignPlan,
    hideConstructionPanel, initStarterCharacterControls, latestCampaignInterviewState,
    persistSelectedPendingParty, renderCharacterProfiles, reselectCampaignParty,
    resolveCampaignCreationOptions, resumeGuidedCampaignDraft, retreatConstructionInterview,
    returnCreationSubflow, saveReusableCampaignPlan, savedPlanCopyLabel, showConstructionPanel,
    startCreationSubflow, updateCampaignPartyActionAvailability, updateCharacterProfileControls,
    updateConstructionCompatibility, updateConstructionMode, updateConstructionPlans,
    updateReusableLibraryDeleteControls,
  } = window.SylviaCampaignConstruction;
  const {
    appendCampaignSequel, archiveSelectedCampaign, attachBuilderSources, authorCampaignSequel,
    beginConstruction, createNoRulesCampaign, exportSelectedCampaign, finalizeSelectedConstruction,
    openCampaignSequel, openReadyCampaign, previewCampaignSequel, purgeSelectedCampaign,
    recoverCampaignFile, refreshSelectedCampaign, refreshSequelConfirmation,
    refreshSessionInputAdmission, renameSelectedCampaign, resetSequelReview, restoreSelectedCampaign,
    resumeSelectedSession, selectedIndexEntry, selectedSessionEntry, startBuilderChat,
    startCampaignBuilder, stopSelectedSession, trashSelectedCampaign,
  } = window.SylviaCampaignActions;
  // ---- End of imports ----

  document.addEventListener('pointerdown', () => {
    if (!window.__sylviaPanelContext) gamePanels().effects.unlockAudio();
  }, { capture: true });
  document.addEventListener('keydown', () => {
    if (!window.__sylviaPanelContext) gamePanels().effects.unlockAudio();
  }, { capture: true });
  let characterChat = null;

  // The main window's bridge to the desktop host (or the local WebUI): host-commands.js.
  function createHostBridge() {
    return window.SylviaHost.createBridge();
  }

  // ---- Init ----
  async function init() {
    if (window.__sylviaPanelContext) {
      state.bridge = panelWindowBridge();
      try {
        await gamePanels().init();
      } catch (error) {
        setInlineStatus(`Could not load campaign panels: ${ownerErrorText(error)}. Close this window to return the panels to the sidebar, then try again.`, 'panels');
      }
      return;
    }
    // The bridge wraps the host's transport (SylviaHost.transport). A Node startup test may instead
    // supply a finished bridge object as window.__sylviaGMBridge. With neither (e.g. opened
    // outside the Tauri shell) the overlay stays visible and the frontend does nothing — it
    // never guesses a port or invents an endpoint.
    state.bridge = window.__sylviaGMBridge || createHostBridge();
    if (!state.bridge) {
      $('connecting-overlay').classList.remove('hidden');
      $('connecting-overlay').querySelector('.connecting-text').textContent =
        'Starting Sylvia GM…';
      // Poll lightly — the host may inject the bridge shortly after load.
      setTimeout(() => { void init(); }, 500);
      return;
    }
    let updateStartup = { pending: false };
    try {
      if (state.bridge.desktop_update_startup_state) {
        updateStartup = await state.bridge.desktop_update_startup_state();
        if (!updateStartup || typeof updateStartup.pending !== 'boolean' ||
            (updateStartup.pending && !/^[0-9a-f]{32}$/.test(updateStartup.operation_id || '')))
          throw new Error('Invalid startup state');
      }
    } catch (_error) {
      $('connecting-overlay').classList.remove('hidden');
      $('connecting-overlay').querySelector('.connecting-text').textContent =
        'Update startup status is unavailable. Close Sylvia and use update recovery.';
      return;
    }
    const startupFrameWasInert = $('session-frame').inert;
    if (updateStartup.pending) $('session-frame').inert = true;
    try {
      // Load local text before wiring compose controls; restoration never submits it.
      state.desktopDrafts = window.SylviaDesktopDrafts?.mount(state.bridge, {
        sessionDrafts: state.sessionDrafts, builderQuestionDrafts: state.builderQuestionDrafts,
        failed: () => {
          $('desktop-draft-status').textContent = 'Unsent drafts could not be saved. Keep this window open until saving succeeds.';
          $('desktop-draft-status').hidden = false;
        },
        saved: () => { $('desktop-draft-status').hidden = true; },
      });
      const draftsLoaded = await state.desktopDrafts?.load();
      if (updateStartup.pending && draftsLoaded !== true) throw new Error('Draft restoration unavailable');
      // Handshake already verified by the host before injection.
      if (!updateStartup.pending) $('connecting-overlay').classList.add('hidden');
      $('session-frame').style.display = 'flex';
      wireControls();
      window.SylviaLocalDiagnostics?.init(state.bridge);
      state.desktopUpdater = window.SylviaDesktopUpdates?.mount($('desktop-updates'), state.bridge,
        async operationId => {
          const frame = $('session-frame'), wasInert = frame.inert;
          let closing = false;
          frame.inert = true;
          try {
            if (typeof state.desktopDrafts?.rememberUpdate !== 'function') throw new Error('Draft saving unavailable');
            saveSelectedSessionDraft();
            await state.desktopDrafts.rememberUpdate(operationId, {
              kind: state.view === 'session' && state.activeSessionId ? 'session' : 'home',
              campaign_id: state.view === 'session' ? state.activeCampaignId || null : null,
              session_id: state.view === 'session' ? state.activeSessionId || null : null,
            });
            const result = await state.bridge.desktop_update_install(operationId);
            closing = ['closing', 'owner_closed', 'owner_unavailable'].includes(result?.status);
            if (closing && result?.status !== 'closing') {
              $('connecting-overlay').classList.remove('hidden');
              $('connecting-overlay').querySelector('.connecting-text').textContent =
                'Sylvia cannot continue using its data owner, and the update could not finish. Saved work and recovery files are retained. Close this window and use update recovery.';
            }
            return result;
          } finally { if (!closing) frame.inert = wasInert; }
        });
      controllers.localSupportReport = window.SylviaSupportReport?.init(state.bridge);
      initTheme();
      initSidebarResize();
      await gamePanels().init();
      await refreshApplicationInfo();
      await refreshProviderSettings();
      await refreshModelChoices();
      await refreshNavigationIndexes();
    } catch (error) {
      if (!updateStartup.pending) throw error;
      $('connecting-overlay').classList.remove('hidden');
      $('connecting-overlay').querySelector('.connecting-text').textContent =
        'The updated app could not finish opening your saved state. Close Sylvia and use update recovery.';
      return;
    }
    if (updateStartup.pending) {
      // A restart restores saved presentation, never a provider submission or action queue.
      showHome();
      try {
        for (;;) {
          const confirmed = await state.bridge.desktop_update_confirm_startup();
          if (confirmed?.status === 'confirmed') break;
          if (confirmed?.status !== 'waiting_for_helper') throw new Error('Startup unconfirmed');
          $('connecting-overlay').querySelector('.connecting-text').textContent =
            'Finishing the application update.';
          await new Promise(resolve => setTimeout(resolve, 250));
        }
        try { await restoreUpdateView(updateStartup.operation_id); }
        catch (_error) {
          showHome();
          setInlineStatus('The application updated, but the previous view could not load. Open it from Home; saved history is retained.');
        }
      } catch (error) {
        const rejection = typeof error === 'string' ? error : error?.message;
        const code = typeof rejection === 'string' ? /^([a-z_]{1,64}):/.exec(rejection)?.[1] : null;
        $('connecting-overlay').classList.remove('hidden');
        $('connecting-overlay').querySelector('.connecting-text').textContent =
          'Update startup could not be confirmed. Close Sylvia and use update recovery.' +
          (code ? ` Error code: ${code}.` : '');
        return;
      }
      $('session-frame').inert = startupFrameWasInert;
      $('connecting-overlay').classList.add('hidden');
    } else {
      await restoreDisconnectedStream();
      showHome();
    }
    // Periodically refresh the navigation rails without monopolizing the owner lane.
    setInterval(() => {
      // Keep the owner command lane clear for stream heartbeats. Large local-model
      // prefills can make index reads slow enough to queue past the attachment lease.
      if (anySessionIsWorking()) return;
      void refreshNavigationIndexes();
    }, 15000);
  }

  // Restore presentation through read-only opens; no guided draft continuation or stream replay.
  async function restoreUpdateView(operationId) {
    const saved = state.desktopDrafts?.updateView?.(operationId);
    if (saved?.kind !== 'session') return;
    if (saved.campaign_id) {
      const campaign = state.campaigns.find(item => item.campaign_id === saved.campaign_id &&
        item.lifecycle === 'active' && item.sessions?.some(session => session.session_id === saved.session_id));
      if (campaign) await openCampaign(saved.campaign_id, saved.session_id, { restoreOnly: true });
    } else if (state.builderChats.some(chat => chat.session?.session_id === saved.session_id &&
        chat.session.status !== 'stopped')) {
      await openBuilderChat(saved.session_id);
    }
  }

  function wireControls() {
    if (state.controlsWired) return;
    state.controlsWired = true;
    initComposerResize();

    document.querySelectorAll('.theme-btn').forEach((button) => {
      button.addEventListener('click', () => setTheme(button.dataset.theme));
    });
    $('open-settings-btn').addEventListener('click', () => openSettings());
    $('close-settings-btn').addEventListener('click', closeSettings);
    document.querySelectorAll('[data-settings-tab]').forEach((button) => {
      button.addEventListener('click', () => {
        showSettingsTab(button.dataset.settingsTab);
        if (button.dataset.settingsTab === 'admin') void refreshAdminAudit();
        if (button.dataset.settingsTab === 'packages') void refreshRulesetBrowser();
      });
    });
    $('settings-overlay').addEventListener('click', (event) => {
      if (event.target === $('settings-overlay')) closeSettings();
    });
    // Arrow keys move between sections while focus is in the section list (vertical or narrow strip).
    document.querySelector('.settings-nav')?.addEventListener('keydown', (event) => {
      const keys = ['ArrowDown', 'ArrowRight', 'ArrowUp', 'ArrowLeft', 'Home', 'End'];
      if (!keys.includes(event.key) || event.altKey || event.ctrlKey || event.metaKey) return;
      const tabs = [...document.querySelectorAll('[data-settings-tab]')].filter(tab => !tab.disabled);
      const current = tabs.indexOf(document.activeElement);
      if (current < 0) return;
      const next = event.key === 'Home' ? 0 : event.key === 'End' ? tabs.length - 1
        : (current + (['ArrowDown', 'ArrowRight'].includes(event.key) ? 1 : -1) + tabs.length) % tabs.length;
      event.preventDefault();
      tabs[next].focus();
      tabs[next].click();
    });
    document.addEventListener('keydown', (event) => {
      if ($('settings-overlay').hidden) return;
      if (event.key === 'Escape') {
        closeSettings();
        return;
      }
      if (event.key !== 'Tab') return;
      // Disclosure summaries are stops; controls inside a closed disclosure are not.
      const focusable = [...$('settings-overlay').querySelectorAll(
        'button:not(:disabled), select:not(:disabled), input:not(:disabled), ' +
        'textarea:not(:disabled), summary, [tabindex]:not([tabindex="-1"])'
      )].filter((element) => element.offsetParent !== null &&
        !element.closest('details:not([open]) > :not(summary)'));
      if (focusable.length === 0) return;
      const current = focusable.indexOf(document.activeElement);
      const next = event.shiftKey
        ? (current <= 0 ? focusable.length - 1 : current - 1)
        : (current === focusable.length - 1 ? 0 : current + 1);
      event.preventDefault();
      focusable[next].focus();
    });
    $('install-package-btn').addEventListener('click', () => { void installSelectedPackage(); });
    $('import-character-card-btn').addEventListener('click', () => { void previewSelectedCharacterCard(); });
    $('confirm-character-card-btn').addEventListener('click', () => { void confirmSelectedCharacterCard(); });
    $('cancel-character-card-btn').addEventListener('click', () => {
      if (state.characterCardBusy) return;
      state.pendingCharacterCard = null; $('character-card-preview').hidden = true;
    });
    $('repair-import-btn').addEventListener('click', () => { void startImportRepair(); });
    $('ruleset-refresh-btn').addEventListener('click', () => { void refreshRulesetBrowser(); });
    $('ruleset-candidate-select').addEventListener('change', () => {
      void inspectSelectedRulesetCandidate();
    });
    $('ruleset-compare-select').addEventListener('change', updateRulesetCompareButton);
    $('ruleset-compare-btn').addEventListener('click', () => { void compareRulesetCandidates(); });
    $('ruleset-export-btn').addEventListener('click', () => { void exportRulesetCandidate(); });
    $('ruleset-package-list').addEventListener('click', (event) => {
      const button = event.target.closest('[data-ruleset-package-index]');
      if (button) selectRulesetPackage(Number(button.dataset.rulesetPackageIndex));
    });
    $('ruleset-file-list').addEventListener('click', (event) => {
      const button = event.target.closest('[data-ruleset-file-path]');
      if (button && !button.disabled) void previewRulesetFile(button.dataset.rulesetFilePath);
    });
    $('provider-preset').addEventListener('change', () => {
      state.modelEditor = { ...state.modelEditor, providerId: null, modelId: null };
      renderSelectedProviderPreset();
    });
    $('add-model-btn').addEventListener('click', showAddModelChoices);
    document.querySelectorAll('[data-models-back]').forEach(button =>
      button.addEventListener('click', () => showModelsOverview()));
    document.querySelectorAll('[data-model-route]').forEach(button =>
      button.addEventListener('click', () => beginModelConnection(button.dataset.modelRoute)));
    $('use-existing-provider-btn').addEventListener('click', useExistingModelConnection);
    $('provider-continue-btn').addEventListener('click', () => { void continueModelConnection(); });
    $('provider-setup-btn').addEventListener('click', () => { void openProviderSetup(); });
    $('provider-edit-connection-btn').addEventListener('click', () => showModelEditorStep('connection'));
    $('provider-manual-entry-btn').addEventListener('click', () => {
      showModelEditorStep('model');
      $('provider-manual-model').open = true;
      $('provider-model-id').focus();
    });
    $('set-added-model-default-btn').addEventListener('click', () => {
      const saved = state.savedModelNotice;
      const index = state.modelChoices.findIndex(choice => choice.provider_id === saved?.provider_id &&
        choice.model_id === saved?.canonical_model_id);
      if (index < 0) return;
      $('model-choice').value = String(index);
      renderChatDefaultChoices();
      void setSelectedDefaultModel();
    });
    document.querySelectorAll('[data-chatgpt-action]').forEach((button) => {
      button.addEventListener('click', () => updateChatGPTConnection(button.dataset.chatgptAction));
    });
    $('open-account-signin-btn').addEventListener('click', () => {
      state.pendingChatGPTModelId = '';
      state.accountView = 'chatgpt';
      showSettingsTab('accounts');
    });
    $('open-claude-signin-btn').addEventListener('click', () => {
      state.pendingClaudeModel = { id: '', context_window: null };
      state.accountView = 'claude';
      showSettingsTab('accounts');
    });
    document.querySelectorAll('[data-account-view]').forEach((button) => {
      button.addEventListener('click', () => showAccountView(button.dataset.accountView));
    });
    document.querySelectorAll('[data-claude-action]').forEach((button) => {
      button.addEventListener('click', () => updateClaudeConnection(button.dataset.claudeAction, button.dataset.claudeAccount));
    });
    document.querySelectorAll('[data-claude-alias]').forEach((button) => {
      button.addEventListener('click', () => {
        $('claude-model-id').value = button.dataset.claudeAlias;
        selectClaudeModel();
        $('claude-model-id').focus();
      });
    });
    $('claude-model-id').addEventListener('input', selectClaudeModel);
    $('claude-terms-btn').addEventListener('click', () => { void openClaudeTerms(); });
    $('claude-api-route-btn').addEventListener('click', () => {
      resetModelsPage();
      showSettingsTab('models');
      beginModelConnection('api');
      if ([...$('provider-preset').options].some(option => option.value === 'anthropic')) {
        $('provider-preset').value = 'anthropic';
        $('provider-preset').dispatchEvent(new Event('change'));
      }
    });
    $('account-models-btn').addEventListener('click', () => showModelsOverview());
    $('chatgpt-model-choice').addEventListener('change', selectChatGPTModel);
    ['chatgpt-model-context', 'chatgpt-model-output'].forEach(id =>
      $(id).addEventListener('input', renderChatGPTCapacity));
    $('chatgpt-automatic-limits-btn').addEventListener('click', () => {
      const facts = selectedChatGPTFacts();
      if (facts.context) $('chatgpt-model-context').value = '';
      if (facts.output) $('chatgpt-model-output').value = '';
      renderChatGPTCapacity();
    });
    $('discover-provider-models-btn').addEventListener('click', () => {
      void discoverSelectedProviderModels();
    });
    $('load-more-provider-models-btn').addEventListener('click', () => {
      void discoverSelectedProviderModels(true);
    });
    $('provider-discovered-models').addEventListener('change', selectDiscoveredProviderModel);
    $('provider-context-window').addEventListener('input', updateConfiguredProviderCapacity);
    $('provider-use-declared-context').addEventListener('click', () => {
      const declared = state.providerCapacity?.declared;
      if (!declared) return;
      $('provider-model-advanced').open = true;
      $('provider-context-window').value = String(declared);
      updateConfiguredProviderCapacity();
      $('provider-context-window').focus();
    });
    $('provider-output-limit').addEventListener('input', () => renderProviderCapacity());
    $('provider-automatic-limits-btn').addEventListener('click', () => {
      $('provider-context-window').value = '';
      $('provider-output-limit').value = '';
      $('provider-builder-output-limit').value = '';
      updateConfiguredProviderCapacity();
    });
    $('provider-model-id').addEventListener('input', clearStaleDiscoveredProviderCapacity);
    $('detect-local-providers-btn').addEventListener('click', () => {
      void detectLocalProviders();
    });
    $('validate-provider-btn').addEventListener('click', () => {
      void validateSelectedProvider();
    });
    $('save-provider-btn').addEventListener('click', () => { void saveSelectedProvider(); });
    $('toggle-admin-audit-btn').addEventListener('click', () => { void toggleAdminAudit(); });
    $('refresh-admin-audit-btn').addEventListener('click', () => { void refreshAdminAudit(); });
    $('open-admin-audit-btn').addEventListener('click', () => { void openAdminAuditWindow(); });
    $('admin-audit-search').addEventListener('input', renderAdminAuditTraces);
    $('copy-admin-audit-btn').addEventListener('click', () => { void copyVisibleAdminAudit(); });
    $('export-admin-audit-btn').addEventListener('click', () => { void exportAdminAudit(); });
    $('configured-provider-list').addEventListener('click', (event) => {
      const model = event.target.closest('[data-edit-model]');
      if (model) {
        const provider = state.providerSettings?.configured?.find(item => item.provider_id === model.dataset.modelProvider);
        if (provider) beginModelConnection(provider.mode === 'local' ? 'local' : 'api', provider.provider_id, model.dataset.editModel);
        return;
      }
      const add = event.target.closest('[data-add-provider]');
      if (add) {
        const provider = state.providerSettings?.configured?.find(item => item.provider_id === add.dataset.addProvider);
        if (provider) beginModelConnection(provider.mode === 'local' ? 'local' : 'api', provider.provider_id);
        return;
      }
      const edit = event.target.closest('[data-edit-provider]');
      if (edit) {
        editConfiguredProvider(edit.dataset.editProvider);
        return;
      }
      const button = event.target.closest('[data-remove-provider]');
      if (button) void removeConfiguredProvider(button.dataset.removeProvider);
    });
    $('home-btn').addEventListener('click', showHome);
    $('rail-play-btn')?.addEventListener('click', playLatestCampaign);
    $('rail-builder-btn')?.addEventListener('click', openBuilderMode);
    $('rail-library-btn')?.addEventListener('click', () => openSettings('packages'));
    $('rail-settings-btn')?.addEventListener('click', () => openSettings());
    $('story-rail-btn')?.addEventListener('click', () => setSidebarCollapsed('story', false));
    $('queue-badge')?.addEventListener('click', revealQueuedActions);
    document.querySelectorAll('[data-view-mode]').forEach((button) =>
      button.addEventListener('click', () => selectViewMode(button.dataset.viewMode)));
    for (const side of ['left', 'right']) {
      $(`toggle-${side}-sidebar-btn`).addEventListener('click', () => {
        if (side === 'left' && narrowShell()) toggleNarrowDrawer();
        else setSidebarCollapsed(side, !state.sidebarCollapsed[side]);
      });
    }
    $('home-new-campaign-btn').addEventListener('click', () => {
      void startCampaignBuilder();
    });
    controllers.chatStart = window.SylviaChatStart?.create({
      document, models: () => state.modelChoices,
      defaults: () => state.providerSettings?.chat_defaults || {},
    }) || null;
    controllers.readyCampaigns = window.SylviaReadyCampaigns?.create({
      document, storage: window.localStorage, uuid: () => crypto.randomUUID(),
      catalog: () => state.bridge.ready_campaign_catalog(),
      start: command => state.bridge.start_ready_campaign(command),
      customize: command => state.bridge.customize_ready_campaign(command),
      // The Game Master's opening follows the start, so its settings are chosen first. The dialog
      // starts from the defaults saved in Settings, not from whichever chat happens to be open.
      model: async () => {
        const model = defaultModelChoice() || selectedModelChoice();
        if (!model) return null;
        return await chooseChatStart({
          role: 'dm', title: 'Start Game Master', action: 'Start campaign', model,
        }) || { cancelled: true };
      },
      customizationModel: () => defaultModelChoice(),
      error: friendlyCommandError,
      onStarted: openReadyCampaign,
      onCustomize: async (row, result, draftRequest) => {
        const draft = await startCampaignBuilder(draftRequest);
        if (!draft) throw new Error('Party files are saved, but campaign setup did not open. Retry to resume it.');
        setInlineStatus(`Choose ${row.title} and your saved party: ` +
          result.characters.map(character => character.name).join(', ') +
          '. Each character is an independent editable copy.', 'construction');
      },
    });
    $('home-ready-campaign-btn').addEventListener('click', () => { void controllers.readyCampaigns?.open(); });
    // Character chat is created on first use, so startup does no extra work.
    $('home-character-chat-btn')?.addEventListener('click', () => {
      characterChat ||= window.SylviaCharacterChat?.create({
        document, uuid: () => crypto.randomUUID(), bridge: () => state.bridge,
        models: () => state.modelChoices, defaultModel: defaultModelChoice,
        error: friendlyCommandError,
      }) || null;
      void characterChat?.open();
    });
    $('home-build-btn').addEventListener('click', () => { void startBuilderChat(); });
    $('campaign-sequel-btn').addEventListener('click', () => { void openCampaignSequel(); });
    $('campaign-sequel-preview').addEventListener('click', () => { void previewCampaignSequel(); });
    $('campaign-sequel-append').addEventListener('click', () => { void appendCampaignSequel(); });
    $('campaign-sequel-author').addEventListener('click', () => { void authorCampaignSequel(); });
    $('campaign-sequel-cancel').addEventListener('click', () => {
      if (!state.sequelDialog?.busy) $('campaign-sequel-dialog').close();
    });
    $('campaign-sequel-dialog').addEventListener('cancel', (event) => {
      if (state.sequelDialog?.busy) event.preventDefault();
    });
    $('campaign-sequel-dialog').addEventListener('close', () => { state.sequelDialog = null; });
    $('campaign-sequel-source').addEventListener('change', () => {
      if (!state.sequelDialog?.request) resetSequelReview();
    });
    for (const id of ['campaign-sequel-connection', 'campaign-sequel-reviewed']) {
      $(id).addEventListener('input', refreshSequelConfirmation);
    }
    $('home-settings-btn').addEventListener('click', () => openSettings());
    initTutorials();
    $('new-builder-chat-btn').addEventListener('click', () => { void startBuilderChat(); });
    $('open-campaign-setup-btn').addEventListener('click', () => {
      void showConstructionPanel();
    });
    $('construction-template').addEventListener('change', updateConstructionMode);
    $('construction-reselect-party-btn').addEventListener('click', reselectCampaignParty);
    $('delete-reusable-plan-btn').addEventListener('click', () => {
      void deleteSelectedReusablePlan();
    });
    $('export-campaign-plan-btn').addEventListener('click', exportSelectedCampaignPlan);
    $('construction-package').addEventListener('change', updateConstructionCompatibility);
    $('construction-setting').addEventListener('change', updateConstructionPlans);
    $('construction-name').addEventListener('input', () => {
      state.constructionNameSuggested = false;
    });
    $('rift-archetype').addEventListener('change', () => {
      persistSelectedPendingParty();
      updateCampaignPartyActionAvailability();
      updateReusableLibraryDeleteControls();
    });
    initStarterCharacterControls();
    $('delete-reusable-player-btn').addEventListener('click', () => {
      const item = (state.campaignPartyOptions?.player_archetypes || []).find(
        (candidate) => candidate.id === $('rift-archetype').value
      );
      if (item) void deleteReusableLibraryEntry(item);
    });
    $('rift-companions').addEventListener('click', (event) => {
      const button = event.target.closest('[data-delete-reusable-companion]');
      if (!button) return;
      event.preventDefault();
      event.stopPropagation();
      const item = (state.campaignPartyOptions?.companions || []).find(
        (candidate) => candidate.id === button.dataset.deleteReusableCompanion
      );
      if (item) void deleteReusableLibraryEntry(item);
    });
    document.querySelectorAll('[data-start-creation-subflow]').forEach((button) => {
      button.addEventListener('click', () => {
        void startCreationSubflow(
          button.dataset.startCreationSubflow,
          button.textContent.trim(),
        );
      });
    });
    $('character-profile-select').addEventListener('change', updateCharacterProfileControls);
    $('adapt-character-profile-btn').addEventListener('click', () => {
      void adaptSelectedCharacterProfile();
    });
    $('construction-no-requests').addEventListener('change', () => {
      $('construction-premise').disabled = $('construction-no-requests').checked;
      if ($('construction-no-requests').checked) $('construction-premise').value = '';
    });
    $('construction-next-btn').addEventListener('click', advanceConstructionInterview);
    $('construction-back-btn').addEventListener('click', retreatConstructionInterview);
    $('begin-construction-btn').addEventListener('click', () => { void beginConstruction(); });
    $('save-reusable-plan-btn').addEventListener('click', () => {
      void saveReusableCampaignPlan();
    });
    $('cancel-construction-btn').addEventListener('click', showHome);
    $('rename-campaign-btn').addEventListener('click', () => { void renameSelectedCampaign(); });
    state.rulesUpdateController = window.SylviaCampaignRulesUpdate?.mount({
      root: $('campaign-rules-update'), bridge: () => state.bridge,
      campaign: () => state.activeSessionRole === 'dm' ? state.activeCampaignId : null,
      adopted: async (campaignId) => {
        if (state.activeCampaignId === campaignId) await refreshSelectedCampaign();
      },
    });
    $('stop-session-btn').addEventListener('click', () => { void stopSelectedSession(); });
    $('resume-session-btn').addEventListener('click', () => { void resumeSelectedSession(); });
    $('finalize-construction-btn').addEventListener('click', () => {
      void finalizeSelectedConstruction();
    });
    $('model-choice').addEventListener('change', () => {
      renderChatDefaultChoices();
      updateModelSwitchButtons();
    });
    ['default-effort-choice', 'default-speed-choice'].forEach((id) => {
      $(id).addEventListener('change', () => {
        renderChatDefaultChoices();
        updateModelSwitchButtons();
      });
    });
    $('chat-model-choice').addEventListener('change', () => {
      void switchSelectedSessionModel('current');
    });
    $('chat-model-picker-btn').addEventListener('click', () => {
      if ($('chat-model-picker-btn').disabled) return;
      closeReasoningPicker();
      const opening = $('chat-model-popover').hidden;
      $('chat-model-popover').hidden = !opening;
      $('chat-model-picker-btn').setAttribute('aria-expanded', opening ? 'true' : 'false');
      if (opening) {
        $('chat-model-search').value = '';
        renderChatModelPicker();
        $('chat-model-search').focus();
      }
    });
    $('chat-model-search').addEventListener('input', renderChatModelPicker);
    $('chat-model-results').addEventListener('click', (event) => {
      const result = event.target.closest('[data-chat-model-index]');
      if (!result) return;
      $('chat-model-choice').value = result.dataset.chatModelIndex;
      void switchSelectedSessionModel(state.chatModelMode);
    });
    document.querySelectorAll('[data-chat-model-mode]').forEach((button) => {
      button.addEventListener('click', () => {
        state.chatModelMode = button.dataset.chatModelMode;
        renderChatModelPicker();
      });
    });
    document.addEventListener('click', (event) => {
      if (!$('chat-model-picker').contains(event.target)) closeChatModelPicker();
      if (!$('chat-reasoning-picker').contains(event.target)) closeReasoningPicker();
    });
    document.addEventListener('keydown', (event) => {
      if (event.key === 'Escape' && !$('chat-model-popover').hidden) closeChatModelPicker();
      if (event.key === 'Escape' && !$('chat-reasoning-popover').hidden) {
        closeReasoningPicker();
        $('chat-reasoning-btn').focus();
      }
    });
    $('chat-reasoning-btn').addEventListener('click', () => {
      if ($('chat-reasoning-btn').disabled) return;
      const opening = $('chat-reasoning-popover').hidden;
      closeChatModelPicker();
      $('chat-reasoning-popover').hidden = !opening;
      $('chat-reasoning-btn').setAttribute('aria-expanded', String(opening));
      if (opening) $('chat-reasoning-current').focus();
    });
    $('chat-reasoning-current').addEventListener('change', () => {
      const value = $('chat-reasoning-current').value;
      void switchSessionReasoning('current', value === '' || value === 'mode_default' ? null : value);
    });
    $('chat-speed-current').addEventListener('change', () => {
      void switchSessionSpeed($('chat-speed-current').value);
    });
    $('set-default-model-btn').addEventListener('click', () => {
      void setSelectedDefaultModel();
    });
    $('archive-campaign-btn').addEventListener('click', () => { void archiveSelectedCampaign(); });
    $('open-archived-items-btn').addEventListener('click', () => {
      showHome();
      $('archived-items').open = true;
      $('archived-items').scrollIntoView({ block: 'nearest' });
      $('archived-items').querySelector('summary').focus();
    });
    $('restore-campaign-btn').addEventListener('click', () => { void restoreSelectedCampaign(); });
    $('trash-campaign-btn').addEventListener('click', () => { void trashSelectedCampaign(); });
    $('purge-campaign-btn').addEventListener('click', () => { void purgeSelectedCampaign(); });
    $('export-campaign-btn').addEventListener('click', () => { void exportSelectedCampaign(); });
    $('recover-campaign-btn').addEventListener('click', () => { void recoverCampaignFile(); });
    $('attach-builder-sources-btn').addEventListener('click', () => {
      void attachBuilderSources();
    });
    $('allow-public-web').addEventListener('click', () => {
      setWebResearchPermission(!webResearchPermission());
    });
    $('send-btn').addEventListener('click', () => {
      void submitInput($('player-input').value);
    });
    $('compact-context-btn')?.addEventListener('click', () => {
      $('session-menu').open = false;
      void submitInput('/compact');
    });
    document.addEventListener('click', (event) => {
      if (!$('session-menu').contains(event.target)) $('session-menu').open = false;
      // Dismiss the OOC note for clicks elsewhere in the session only; navigating away keeps its saved state.
      if (!$('ooc-note').contains(event.target) && $('play-area')?.contains(event.target)) $('ooc-note').open = false;
    });
    document.addEventListener('keydown', (event) => {
      if (event.key !== 'Escape') return;
      for (const id of ['session-menu', 'ooc-note']) {
        const disclosure = $(id);
        if (!disclosure.open) continue;
        disclosure.open = false;
        disclosure.querySelector('summary')?.focus();
      }
    });
    $('player-input').addEventListener('keydown', (event) => {
      if (event.key !== 'Enter' || event.shiftKey || event.isComposing) return;
      if (window.__sylviaBrowserInvoke && window.matchMedia?.('(pointer: coarse)').matches) return;
      event.preventDefault();
      void submitInput(event.currentTarget.value);
    });
    $('player-input').addEventListener('input', saveSelectedSessionDraft);
    initDictation();
    $('ooc-input').addEventListener('input', () => {
      saveSelectedSessionDraft();
      $('ooc-note').classList.toggle('has-note', Boolean($('ooc-input').value.trim()));
    });
    $('ooc-note').addEventListener('toggle', saveSelectedSessionDraft);
    $('stop-btn').addEventListener('click', () => { void stop(); });
    window.addEventListener('pagehide', signalActiveStreamDisconnect);
    const portrait = $('despilled-portrait');
    portrait.addEventListener('error', () => {
      portrait.hidden = true;
      $('portrait-fallback').hidden = false;
    });
  }

  // Tutorials observe safe projections and navigate existing pages; they own no application commands.
  function initTutorials() {
    if (controllers.tutorials || !window.SylviaTutorials) return;
    controllers.tutorials = window.SylviaTutorials.create({
      document,
      context: () => {
        const campaign = state.view === 'session' && state.activeSessionRole === 'dm';
        const ruleset = state.panelProjection?.ruleset_id || selectedIndexEntry()?.ruleset_id;
        return {
          view: state.view, loaded: state.campaignIndexStatus === 'ready',
          hasContent: Boolean(state.campaigns.length || state.builderChats.length),
          sessionId: state.activeSessionId,
          campaign,
          combatGuide: campaign && window.SylviaTutorials.supportsCombat(ruleset),
          interview: state.view === 'session' && Boolean(state.activeCampaignId) &&
            state.activeCampaignId === state.constructionDraftId && state.activeSessionRole === 'builder',
          builder: state.view === 'session' && state.activeSessionRole === 'builder' && !state.activeCampaignId,
          modelReady: Boolean(defaultModelChoice()),
          hasModels: state.modelChoices.length > 0,
          signedIn: chatgptAccountSnapshot().signed_in === true,
          subscriptionModel: state.modelChoices.some(choice =>
            state.providerSettings?.configured?.some(provider =>
              provider.provider_id === choice.provider_id && provider.preset_id === 'chatgpt_subscription')),
          modelEditorReady: state.modelEditor.step === 'model',
          interviewStep: state.activeCampaignId && state.activeCampaignId === state.constructionDraftId ? currentConstructionStepId() : null,
          apiRoute: state.modelEditor.route !== 'local', localRoute: state.modelEditor.route === 'local',
        };
      },
      navigate: async route => {
        if ($('ready-campaign-dialog').open) $('ready-campaign-dialog').close();
        if (route === 'home') { closeSettings(); showHome(); }
        else if (route === 'session') closeSettings();
        else if (route === 'interview') {
          closeSettings();
          if (!state.activeCampaignId || state.activeCampaignId !== state.constructionDraftId ||
              state.activeSessionRole !== 'builder') showHome();
        } else if (route === 'ready') { closeSettings(); await controllers.readyCampaigns?.open(); }
        else if (route === 'api' || route === 'local') {
          openSettings('models');
          // Retain an already-open editor and anything the player has entered.
          if ($('provider-editor').hidden || state.modelEditor.route !== route) beginModelConnection(route);
        } else {
          // Account guides target the ChatGPT flow, so the switch shows it.
          if (route === 'accounts') state.accountView = 'chatgpt';
          openSettings(route);
        }
      },
    });
  }

  // ---- Submit player input through the configured canonical session loop ----
  function saveSelectedSessionDraft() {
    const input = $('player-input');
    if (!input || !state.activeSessionId) return;
    const oocText = state.activeSessionRole === 'dm' ? $('ooc-input').value : '';
    if (input.value || oocText || $('ooc-note').open) {
      state.sessionDrafts.set(state.activeSessionId, {
        text: input.value, oocText, oocOpen: $('ooc-note').open,
      });
    }
    else state.sessionDrafts.delete(state.activeSessionId);
    state.desktopDrafts?.changed();
  }

  function restoreSelectedSessionDraft() {
    composerTextReplaced();
    const input = $('player-input');
    if (!input) return;
    const draft = state.sessionDrafts.get(state.activeSessionId) || {};
    input.value = draft.text || '';
    $('ooc-input').value = draft.oocText || '';
    $('ooc-note').open = Boolean(draft.oocOpen);
  }

  // Clear only the accepted session's draft; navigating to another chat must not erase its text.
  function clearAcceptedInput(activity) {
    const submitted = activity && activity.pendingInput;
    if (!submitted || !currentActivity(activity)) return;
    const saved = state.sessionDrafts.get(submitted.sessionId);
    if (saved && saved.text === submitted.text && saved.oocText === submitted.oocText) {
      state.sessionDrafts.delete(submitted.sessionId);
      state.desktopDrafts?.changed();
    }
    if (state.activeSessionId === submitted.sessionId &&
        $('player-input').value === submitted.text && $('ooc-input').value === submitted.oocText) {
      $('player-input').value = '';
      $('ooc-input').value = '';
      $('ooc-note').open = false;
    }
    activity.pendingInput = null;
  }

  // Render only owner-projected block kinds and labels; model HTML and image paths are not UI.
  function renderResponseBlocks(blocks, fallbackText) {
    if (!Array.isArray(blocks) || !blocks.length) {
      return `<div class="story-text">${renderNarrationMarkdown(fallbackText)}</div>`;
    }
    return blocks.map((block) => {
      if (block.kind === 'npc_dialogue') {
        return `<section class="response-block npc-dialogue" aria-label="NPC dialogue">` +
          `<div class="response-label">${escapeHtml(block.speaker_label || 'Unknown speaker')}</div>` +
          `<div class="story-text">${renderNarrationMarkdown(block.text || '')}</div></section>`;
      }
      if (block.kind === 'ooc') {
        return `<section class="response-block ooc-message" aria-label="Out of character">` +
          `<div class="response-label">OOC · Sylvia</div>` +
          `<div class="story-text">${escapeHtml(block.text || '')}</div></section>`;
      }
      return `<div class="response-block story-text">${renderNarrationMarkdown(block.text || '')}</div>`;
    }).join('');
  }

  function modelChoiceFromReference(reference) {
    const folded = reference.toLowerCase();
    const matches = state.modelChoices.map((choice, index) => {
      const prefix = String(choice.provider_id || '').replaceAll('_', '-') + '/';
      const upstream = String(choice.model_id || '').startsWith(prefix)
        ? String(choice.model_id).slice(prefix.length)
        : String(choice.model_id || '');
      const names = [choice.model_id, choice.model_name, upstream]
        .filter(Boolean).map((value) => String(value).toLowerCase());
      return names.includes(folded) ? { choice, index } : null;
    }).filter(Boolean);
    return matches.length === 1 ? matches[0] : null;
  }

  async function handleModelSlashCommand(text) {
    const parts = text.split(/\s+/).filter(Boolean);
    if (!parts.length || parts[0].toLowerCase() !== '/model') return false;
    if (selectedSessionIsWorking()) {
      setInlineStatus('Stop or finish the current model turn first');
      return true;
    }
    const flags = parts.slice(1).filter((part) => part.startsWith('--'));
    const references = parts.slice(1).filter((part) => !part.startsWith('--'));
    if (flags.length > 1 || references.length > 1 || parts.length > 3) {
      setInlineStatus('Use /model [model] [--global]');
      return true;
    }
    let mode = 'current';
    if (flags[0] === '--global') mode = 'global';
    else if (flags.length) {
      setInlineStatus('The supported model mode is --global');
      return true;
    }
    if (!references.length) {
      state.pendingModelMode = mode;
      openSettings('models');
      $('model-status').textContent = mode === 'global'
          ? 'Choose a model, then select Switch chat & default.'
          : 'Choose a model, then select Switch this chat.';
      return true;
    }
    const match = modelChoiceFromReference(references[0]);
    if (!match) {
      state.pendingModelMode = mode;
      openSettings('models');
      $('model-status').textContent = 'That model is unavailable or ambiguous. Choose it here.';
      return true;
    }
    $('chat-model-choice').value = String(match.index);
    await switchSelectedSessionModel(mode);
    setInlineStatus('Session model switched');
    return true;
  }

  async function respondToPlayerAction(campaignId, sessionId, actionId) {
    // Main already schedules the response after a forwarded action commits.
    if (window.__sylviaPanelContext) return;
    if (!sessionId || !state.bridge.campaign_panels) return;
    try {
      const projection = await state.bridge.campaign_panels(campaignId);
      const offer = projection?.response_action;
      if (!offer?.automatic || !offer.available || offer.action_id !== actionId ||
          (offer.session_id && offer.session_id !== sessionId)) return;
      await submitInput('', { playerAction: { campaignId, sessionId, actionId, automatic: true } });
    } catch (error) {
      selectedStatus(state.sessionActivities.get(sessionId),
        friendlyCommandError('Action saved; Sylvia’s response could not start', error));
    }
  }

  async function submitInput(text, {
    builderStart = false, builderSessionId = null, playerAction = null, campaignEndingChoice = null,
    builderQuestionAnswers = null,
  } = {}) {
    if (builderSessionId && !builderStart) return;
    const sessionId = playerAction?.sessionId || builderSessionId || state.activeSessionId;
    if (state.deletingBuilderChats.has(sessionId)) return;
    const sessionRole = playerAction ? 'dm' : builderSessionId ? 'builder' : state.activeSessionRole;
    const campaignId = playerAction?.campaignId || (builderSessionId ? null : state.activeCampaignId);
    const queueLane = sequenceLanes.get(JSON.stringify([campaignId, sessionId]));
    if (!playerAction && sessionRole === 'dm' && queueLane?.pending) {
      setInlineStatus('Wait for the queued actions to finish saving or executing, then send your message.');
      return;
    }
    const compact = text.trim() === '/compact' && !playerAction && !builderStart;
    const oocText = !compact && !playerAction && !campaignEndingChoice && sessionRole === 'dm' ? $('ooc-input').value : '';
    if ((!playerAction && !builderStart && !campaignEndingChoice && !text.trim() && !oocText.trim()) || !sessionId) return;
    if (!state.bridge || !state.bridge.submit_session_input) {
      setInlineStatus('Model session configuration required');
      return;
    }
    if (!oocText.trim() && /^\/model(?:\s|$)/i.test(text.trim())) {
      if (await handleModelSlashCommand(text.trim()) && state.activeSessionId === sessionId &&
          $('player-input').value === text) {
        $('player-input').value = '';
        saveSelectedSessionDraft();
      }
      return;
    }
    let activity = ensureSessionActivity({ sessionId, sessionRole, campaignId });
    if (compact && activityIsWorking(activity)) {
      selectedStatus(activity, 'Finish or stop the current model turn before compacting');
      return;
    }
    if (activityIsWorking(activity) && sessionRole === 'builder') {
      if (builderQuestionAnswers) return;
      if (!state.bridge.steer_session || activity.stopRequestedAttemptId || !text.trim()) return;
      if (selectedActivityMatches(activity)) {
        currentDictation()?.cancel('', { announce: false });
      }
      saveSelectedSessionDraft();
      try {
        await state.bridge.steer_session(sessionId, 'steering-' + crypto.randomUUID(), text.trim());
        if (!currentActivity(activity)) return;
        const saved = state.sessionDrafts.get(sessionId);
        if (saved && saved.text === text) {
          state.sessionDrafts.delete(sessionId);
          state.desktopDrafts?.changed();
        }
        if (selectedActivityMatches(activity) && $('player-input').value === text) {
          $('player-input').value = '';
        }
        selectedStatus(activity, 'Steering accepted…');
        if (selectedActivityMatches(activity)) await renderBuilderSession(sessionId);
      } catch (e) {
        selectedStatus(activity, 'Steering rejected');
      }
      return;
    }
    if (activityIsWorking(activity)) {
      selectedStatus(activity, 'Stop or finish the current model turn first');
      return;
    }
    const campaign = state.campaigns.find((entry) => entry.campaign_id === campaignId);
    if (!compact && sessionRole !== 'builder' && (!campaign || !campaign.turn_id ||
        (activity.retryBasis && (!activity.retryBasis.can_redirect || playerAction || campaignEndingChoice)))) {
      selectedStatus(activity, activity.retryBasis ? 'Retry or resolve the interrupted turn first' : 'No active turn');
      return;
    }
    const command = {
      session_id: sessionId,
      turn_id: campaign ? campaign.turn_id : null,
      attempt_id: 'attempt-' + crypto.randomUUID(),
      message_id: 'message-' + crypto.randomUUID(),
      user_text: text,
      ooc_text: oocText.trim() ? oocText : null,
      allow_public_web: !builderStart && sessionRole === 'builder' && webResearchPermission(),
      builder_start: builderStart,
      player_action_id: playerAction?.actionId || null,
      automatic_response: Boolean(playerAction?.automatic),
      campaign_ending_choice: campaignEndingChoice,
      ...(builderQuestionAnswers ? { builder_question_answers: builderQuestionAnswers } : {}),
      redirect_interruption_id: !compact && !playerAction && !campaignEndingChoice && sessionRole === 'dm'
        ? activity.retryBasis?.interruption_id || null : null,
    };
    if (!playerAction && !builderStart && !campaignEndingChoice && !compact && state.activeSessionId === sessionId) {
      currentDictation()?.cancel('', { announce: false });
    }
    if (state.activeSessionId === sessionId) {
      setWebResearchPermission(false);
      saveSelectedSessionDraft();
    }
    activity = beginSessionActivity(activity, command.attempt_id);
    activity.contextCompaction = compact;
    activity.ownerId = compact || sessionRole === 'builder' ? sessionId : campaignId;
    activity.pendingInput = playerAction || compact || campaignEndingChoice || builderQuestionAnswers
      ? null : { sessionId, messageId: command.message_id, text, oocText };
    refreshActivityControls(activity);
    selectedStatus(activity, compact ? 'Compacting context · saved conversation is kept' : 'Streaming…');
    renderActivityIndexes();
    startProjectionPolling(activity);
    try {
      const submission = state.bridge.submit_session_input(command);
      activity.submissionSettled = submission.catch(() => {});
      startStreamHeartbeat(activity, true);
      const result = await submission;
      if (!currentActivity(activity)) return;
      clearAcceptedInput(activity);
      if (!playerAction && !compact && !campaignEndingChoice && !builderQuestionAnswers) {
        controllers.tutorials?.notify(activity.sessionRole === 'dm' ? 'player-message' : 'builder-message', sessionId);
      }
      const stopped = activity.stopRequestedAttemptId === command.attempt_id;
      const interrupted = result && (result.interruption || result.status === 'interrupted');
      finishSessionActivity(activity, stopped ? 'stopped' : interrupted ? 'interrupted' : 'completed',
        stopped ? 'Stopped' : interrupted ? 'Generation was interrupted' :
          compact ? 'Context compacted · saved conversation is kept' : 'Completed');
    } catch (e) {
      const stopped = activity.stopRequestedAttemptId === command.attempt_id;
      // The action was already committed; only its narration request failed or went unconfirmed.
      const uncertain = e?.code === 'outcome_unknown';
      if (playerAction && !stopped) narrationNotices.set(narrationNoticeKey(sessionId, playerAction.actionId),
        // The desktop bridge rejects with "owner_code: message"; show only the owner's words.
        { uncertain, reason: String(e?.message || e || '').replace(/^Error:\s*/, '')
          .replace(/^[a-z]+(?:_[a-z]+)+:\s+/, '').trim() });
      if (currentActivity(activity)) {
        finishSessionActivity(activity, stopped ? 'stopped' : 'interrupted',
          stopped ? 'Stopped' : playerAction
            ? (uncertain ? 'Narration request unconfirmed · the saved action was not repeated'
              : 'Narration unavailable · the saved action was not repeated')
            : friendlyCommandError('Session request failed', e));
      }
    } finally {
      stopStreamHeartbeat(activity);
      stopProjectionPolling(activity);
      if (currentActivity(activity)) {
        // A lost reply can still be confirmed by this or a later saved-history paint.
        try {
          if (selectedActivityMatches(activity)) await renderPlayerProjection(campaignId, sessionId);
          if (sessionRole === 'builder' && !campaignId) await refreshBuilderChats();
          else await refreshCampaignIndex();
        } catch (e) { /* A failed final paint does not change the request result. */ }
        refreshActivityControls(activity);
        renderActivityIndexes();
      }
    }
  }

  function renderActivityIndexes() {
    renderBuilderChatRail();
    renderSidebarState();
    renderHome();
  }

  function refreshActivityControls(activity) {
    if (!selectedActivityMatches(activity)) return;
    publishPanelWorkspace();
    const canSubmit = refreshSessionInputAdmission();
    updateModelSwitchButtons();
    updateCampaignSetupControl();
    const builderAvailable = canSubmit && activity.sessionRole === 'builder' &&
      !activityIsWorking(activity);
    $('attach-builder-sources-btn').disabled = !builderAvailable;
    $('allow-public-web').disabled = !builderAvailable;
  }

  function finishSessionActivity(activity, phase, label) {
    if (!currentActivity(activity)) return;
    if (state.displayHistory?.sessionId === activity.sessionId) state.displayHistory.generation++;
    activity.phase = phase;
    activity.terminalLabel = label;
    activity.restored = false;
    activity.attachmentGeneration = null;
    stopStreamHeartbeat(activity);
    stopProjectionPolling(activity);
    activity.contextCompaction = false;
    activity.ownerId = activity.sessionRole === 'builder' ? activity.sessionId : activity.campaignId;
    persistDisconnectedActivities();
    selectedStatus(activity, phase === 'completed' ? '' : label);
    refreshActivityControls(activity);
    renderActivityIndexes();
  }

  // ---- Live streaming projection: read-only owner polling while pending ----
  function startProjectionPolling(activity) {
    if (!activity) return;
    stopProjectionPolling(activity);
    const poll = async () => {
      if (!activityIsWorking(activity) || !currentActivity(activity) || activity.projectionPollBusy) return;
      activity.projectionPollBusy = true;
      try {
        if (activity.restored && activity.attemptId) {
          const statusMethod = activity.sessionRole === 'builder' || activity.contextCompaction
            ? state.bridge.provider_stream_status : state.bridge.narration_attempt_status;
          if (statusMethod) {
            const attempt = await statusMethod(activity.ownerId, activity.attemptId);
            if (!currentActivity(activity) || !activityIsWorking(activity)) return;
            const terminal = {
              completed: ['completed', 'Completed'],
              cancelled: ['stopped', 'Stopped'],
              stopped: ['stopped', 'Stopped'],
              interrupted: ['interrupted', 'Generation was interrupted'],
              failed: ['interrupted', 'Generation was interrupted'],
              unavailable: ['interrupted', 'Previous generation could not be restored · Saved work retained'],
            }[attempt.status];
            if (terminal) finishSessionActivity(activity, ...terminal);
            else if (attempt.status === 'disconnected') {
              await reconnect(activity.attemptId, activity.acknowledgedSequence,
                activity.attachmentGeneration, activity);
            }
          }
        }
        if (selectedActivityMatches(activity)) {
          await renderPlayerProjection(activity.campaignId, activity.sessionId);
          refreshActivityControls(activity);
        }
      } catch (e) {
        // Failed observation leaves the attempt attached; the next poll can recover.
      } finally {
        activity.projectionPollBusy = false;
      }
    };
    activity.projectionTimer = setInterval(() => { void poll(); }, 500);
    void poll();
  }

  function stopProjectionPolling(activity = selectedActivity()) {
    if (!activity) return;
    if (activity.projectionTimer != null) clearInterval(activity.projectionTimer);
    activity.projectionTimer = null;
    activity.projectionPollBusy = false;
  }

  function startStreamHeartbeat(activity, immediate = false) {
    if (!activity) return;
    stopStreamHeartbeat(activity);
    if (!state.bridge || !activity.attemptId || !activity.ownerId) return;
    const heartbeatMethod = activity.sessionRole === 'builder' || activity.contextCompaction
      ? state.bridge.provider_stream_heartbeat
      : state.bridge.stream_heartbeat;
    if (!heartbeatMethod) return;
    const heartbeat = async () => {
      if (!activityIsWorking(activity) || activity.heartbeatBusy ||
          state.sessionActivities.get(activity.sessionId) !== activity) return;
      activity.heartbeatBusy = true;
      try {
        const lease = await heartbeatMethod(
          activity.ownerId,
          activity.attemptId,
          activity.attachmentGeneration
        );
        if (state.sessionActivities.get(activity.sessionId) === activity &&
            lease && Number.isSafeInteger(lease.attachment_generation)) {
          activity.attachmentGeneration = lease.attachment_generation;
          persistDisconnectedActivities();
        }
      } catch (e) {
        // Initial attachment may still be pending. Reclaim an established connection
        // during its disconnect grace so a delayed heartbeat does not stop live work.
        if (currentActivity(activity) && activityIsWorking(activity) &&
            Number.isSafeInteger(activity.attachmentGeneration)) {
          await reconnect(activity.attemptId, activity.acknowledgedSequence,
            activity.attachmentGeneration, activity);
        }
      } finally {
        activity.heartbeatBusy = false;
      }
    };
    activity.heartbeatTimer = setInterval(() => { void heartbeat(); }, 2000);
    if (immediate) void heartbeat();
  }

  function stopStreamHeartbeat(activity = selectedActivity()) {
    if (!activity) return;
    if (activity.heartbeatTimer != null) clearInterval(activity.heartbeatTimer);
    activity.heartbeatTimer = null;
    activity.heartbeatBusy = false;
  }

  // ---- Stop: interrupt the narration through authority command ----
  async function stop() {
    const activity = selectedActivity();
    if (!state.bridge || !activityIsWorking(activity) || !activity.ownerId ||
        !activity.attemptId || activity.stopRequestedAttemptId) return;
    const interrupt = activity.sessionRole === 'builder' || activity.contextCompaction
      ? state.bridge.interrupt_provider_stream : state.bridge.interrupt_stream;
    if (!interrupt) return;
    activity.stopRequestedAttemptId = activity.attemptId;
    refreshActivityControls(activity);
    selectedStatus(activity, 'Stopping…');
    try {
      await interrupt(activity.ownerId, activity.attemptId);
      // Admission reopens only after the cancelled request releases its owner session.
      if (activity.submissionSettled) await activity.submissionSettled;
      finishSessionActivity(activity, 'stopped', 'Stopped');
      if (selectedActivityMatches(activity)) {
        await renderPlayerProjection(activity.campaignId, activity.sessionId);
        refreshActivityControls(activity);
      }
    } catch (e) {
      activity.stopRequestedAttemptId = null;
      selectedStatus(activity, 'Stop failed');
      refreshActivityControls(activity);
    }
  }

  // ---- Manual Retry: configured provider, narration only, no automatic fallback ----
  async function retry() {
    if (!state.bridge || !state.bridge.manual_retry_session || state.activeSessionRole !== 'dm') return;
    const campaignId = state.activeCampaignId;
    const sessionId = state.activeSessionId;
    if (!campaignId || !sessionId) return;
    let activity = ensureSessionActivity({ sessionId, sessionRole: 'dm', campaignId });
    if (activityIsWorking(activity)) {
      selectedStatus(activity, 'Stop or finish the current model turn first');
      return;
    }
    let interruption = activity.retryBasis;
    if ((!interruption || !interruption.interruption_id) && activity.interruptedAttemptId) {
      try {
        interruption = await state.bridge.retryable_interruption(campaignId, activity.interruptedAttemptId);
      } catch (e) { interruption = null; }
      if (!currentActivity(activity) || activityIsWorking(activity)) return;
    }
    if (!interruption || !interruption.interruption_id) {
      selectedStatus(activity, 'No retry basis');
      return;
    }
    const retryId = interruption.resolving_retry_id || ('retry-' + crypto.randomUUID());
    activity = beginSessionActivity(activity, retryId);
    activity.activityPhase = 'retrying';
    refreshActivityControls(activity);
    selectedStatus(activity, 'Retry streaming…');
    renderActivityIndexes();
    startProjectionPolling(activity);
    try {
      const submission = state.bridge.manual_retry_session(sessionId, interruption.interruption_id, retryId);
      activity.submissionSettled = submission.catch(() => {});
      startStreamHeartbeat(activity, true);
      await submission;
      if (!currentActivity(activity)) return;
      activity.retryBasis = null;
      activity.interruptedAttemptId = null;
      finishSessionActivity(activity, 'completed', 'Completed');
    } catch (e) {
      let nextBasis = null;
      try { nextBasis = await state.bridge.retryable_interruption(campaignId, retryId); }
      catch (basisError) { /* Keep the last known basis until the next projection. */ }
      if (!currentActivity(activity)) return;
      activity.retryBasis = nextBasis || activity.retryBasis;
      activity.interruptedAttemptId = nextBasis ? retryId : activity.interruptedAttemptId;
      const stopped = activity.stopRequestedAttemptId === retryId;
      finishSessionActivity(activity, stopped ? 'stopped' : 'interrupted',
        nextBasis ? 'Retry interrupted · Retry available' : stopped ? 'Stopped' : 'Retry rejected');
    } finally {
      stopStreamHeartbeat(activity);
      stopProjectionPolling(activity);
      if (selectedActivityMatches(activity)) {
        await renderPlayerProjection(campaignId, sessionId);
        refreshActivityControls(activity);
      }
    }
  }

  // ---- Reconnect/replay (G-RECOVER) through authority command ----
  // Transport hints contain identities only. The owner decides whether an attempt is still running.
  function persistDisconnectedActivities() {
    const streams = [...state.sessionActivities.values()].filter(activityIsWorking).map((activity) => ({
      campaign_id: activity.campaignId,
      session_id: activity.sessionId,
      session_role: activity.sessionRole,
      context_compaction: Boolean(activity.contextCompaction),
      stream_owner_id: activity.ownerId,
      attempt_id: activity.attemptId,
      acknowledged_sequence: activity.acknowledgedSequence || 0,
      attachment_generation: activity.attachmentGeneration,
    }));
    try {
      if (streams.length) sessionStorage.setItem(DISCONNECTED_STREAM_KEY, JSON.stringify({ version: 2, streams }));
      else sessionStorage.removeItem(DISCONNECTED_STREAM_KEY);
    } catch (e) { /* Best-effort transport metadata; saved conversations belong to the owner. */ }
  }

  function signalActiveStreamDisconnect() {
    persistDisconnectedActivities();
    for (const activity of state.sessionActivities.values()) {
      if (!activityIsWorking(activity)) continue;
      stopStreamHeartbeat(activity);
      stopProjectionPolling(activity);
      const disconnect = activity.sessionRole === 'builder' || activity.contextCompaction
        ? state.bridge && state.bridge.disconnect_provider_stream
        : state.bridge && state.bridge.disconnect_stream;
      if (disconnect && (activity.sessionRole === 'builder' || activity.contextCompaction ||
          Number.isSafeInteger(activity.attachmentGeneration))) {
        void disconnect(activity.ownerId, activity.attemptId, activity.attachmentGeneration).catch(() => {});
      }
    }
  }

  let browserVisibilityGeneration = 0;
  async function setBrowserVisibility(visible) {
    if (!window.__sylviaBrowserInvoke || window.SylviaWebUI?.isStopped()) return;
    const generation = ++browserVisibilityGeneration;
    if (!visible) {
      saveSelectedSessionDraft();
      signalActiveStreamDisconnect();
      await state.desktopDrafts?.flush();
      return;
    }
    const working = [...state.sessionActivities.values()].filter(activityIsWorking);
    await Promise.all(working.map(async (activity) => {
      await reconnect(activity.attemptId, activity.acknowledgedSequence,
        activity.attachmentGeneration, activity);
      if (document.hidden) {
        // A reconnect can finish after the background notification. Release its
        // newly attached lease too, using the owner's updated generation.
        signalActiveStreamDisconnect();
        return;
      }
      if (generation !== browserVisibilityGeneration || document.hidden ||
          !currentActivity(activity) || !activityIsWorking(activity)) return;
      startStreamHeartbeat(activity, true);
      startProjectionPolling(activity);
    }));
  }

  async function restoreDisconnectedStream() {
    let saved;
    try { saved = JSON.parse(sessionStorage.getItem(DISCONNECTED_STREAM_KEY) || 'null'); }
    catch (e) { sessionStorage.removeItem(DISCONNECTED_STREAM_KEY); return; }
    const streams = saved && saved.version === 2 ? saved.streams : saved ? [saved] : [];
    if (!Array.isArray(streams)) { sessionStorage.removeItem(DISCONNECTED_STREAM_KEY); return; }
    const restored = [];
    for (const hint of streams) {
      if (!hint || typeof hint.session_id !== 'string' || typeof hint.attempt_id !== 'string' ||
          (hint.attachment_generation != null && !Number.isSafeInteger(hint.attachment_generation))) continue;
      const campaign = state.campaigns.find((entry) => entry.campaign_id === hint.campaign_id);
      const session = campaign
        ? (campaign.sessions || []).find((entry) => entry.session_id === hint.session_id)
        : !hint.campaign_id && state.builderChats.find(
          (entry) => entry.session && entry.session.session_id === hint.session_id)?.session;
      if (!session || !['builder', 'dm'].includes(session.role)) continue;
      const previous = ensureSessionActivity({
        sessionId: session.session_id, sessionRole: session.role, campaignId: campaign?.campaign_id || null,
      });
      if (activityIsWorking(previous)) continue;
      // Restore all identities before saving the combined set or awaiting a single reconnect.
      const activity = {
        ...previous, attemptId: hint.attempt_id, phase: 'working', restored: true,
        contextCompaction: Boolean(hint.context_compaction),
        acknowledgedSequence: Number(hint.acknowledged_sequence) || 0,
        attachmentGeneration: hint.attachment_generation ?? null,
      };
      state.sessionActivities.set(activity.sessionId, activity);
      restored.push(activity);
    }
    persistDisconnectedActivities();
    await Promise.all(restored.map(async (activity) => {
      await reconnect(activity.attemptId, activity.acknowledgedSequence, activity.attachmentGeneration, activity);
      if (!currentActivity(activity) || !activityIsWorking(activity)) return;
      startStreamHeartbeat(activity, true);
      startProjectionPolling(activity);
    }));
    renderActivityIndexes();
  }

  async function reconnect(attemptId, acknowledgedSequence, attachmentGeneration, activity = selectedActivity()) {
    if (!state.bridge || !currentActivity(activity) || activity.attemptId !== attemptId) return null;
    try {
      const replay = activity.sessionRole === 'builder' || activity.contextCompaction
        ? await state.bridge.reconnect_provider_stream(activity.ownerId, attemptId, attachmentGeneration)
        : await state.bridge.reconnect_stream(activity.ownerId, attemptId, acknowledgedSequence || 0, attachmentGeneration);
      if (!currentActivity(activity) || !activityIsWorking(activity)) return null;
      activity.attachmentGeneration = replay.attachment_generation;
      persistDisconnectedActivities();
      selectedStatus(activity, 'Reconnected');
      return replay;
    } catch (e) {
      // A transient reconnect failure is not evidence that generation ended.
      if (!currentActivity(activity) || !activityIsWorking(activity)) return null;
      selectedStatus(activity, 'Reconnecting…');
      return null;
    }
  }

  // ---- Shell navigation and the game panels / Story split ----
  // Navigation and widths are host presentation; hiding or resizing never changes a saved session.
  const SHELL_LAYOUT_KEY = 'sylvia-gm-sidebar-visibility';
  const STORY_MINIMUM_WIDTH = 320;
  const PANELS_MINIMUM_WIDTH = 220;
  const RESIZE_HANDLE_WIDTH = 14;
  const narrowShell = () => Boolean(window.matchMedia?.('(max-width: 760px)').matches);

  function shellWidth(id) {
    const width = $(id)?.getBoundingClientRect?.()?.width;
    return Number.isFinite(width) ? width : 0;
  }

  // The width shared by game panels, divider and Story; unmeasured layouts fall back to the window.
  function playColumnsWidth() {
    const measured = shellWidth('play-columns');
    if (measured > 0) return measured;
    const viewport = Number(window.innerWidth) || 1280;
    return Math.max(480, viewport - (shellWidth('app-sidebar') || shellWidth('app-rail')));
  }

  function hasGamePanels() {
    return state.view === 'session' && Boolean(state.panelProjection?.surfaces?.length);
  }

  // Board folds Story to a rail; Balanced and Story are width presets that the divider can refine.
  function presetSidebarWidth(mode) {
    const available = playColumnsWidth() - RESIZE_HANDLE_WIDTH;
    const story = mode === 'story' ? Math.round(available * 0.58)
      : Math.max(STORY_MINIMUM_WIDTH + 20, Math.min(560, Math.round(available * 0.3)));
    return Math.max(PANELS_MINIMUM_WIDTH, available - story);
  }

  function currentViewMode() {
    if (narrowShell()) return $('session-frame').dataset.browserPane === 'chat' ? 'story' : 'board';
    if (state.sidebarCollapsed.right) return null;
    if (state.sidebarCollapsed.story) return 'board';
    const width = shellWidth('right-sidebar') || Number.parseFloat($('right-sidebar')?.style.width);
    return ['balanced', 'story'].find((mode) => Math.abs(width - presetSidebarWidth(mode)) <= 24) || null;
  }

  function persistShellLayout() {
    try { localStorage.setItem(SHELL_LAYOUT_KEY, JSON.stringify(state.sidebarCollapsed)); }
    catch (_) { /* Keep the controls usable when local preferences cannot be saved. */ }
  }

  function renderShellNavigation() {
    const frame = $('session-frame');
    const panels = hasGamePanels();
    const storyFolded = panels && state.sidebarCollapsed.story && !state.sidebarCollapsed.right && !narrowShell();
    for (const [name, active] of [['has-panels', panels], ['story-collapsed', storyFolded]]) {
      if (active) frame.classList.add(name);
      else frame.classList.remove(name);
    }
    if (state.storySessionId !== state.activeSessionId || !storyFolded) {
      state.storySessionId = state.activeSessionId;
      state.storyUnread = false;
    }
    const storyRail = $('story-rail-btn');
    if (storyRail) {
      storyRail.hidden = !storyFolded;
      storyRail.setAttribute('aria-label', state.storyUnread ? 'Show Story · new messages' : 'Show Story');
    }
    if ($('story-rail-unread')) $('story-rail-unread').hidden = !state.storyUnread;
    if ($('view-switch')) $('view-switch').hidden = !panels;
    renderQueueBadge(panels ? state.panelProjection : null);
    const mode = currentViewMode();
    for (const button of Array.from(document.querySelectorAll?.('[data-view-mode]') || []))
      button.setAttribute('aria-pressed', String(button.dataset.viewMode === mode));
    const campaign = state.view === 'session' && state.activeCampaignId
      ? state.campaigns.find((item) => item.campaign_id === state.activeCampaignId) : null;
    const subtitle = campaign ? [concisePackageLabel(campaign.ruleset_label, 'ruleset'),
      concisePackageLabel(campaign.campaign_setting_label, 'setting')].join(' · ')
      : state.view === 'session' && state.activeSessionRole === 'builder' ? 'Builder session' : '';
    if ($('session-subtitle')) {
      $('session-subtitle').textContent = subtitle;
      $('session-subtitle').hidden = !subtitle;
    }
    const current = state.view === 'home' ? 'home-btn'
      : state.activeSessionRole === 'builder' ? 'rail-builder-btn'
        : state.view === 'session' && state.activeCampaignId ? 'rail-play-btn' : null;
    for (const id of ['home-btn', 'rail-play-btn', 'rail-builder-btn'])
      $(id)?.setAttribute?.('aria-current', id === current ? 'page' : 'false');
  }

  function renderSidebarState() {
    const campaign = state.view === 'session' && Boolean(state.activeCampaignId);
    $('campaign-sequel-btn').hidden = !campaign || state.activeSessionRole !== 'dm';
    const names = { left: 'sessions sidebar', right: 'game panels' };
    for (const side of ['left', 'right']) {
      const collapsed = state.sidebarCollapsed[side];
      const frame = $('session-frame');
      if (collapsed) frame.classList.add(`${side}-sidebar-collapsed`);
      else frame.classList.remove(`${side}-sidebar-collapsed`);
      const button = $(`toggle-${side}-sidebar-btn`);
      const label = `${collapsed ? 'Show' : 'Hide'} ${names[side]}`;
      button.setAttribute('aria-expanded', String(!collapsed));
      button.setAttribute('aria-label', label);
      button.title = label;
    }
    if (narrowShell()) toggleNarrowDrawer(false);
    renderShellNavigation();
  }

  // Narrow windows show the sessions drawer as a temporary overlay without changing desktop preferences.
  function toggleNarrowDrawer(open = !$('session-frame').classList.contains('narrow-drawer-open')) {
    const frame = $('session-frame');
    if (open) frame.classList.add('narrow-drawer-open');
    else frame.classList.remove('narrow-drawer-open');
    $('toggle-left-sidebar-btn').setAttribute('aria-expanded', String(open));
  }

  function setSidebarCollapsed(side, collapsed) {
    if (!['left', 'right', 'story'].includes(side)) return;
    state.sidebarCollapsed[side] = collapsed === true;
    persistShellLayout();
    renderSidebarState();
    applySidebarWidth();
  }

  // Apply a named view. Narrow windows show one pane at a time through the shared browser-pane state.
  function selectViewMode(mode) {
    if (narrowShell()) {
      $('session-frame').dataset.browserPane = mode === 'board' ? 'panels' : 'chat';
      renderShellNavigation();
      return;
    }
    state.sidebarCollapsed.right = false;
    state.sidebarCollapsed.story = mode === 'board';
    persistShellLayout();
    renderSidebarState();
    if (mode === 'board') return;
    const width = presetSidebarWidth(mode);
    setSidebarWidth(width);
    savePanelLayout({ sidebar_width: Math.round(width) });
    renderShellNavigation();
  }

  // Open the most recently active campaign, or Home when there is nothing to continue.
  function playLatestCampaign() {
    if (state.view === 'session' && state.activeCampaignId && state.activeSessionRole === 'dm') return;
    const campaign = recentCampaign(state.campaigns.filter((item) => item.lifecycle === 'active'));
    if (!campaign) {
      showHome();
      $('home-new-campaign-btn')?.focus();
      return;
    }
    void openCampaign(campaign.campaign_id, campaignOpenSession(campaign)?.session_id || null);
  }

  // Open the first listed Builder session, or start one. Inside Builder it reveals the session list.
  function openBuilderMode() {
    if (state.view === 'session' && state.activeSessionRole === 'builder') {
      setSidebarCollapsed('left', false);
      $('builder-chat-rail')?.querySelector('[data-builder-session-id]')?.focus();
      return;
    }
    renderBuilderChatRail();
    const first = $('builder-chat-rail')?.querySelector('[data-builder-session-id]');
    if (first) first.click();
    else void startBuilderChat();
  }

  // Bring the queued-actions panel forward, whether it is a background tab or already visible.
  // Bring the queue forward wherever it is: shown panels, a hidden panel, a background tab or its own window.
  function revealQueuedActions() {
    if (narrowShell()) selectViewMode('board');
    else if (state.sidebarCollapsed.right) setSidebarCollapsed('right', false);
    gamePanels().reveal(ACTION_QUEUE_PANEL_ID);
    setTimeout(() => {
      const queue = $('ruleset-panels')?.querySelector('.action-sequence');
      queue?.scrollIntoView({ block: 'nearest' });
      queue?.focus({ preventScroll: true });
    }, 0);
  }

  function renderQueueBadge(projection) {
    const badge = $('queue-badge');
    if (!badge) return;
    const queue = projection?.surfaces?.find((surface) => surface.id === ACTION_QUEUE_PANEL_ID)?.data?.queue;
    const steps = queue?.session_id === state.activeSessionId ? queue.steps || [] : [];
    const count = (status) => steps.filter((step) => step.status === status).length;
    const queued = count('pending'), sending = count('executing'), choosing = count('awaiting_choice');
    const review = queued && ['failed', 'paused', 'stale'].includes(queue?.status);
    const parts = [queued ? [queued, review ? 'queued · needs review' : 'queued'] : null,
      sending ? [sending, 'sending · unconfirmed'] : null, choosing ? [choosing, 'awaiting choice'] : null].filter(Boolean);
    badge.hidden = !parts.length;
    badge.dataset.queueState = sending ? 'sending' : choosing || review ? 'attention' : 'queued';
    badge.innerHTML = `<span>≡ ${parts.map(([value, label]) =>
      `<b>${value}</b><span class="queue-badge-label"> ${label}</span>`).join(' ')}</span>`;
    badge.setAttribute('aria-label', parts.map(([value, label]) => `${value} ${label}`).join(', ') + ' · show queue');
  }

  function sidebarMaximumWidth() {
    return Math.max(260, playColumnsWidth() - RESIZE_HANDLE_WIDTH - STORY_MINIMUM_WIDTH);
  }

  function renderResizeReadout(pixels) {
    const available = playColumnsWidth() - RESIZE_HANDLE_WIDTH;
    const share = Math.round(Math.max(0, Math.min(1, (available - pixels) / available)) * 100);
    if ($('resize-readout')) $('resize-readout').textContent = `Story ${share}%`;
    $('sidebar-resize-handle').setAttribute('aria-valuetext', `Game panels ${Math.round(pixels)} pixels · Story ${share}%`);
  }

  // The game panels own an explicit width; Story takes the remainder beside the divider.
  function setSidebarWidth(width) {
    const pixels = Math.max(PANELS_MINIMUM_WIDTH, Math.min(sidebarMaximumWidth(), width));
    $('right-sidebar').style.width = `${pixels}px`;
    $('session-frame').style.setProperty('--sidebar-width', `${pixels}px`);
    $('sidebar-resize-handle').setAttribute('aria-valuenow', String(Math.round(pixels)));
    $('sidebar-resize-handle').setAttribute('aria-valuemax', String(sidebarMaximumWidth()));
    renderResizeReadout(pixels);
  }

  function applySidebarWidth() {
    const sidebar = $('right-sidebar');
    if (!sidebar) return;
    const saved = panelLayout().sidebar_width;
    const defaultWidth = state.panelProjection?.surfaces.some((surface) => ['tactical_grid', 'coordinate_map'].includes(surface.renderer)) ? presetSidebarWidth('balanced') : 280;
    const width = saved == null ? defaultWidth : Number(saved);
    setSidebarWidth(Number.isFinite(width) ? width : defaultWidth);
    renderShellNavigation();
  }

  // Keep the footer anchored while the message box grows upward, without touching its draft.
  function initComposerResize() {
    const handle = $('composer-resize-handle');
    const input = $('player-input');
    if (!handle || !input) return;
    let drag = null;
    const maximum = () => {
      const column = input.closest('.chronology-col');
      const footer = input.closest('.input-composer').querySelector('.composer-footer');
      const feedback = $('session-status-text');
      const available = (column?.clientHeight || window.innerHeight) -
        (column?.querySelector('.story-column-header')?.offsetHeight || 0) -
        footer.offsetHeight - feedback.offsetHeight - ($('dictation-feedback')?.offsetHeight || 0) - 160;
      return Math.max(58, Math.min(200, available));
    };
    const resize = (requested) => {
      const limit = maximum();
      const height = Math.round(Math.max(58, Math.min(limit, requested)));
      input.style.height = `${height}px`;
      handle.setAttribute('aria-valuemax', String(Math.floor(limit)));
      handle.setAttribute('aria-valuenow', String(height));
      handle.setAttribute('aria-valuetext', `${height} pixels high`);
    };
    const finish = (event) => {
      if (!drag || (event?.pointerId != null && event.pointerId !== drag.pointerId)) return;
      const previous = drag;
      drag = null;
      handle.classList.remove('active');
      document.body.style.userSelect = previous.userSelect;
      if (handle.hasPointerCapture(previous.pointerId)) handle.releasePointerCapture(previous.pointerId);
    };
    handle.addEventListener('pointerdown', (event) => {
      if (event.button !== 0 || drag) return;
      event.preventDefault();
      drag = { pointerId: event.pointerId, y: event.clientY, height: input.getBoundingClientRect().height,
        userSelect: document.body.style.userSelect };
      document.body.style.userSelect = 'none';
      handle.classList.add('active');
      handle.setPointerCapture(event.pointerId);
    });
    handle.addEventListener('pointermove', (event) => {
      if (drag?.pointerId === event.pointerId) resize(drag.height + drag.y - event.clientY);
    });
    handle.addEventListener('pointerup', finish);
    handle.addEventListener('pointercancel', finish);
    handle.addEventListener('lostpointercapture', finish);
    window.addEventListener('blur', () => finish());
    handle.addEventListener('keydown', (event) => {
      if (!['ArrowUp', 'ArrowDown', 'Home', 'End'].includes(event.key)) return;
      event.preventDefault();
      const height = input.getBoundingClientRect().height;
      resize(event.key === 'Home' ? 58 : event.key === 'End' ? maximum() :
        height + (event.key === 'ArrowUp' ? 16 : -16));
    });
    window.addEventListener('resize', () => resize(input.getBoundingClientRect().height));
    resize(input.getBoundingClientRect().height || 58);
  }

  // Restore shell preferences and wire the divider. Story is to the right of the game panels.
  function initSidebarResize() {
    try {
      const saved = JSON.parse(localStorage.getItem(SHELL_LAYOUT_KEY) || '{}');
      // The left rail is thin until expanded; only an explicit saved choice keeps it open.
      state.sidebarCollapsed = { left: saved?.left !== false, right: saved?.right === true, story: saved?.story === true };
    } catch (_) { state.sidebarCollapsed = { left: true, right: false, story: false }; }
    renderSidebarState();
    let dragInfo = null;
    const handle = $('sidebar-resize-handle');
    const sidebar = $('right-sidebar');
    if (!handle || !sidebar) return;
    applySidebarWidth();
    window.addEventListener('resize', applySidebarWidth);
    handle.addEventListener('keydown', (event) => {
      if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
      event.preventDefault();
      const width = sidebar.getBoundingClientRect().width;
      setSidebarWidth(event.key === 'Home' ? PANELS_MINIMUM_WIDTH : event.key === 'End' ? sidebarMaximumWidth()
        : width + (event.key === 'ArrowRight' ? 16 : -16));
      savePanelLayout({ sidebar_width: Math.round(sidebar.getBoundingClientRect().width) });
      renderShellNavigation();
    });
    document.addEventListener('mousedown', (e) => {
      if (e.button !== 0 || e.target?.closest?.('#sidebar-resize-handle') !== handle || state.sidebarCollapsed.right) return;
      e.preventDefault();
      document.body.style.userSelect = 'none';
      handle.classList.add('active');
      dragInfo = { startX: e.clientX, startW: sidebar.getBoundingClientRect().width };
    });
    document.addEventListener('mousemove', (e) => {
      if (!dragInfo) return;
      setSidebarWidth(dragInfo.startW + e.clientX - dragInfo.startX);
    });
    document.addEventListener('mouseup', () => {
      if (!dragInfo) return;
      savePanelLayout({ sidebar_width: Math.round(sidebar.getBoundingClientRect().width) });
      handle.classList.remove('active');
      document.body.style.userSelect = '';
      dragInfo = null;
      renderShellNavigation();
    });
    // Story cards that arrive while Story is folded mark its rail; expanding Story clears the mark.
    const chronology = $('chronology');
    if (chronology && typeof MutationObserver === 'function') {
      new MutationObserver((records) => {
        if (!$('session-frame').classList.contains('story-collapsed') || state.storyUnread) return;
        state.storyUnread = records.some((record) => Array.from(record.addedNodes).some((node) =>
          node.nodeType === 1 && node.classList.contains('story-card')));
        if (state.storyUnread) renderShellNavigation();
      }).observe(chronology, { childList: true });
    }
  }

  // ---- Public API ----
  // Internal functions other page scripts call.
  window.SylviaApp = {
    applySidebarWidth, clearAcceptedInput, finishSessionActivity, persistDisconnectedActivities,
    refreshActivityControls, renderActivityIndexes, renderResponseBlocks, renderSidebarState,
    respondToPlayerAction, restoreSelectedSessionDraft, retry, saveSelectedSessionDraft,
    startProjectionPolling, startStreamHeartbeat, stop, stopProjectionPolling, stopStreamHeartbeat,
    submitInput,
  };
  return {
    init,
    setBrowserVisibility,
    flushBrowserDrafts: async () => {
      saveSelectedSessionDraft();
      await state.desktopDrafts?.flush();
    },
    setTheme,
    openCampaign,
    createNoRulesCampaign,
    submitInput,
    stop,
    retry,
    reconnect,
    startProjectionPolling,
    stopProjectionPolling,
    renderPlayerProjection,
    refreshCampaignIndex,
    resolveCampaignCreationOptions,
    latestCampaignInterviewState,
    toolResultMarkup,
    groupedAgentActivity,
    withActMarkers,
    withCampaignEnding,
    renderNarrationMarkdown,
    renderResponseBlocks,
    narrationProjectionIdentity,
  };
})();

// Expose for inline onclick handlers in app.html
window.SylviaGMFrontend = SylviaGMFrontend;

document.addEventListener('DOMContentLoaded', () => { void SylviaGMFrontend.init(); });
