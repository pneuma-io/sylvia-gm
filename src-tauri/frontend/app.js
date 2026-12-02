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
  const { controllers, state } = window.SylviaState;
  const {
    $, friendlyCommandError, narrationProjectionIdentity, ownerErrorText, renderNarrationMarkdown,
  } = window.SylviaDom;
  const {
    anySessionIsWorking, setInlineStatus, setWebResearchPermission, webResearchPermission,
  } = window.SylviaSessionActivity;
  const { initDictation } = window.SylviaDictationControls;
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
    campaignOpenSession, concisePackageLabel, openBuilderChat, recentCampaign, refreshCampaignIndex,
    refreshNavigationIndexes, renderBuilderChatRail, showHome,
  } = window.SylviaCampaignIndex;
  const {
    ACTION_QUEUE_PANEL_ID, gamePanels, panelLayout, panelWindowBridge, savePanelLayout,
  } = window.SylviaGamePanels;
  const { openCampaign } = window.SylviaSessionView;
  const { toolResultMarkup } = window.SylviaResultCards;
  const {
    groupedAgentActivity, renderPlayerProjection, withActMarkers, withCampaignEnding,
  } = window.SylviaSessionRender;
  const {
    adaptSelectedCharacterProfile, advanceConstructionInterview, currentConstructionStepId,
    deleteReusableLibraryEntry, deleteSelectedReusablePlan, exportSelectedCampaignPlan,
    initStarterCharacterControls, latestCampaignInterviewState, persistSelectedPendingParty,
    reselectCampaignParty, resolveCampaignCreationOptions, retreatConstructionInterview,
    saveReusableCampaignPlan, showConstructionPanel, startCreationSubflow,
    updateCampaignPartyActionAvailability, updateCharacterProfileControls,
    updateConstructionCompatibility, updateConstructionMode, updateConstructionPlans,
    updateReusableLibraryDeleteControls,
  } = window.SylviaCampaignConstruction;
  const {
    appendCampaignSequel, archiveSelectedCampaign, attachBuilderSources, authorCampaignSequel,
    beginConstruction, createNoRulesCampaign, exportSelectedCampaign, finalizeSelectedConstruction,
    openCampaignSequel, openReadyCampaign, previewCampaignSequel, purgeSelectedCampaign,
    recoverCampaignFile, refreshSelectedCampaign, refreshSequelConfirmation, renameSelectedCampaign,
    resetSequelReview, restoreSelectedCampaign, resumeSelectedSession, selectedIndexEntry,
    startBuilderChat, startCampaignBuilder, stopSelectedSession, trashSelectedCampaign,
  } = window.SylviaCampaignActions;
  const {
    clearAcceptedInput, finishSessionActivity, persistDisconnectedActivities, reconnect,
    refreshActivityControls, renderActivityIndexes, renderResponseBlocks, respondToPlayerAction,
    restoreDisconnectedStream, restoreSelectedSessionDraft, retry, saveSelectedSessionDraft,
    setBrowserVisibility, signalActiveStreamDisconnect, startProjectionPolling, startStreamHeartbeat,
    stop, stopProjectionPolling, stopStreamHeartbeat, submitInput,
  } = window.SylviaPlayLoop;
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
    applySidebarWidth, renderSidebarState,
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
