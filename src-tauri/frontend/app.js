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
  const {
    DISCONNECTED_STREAM_KEY, PENDING_PARTY_SELECTION_KEY, controllers, state,
  } = window.SylviaState;
  const {
    $, escapeHtml, friendlyCommandError, narrationProjectionIdentity, ownerErrorText,
    renderNarrationMarkdown, uploadCommandError,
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
    renderChatGPTCapacity, renderProviderCapacity, renderSelectedProviderPreset, requireTextLength,
    resetModelsPage, saveSelectedProvider, selectChatGPTModel, selectClaudeModel,
    selectDiscoveredProviderModel, selectedChatGPTFacts, setTheme, showAccountView, showAddModelChoices,
    showModelEditorStep, showModelsOverview, showSettingsTab, toggleAdminAudit, updateChatGPTConnection,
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
    previewSelectedCharacterCard, refreshRulesetBrowser, rulesetPackageName, selectRulesetPackage,
    startImportRepair, updateRulesetCompareButton,
  } = window.SylviaRulesetBrowser;
  const {
    campaignOpenSession, concisePackageLabel, openBuilderChat, recentCampaign, refreshBuilderChats,
    refreshCampaignIndex, refreshNavigationIndexes, renderBuilderChatRail, renderHome, showHome,
    updateCampaignSetupControl,
  } = window.SylviaCampaignIndex;
  const {
    ACTION_QUEUE_PANEL_ID, askInApp, gamePanels, panelLayout, panelWindowBridge, publishPanelWorkspace,
    savePanelLayout,
  } = window.SylviaGamePanels;
  const { sequenceLanes } = window.SylviaActionQueue;
  const {
    campaignDisplayPending, cancelCampaignOpening, clearCampaignFrame, openCampaign, readableToolName,
    updateChronology, updateLifecycleControls,
  } = window.SylviaSessionView;
  const { rulesetCardMarkup, toolResultMarkup } = window.SylviaResultCards;
  const {
    groupedAgentActivity, narrationNoticeKey, narrationNotices, renderBuilderSession,
    renderPlayerProjection, withActMarkers, withCampaignEnding,
  } = window.SylviaSessionRender;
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

  // ---- Campaign construction: confirm stable identity, then bind Builder lane ----
  function selectedCampaignPlan() {
    const planId = $('construction-template').value;
    return state.campaignCreationCatalog.find(
      (item) => item.kind === 'campaign_plan' && item.id === planId
    ) || null;
  }

  function updateConstructionNameSuggestion(plan = selectedCampaignPlan()) {
    if (!state.constructionNameSuggested || !plan?.title) return;
    $('construction-name').value = plan.title;
  }

  function updateReusableLibraryDeleteControls() {
    const plan = selectedCampaignPlan();
    $('delete-reusable-plan-btn').hidden = !(plan?.reusable && plan.content_sha256);
    $('export-campaign-plan-btn').hidden = !(plan?.content_sha256);
    const player = (state.campaignPartyOptions?.player_archetypes || []).find(
      (item) => item.id === $('rift-archetype').value
    );
    $('delete-reusable-player-btn').hidden = !(player?.reusable && player.content_sha256 && !player.builtin_starter);
  }

  async function deleteReusableLibraryEntry(item) {
    if (!item?.reusable || !item.id || !item.content_sha256 ||
        !state.bridge?.delete_reusable_library_entry) return;
    const typeLabel = item.kind === 'campaign_plan'
      ? 'Campaign Plan' : item.kind === 'companion' ? 'Companion' : 'Character';
    const name = item.title || item.name || item.label || item.id;
    if (!await askInApp({ title: `Delete Saved ${typeLabel}`,
      message: `Permanently delete the saved ${typeLabel} “${name}”? ` +
        'Its Builder chat and existing campaigns will remain.',
      confirmLabel: 'Delete', danger: true })) return;
    const constructionGeneration = state.constructionPanelGeneration;
    const campaignId = state.activeCampaignId;
    const sessionId = state.activeSessionId;
    const stillViewingSetup = () => constructionGeneration === state.constructionPanelGeneration &&
      campaignId === state.activeCampaignId && sessionId === state.activeSessionId &&
      !$('construction-panel').hidden;
    let result;
    try {
      result = await state.bridge.delete_reusable_library_entry({
        kind: item.kind,
        artifact_id: item.id,
        expected_content_sha256: item.content_sha256,
        confirmation: `permanently delete ${item.id}`,
      });
    } catch (e) {
      if (!stillViewingSetup()) return;
      setInlineStatus(friendlyCommandError(
        `Could not delete saved ${typeLabel}`, e
      ), 'construction');
      return;
    }
    if (stillViewingSetup()) {
      setInlineStatus(result?.deleted
        ? `Deleted saved ${typeLabel} “${name}”`
        : `Saved ${typeLabel} “${name}” was already absent`, 'construction');
    }
    try {
      const catalog = await state.bridge.campaign_creation_catalog() || [];
      state.campaignCreationCatalog = catalog;
      state.reusableCampaignPlans = catalog.filter(
        (entry) => entry.kind === 'campaign_plan' && entry.reusable === true
      );
      if (!stillViewingSetup()) return;
      updateConstructionPlans();
    } catch (e) {
      if (!stillViewingSetup()) return;
      setInlineStatus(result?.deleted
        ? `Deleted saved ${typeLabel} “${name}”; refresh the library to update this list`
        : `Saved ${typeLabel} “${name}” was already absent; library refresh failed`, 'construction');
    }
  }

  async function deleteSelectedReusablePlan() {
    const plan = selectedCampaignPlan();
    if (plan) await deleteReusableLibraryEntry(plan);
  }

  async function exportSelectedCampaignPlan() {
    const plan = selectedCampaignPlan();
    if (!plan?.content_sha256 || !state.bridge?.export_campaign_plan_file) return;
    const sessionId = state.activeSessionId;
    const stillSelected = () => sessionId === state.activeSessionId &&
      selectedCampaignPlan()?.id === plan.id;
    $('export-campaign-plan-btn').disabled = true;
    try {
      const result = await state.bridge.export_campaign_plan_file(
        `export-plan-${crypto.randomUUID()}`, plan.id, plan.content_sha256,
      );
      if (stillSelected()) {
        setInlineStatus(result.status === 'cancelled'
          ? 'Campaign Plan export cancelled'
          : `Exported ${result.file_name || plan.title} with its Setting and Ruleset`, 'construction');
      }
    } catch (error) {
      if (stillSelected()) setInlineStatus('Campaign Plan export failed', 'construction');
    } finally {
      $('export-campaign-plan-btn').disabled = false;
    }
  }

  // A setup Plan's Setting supplies an authored party template (archetypes and companions).
  function usesBundledCampaignSetup() {
    return Boolean(selectedCampaignPlan()?.setup_id);
  }

  function campaignPartyRequestKey() {
    return JSON.stringify([
      $('construction-package').value,
      $('construction-setting').value,
      $('construction-template').value,
    ]);
  }

  function selectedPartySourceIdentity() {
    const plan = selectedCampaignPlan();
    if (!plan?.id || !plan.content_sha256) return null;
    const binding = (source) => source && source.id && source.version && source.content_sha256
      ? { id: source.id, version: source.version, content_sha256: source.content_sha256 }
      : null;
    return {
      plan_id: plan.id,
      plan_sha256: plan.content_sha256,
      ruleset: binding(plan.ruleset),
      setting: binding(plan.campaign_setting),
    };
  }

  function pendingPartyStorageId(campaignId, sessionId) {
    return JSON.stringify([campaignId, sessionId]);
  }

  // Persistence may reorder JSON keys; compare the exact identity values, not serialization order.
  function partySourceIdentityMatches(left, right) {
    if (!left || !right) return false;
    const bindingMatches = (a, b) => !a || !b ? a === b :
      a.id === b.id && a.version === b.version && a.content_sha256 === b.content_sha256;
    return left.plan_id === right.plan_id && left.plan_sha256 === right.plan_sha256 &&
      bindingMatches(left.ruleset, right.ruleset) && bindingMatches(left.setting, right.setting);
  }

  function pendingPartySelections(storage) {
    try {
      const saved = JSON.parse(storage.getItem(PENDING_PARTY_SELECTION_KEY) || '{}');
      return saved && saved.version === 1 && saved.interviews &&
        typeof saved.interviews === 'object' ? saved.interviews : {};
    } catch (_error) {
      return {};
    }
  }

  function savePendingPartySelection(storage, campaignId, sessionId, source, selection) {
    if (!storage || !campaignId || !sessionId || !source || !selection) return;
    const interviews = pendingPartySelections(storage);
    interviews[pendingPartyStorageId(campaignId, sessionId)] = {
      source,
      selection: {
        archetype_id: String(selection.archetype_id || ''),
        companion_ids: Array.isArray(selection.companion_ids)
          ? selection.companion_ids.map(String) : [],
      },
    };
    try {
      storage.setItem(PENDING_PARTY_SELECTION_KEY, JSON.stringify({ version: 1, interviews }));
    } catch (_error) { /* best-effort UI draft persistence */ }
  }

  function loadPendingPartySelection(storage, campaignId, sessionId, source) {
    if (!storage || !campaignId || !sessionId || !source) return null;
    const saved = pendingPartySelections(storage)[pendingPartyStorageId(campaignId, sessionId)];
    return saved && partySourceIdentityMatches(saved.source, source)
      ? saved.selection : null;
  }

  function clearPendingPartySelection(storage, campaignId, sessionId) {
    if (!storage || !campaignId || !sessionId) return;
    const interviews = pendingPartySelections(storage);
    delete interviews[pendingPartyStorageId(campaignId, sessionId)];
    try {
      storage.setItem(PENDING_PARTY_SELECTION_KEY, JSON.stringify({ version: 1, interviews }));
    } catch (_error) { /* best-effort UI draft persistence */ }
  }

  function persistSelectedPendingParty() {
    const source = selectedPartySourceIdentity();
    if (!source || !state.constructionDraftId || !state.activeSessionId) return;
    savePendingPartySelection(
      localStorage, state.constructionDraftId, state.activeSessionId, source,
      selectedCampaignParty(),
    );
  }

  function selectedCampaignParty() {
    return {
      archetype_id: $('rift-archetype').value,
      companion_ids: [...$('rift-companions').querySelectorAll(
        'input[type="checkbox"]:checked'
      )].map((input) => input.value),
    };
  }

  function campaignPartyOptionsReady() {
    return state.campaignPartyOptionsStatus === 'ready' &&
      state.campaignPartyOptionsKey === campaignPartyRequestKey();
  }

  function selectedPlanRequiresPartyOptions() {
    return Boolean(selectedCampaignPlan());
  }

  function campaignPartySelectionProblem() {
    if (!selectedPlanRequiresPartyOptions()) return null;
    if (currentCampaignPartyRepair()) return currentCampaignPartyRepair().message;
    if (!campaignPartyOptionsReady()) {
      return state.campaignPartyOptionsStatus === 'loading'
        ? 'Campaign party choices are still loading'
        : 'Campaign party choices are unavailable for the current selections';
    }
    const options = state.campaignPartyOptions || {};
    const policy = selectedStartingPartyPolicy();
    const player = (options.player_archetypes || []).find(
      (item) => item.id === $('rift-archetype').value
    );
    if (!player || player.campaign_ready === false) {
      return 'A campaign-ready Player Character is required';
    }
    const required = Array.isArray(policy.required_companions)
      ? policy.required_companions : [];
    const missingRequired = required.some((reference) => {
      const item = (options.companions || []).find((candidate) =>
        referenceMatches(candidate.source_ref, reference)
      );
      return !item || item.campaign_ready === false;
    });
    if (missingRequired) return 'A required Companion is unavailable or incomplete';
    const minimum = Number(policy.custom_companions?.minimum ?? 0);
    const maximum = Number(policy.custom_companions?.maximum ?? 0);
    const count = selectedCustomCompanionInputs().length;
    return count < minimum || count > maximum
      ? `Choose between ${minimum} and ${maximum} custom companions`
      : null;
  }

  function updateCampaignPartyActionAvailability() {
    const repair = currentCampaignPartyRepair();
    $('construction-party-repair').hidden = !repair;
    $('construction-party-repair-message').textContent = repair?.message || '';
    updateCharacterProfileControls();
    const ready = !selectedPlanRequiresPartyOptions() ||
      (campaignPartyOptionsReady() && !campaignPartySelectionProblem());
    if (currentConstructionStepId() === 'participants') {
      $('construction-next-btn').disabled = !ready;
    }
    if (currentConstructionStepId() === 'review') {
      $('begin-construction-btn').disabled = !ready || state.campaignConfirmationPending;
    }
  }

  // Keep repair scoped to the selected Interview and content, never another open session.
  function currentCampaignPartyRepair() {
    const repair = state.campaignPartyRepair;
    return repair && repair.campaignId === state.activeCampaignId &&
      repair.sessionId === state.activeSessionId && repair.key === campaignPartyRequestKey()
      ? repair : null;
  }

  // Reselection changes only the visible draft; the ordinary Continue action saves the answer.
  function reselectCampaignParty() {
    if (!currentCampaignPartyRepair() || !campaignPartyOptionsReady()) return;
    state.campaignPartyRepair = null;
    renderCampaignPartyOptions(state.campaignPartyOptions, null);
    if (constructionStepIds.indexOf(currentConstructionStepId()) >
        constructionStepIds.indexOf('participants')) {
      void navigateConstructionInterview('participants');
    }
    updateCampaignPartyActionAvailability();
  }

  async function refreshCampaignPartyOptions({ preserveSelection = null, savedTarget = null } = {}) {
    if (state.constructionRestoreInProgress) return null;
    const key = campaignPartyRequestKey();
    const rulesetSelection = $('construction-package').value;
    const settingId = $('construction-setting').value;
    const planId = $('construction-template').value;
    const generation = ++state.campaignPartyOptionsGeneration;
    const campaignId = state.activeCampaignId;
    const sessionId = state.activeSessionId;
    const selection = preserveSelection || selectedCampaignParty();
    const stillCurrent = () => generation === state.campaignPartyOptionsGeneration &&
      key === campaignPartyRequestKey() && campaignId === state.activeCampaignId &&
      sessionId === state.activeSessionId;
    state.campaignPartyOptionsKey = key;
    state.campaignPartyOptionsStatus = 'loading';
    renderCampaignPartyOptions(null, selection, 'Loading campaign party choices…');
    updateCampaignPartyActionAvailability();
    if (!state.bridge?.campaign_party_options || !rulesetSelection || !settingId ||
        !planId || planId === 'custom') {
      if (!stillCurrent()) return null;
      state.campaignPartyOptionsStatus = 'error';
      renderCampaignPartyOptions(null, null, 'Choose a Ruleset, Setting, and Campaign Plan first.');
      updateCampaignPartyActionAvailability();
      return null;
    }
    try {
      const options = await state.bridge.campaign_party_options({
        ruleset_selection: rulesetSelection,
        setting_id: settingId,
        plan_id: planId,
      });
      if (!stillCurrent()) return null;
      if (!options || options.template_id !== planId) {
        throw new Error('Campaign party choices did not match the selected Campaign Plan');
      }
      state.campaignPartyOptionsStatus = 'ready';
      const missingCompanions = (selection?.companion_ids || []).filter((id) =>
        !(options.companions || []).some((item) => item.id === id && item.campaign_ready !== false));
      const missingPlayer = selection?.archetype_id && !(options.player_archetypes || []).some(
        (item) => item.id === selection.archetype_id && item.campaign_ready !== false);
      const targetChanged = savedTarget &&
        !partySourceIdentityMatches(savedTarget, selectedPartySourceIdentity());
      if (targetChanged || missingCompanions.length || missingPlayer) {
        state.campaignPartyRepair = {
          campaignId, sessionId, key,
          message: (targetChanged ? 'The selected campaign content has changed since this Interview was saved. ' :
            'A saved Player Character or companion is unavailable for the current content. ' +
            'The selected content may have changed. ') + 'Your saved answers and character files are kept. ' +
            'Choose Reselect party to select compatible characters or adapt a Universal character card.',
        };
      }
      renderCampaignPartyOptions(options, selection);
      updateCampaignPartyActionAvailability();
      return options;
    } catch (e) {
      if (!stillCurrent()) return null;
      state.campaignPartyOptionsStatus = 'error';
      renderCampaignPartyOptions(
        null,
        null,
        friendlyCommandError('Campaign party choices are unavailable', e),
      );
      updateCampaignPartyActionAvailability();
      return null;
    }
  }

  // General sources are selectable only for adaptation, never as ready party members.
  function renderCharacterProfiles() {
    const select = $('character-profile-select');
    if (!select) return;
    const previous = select.value;
    const profiles = (state.campaignCreationCatalog || []).filter((item) => item.kind === 'character_profile');
    select.innerHTML = '<option value="">Choose a Universal character card</option>' +
      profiles.map((item) => `<option value="${escapeHtml(item.id)}">` +
        `${escapeHtml(item.name)} · ${escapeHtml(item.id.slice(-8))} — Needs adaptation</option>`).join('');
    select.value = profiles.some((item) => item.id === previous) ? previous : '';
    updateCharacterProfileControls();
  }

  // Match the Companion allowance and keep new-chat launch activity scoped to its Interview.
  function updateCharacterProfileControls() {
    const group = $('character-profile-picker'), select = $('character-profile-select');
    const button = $('adapt-character-profile-btn'), summary = $('character-profile-summary');
    if (!group || !select || !button || !summary) return;
    const profiles = (state.campaignCreationCatalog || []).filter((item) => item.kind === 'character_profile');
    const profile = profiles.find((item) => item.id === select.value);
    const maximum = Number(selectedStartingPartyPolicy().custom_companions?.maximum ?? 0);
    const allowed = campaignPartyOptionsReady() && maximum > selectedCustomCompanionInputs().length;
    const busy = state.builderLaunchPending.has(state.activeSessionId) || selectedSessionIsWorking();
    group.hidden = !allowed;
    select.disabled = busy || !profiles.length;
    button.disabled = !allowed || busy || !profile;
    $('rift-create-companion').disabled = busy;
    summary.textContent = profile ? `${profile.summary} — Needs adaptation to this campaign.` :
      profiles.length ? 'Choose a source to adapt; the original will stay unchanged.' :
        'Import a character card or create and save one in a Builder chat first.';
  }

  async function adaptSelectedCharacterProfile() {
    updateCharacterProfileControls();
    if ($('adapt-character-profile-btn').disabled) return;
    const profile = (state.campaignCreationCatalog || []).find((item) =>
      item.kind === 'character_profile' && item.id === $('character-profile-select').value);
    if (profile) await startCreationSubflow('companion', `Adapt ${profile.name} as Companion`, null, profile);
  }

  function updateConstructionMode() {
    renderCampaignPlanBrowser();
    const selection = selectedCampaignParty();
    updateConstructionNameSuggestion();
    if (state.campaignPartyOptionsKey !== campaignPartyRequestKey()) {
      state.campaignPartyOptions = null;
      state.campaignPartyOptionsStatus = 'idle';
    }
    applyStartingPartyPolicy();
    updateReusableLibraryDeleteControls();
    $('campaign-player-label').textContent = usesBundledCampaignSetup()
      ? 'Player Character archetype'
      : 'Player Character';
    if ($('construction-panel').parentElement === $('chronology') && $('construction-panel').hidden) {
      setInlineStatus('Loading campaign Interview…', 'construction');
    } else if (!usesBundledCampaignSetup()) {
      setInlineStatus('Create New opens a saved Builder chat. Return to this interview whenever you are ready.', 'construction');
    }
    void refreshCampaignPartyOptions({ preserveSelection: selection });
  }

  function selectedStartingPartyPolicy() {
    return state.campaignPartyOptions?.starting_party || selectedCampaignPlan()?.starting_party || {
      player_character: { mode: 'compatible' },
      required_companions: [],
      custom_companions: { minimum: 0, maximum: 5 },
    };
  }

  function referenceMatches(left, right) {
    return Boolean(left && right && left.id === right.id && left.path === right.path);
  }

  function selectedCustomCompanionInputs() {
    return [...$('rift-companions').querySelectorAll('input[type="checkbox"]')]
      .filter((input) => input.checked && input.dataset.required !== 'true');
  }

  function enforceCompanionMaximum() {
    const policy = selectedStartingPartyPolicy();
    const maximum = Number(policy.custom_companions?.maximum ?? 0);
    const inputs = [...$('rift-companions').querySelectorAll('input[type="checkbox"]')];
    const selectedCustom = inputs.filter(
      (input) => input.checked && input.dataset.required !== 'true'
    );
    inputs.forEach((input) => {
      if (input.dataset.profileRequired === 'true') {
        input.checked = false;
        input.disabled = true;
      } else if (input.dataset.required === 'true') {
        input.checked = true;
        input.disabled = true;
      } else {
        input.disabled = !input.checked && selectedCustom.length >= maximum;
      }
    });
    $('rift-create-companion').hidden = maximum === 0 || selectedCustom.length >= maximum;
    updateCampaignPartyActionAvailability();
  }

  function applyStartingPartyPolicy() {
    if (!state.campaignPartyOptions || !$('rift-archetype') || !$('rift-companions')) return;
    const policy = selectedStartingPartyPolicy();
    const playerPolicy = policy.player_character || { mode: 'compatible' };
    const archetypes = state.campaignPartyOptions.player_archetypes || [];
    if (playerPolicy.mode === 'fixed') {
      const fixed = archetypes.find((item) =>
        referenceMatches(item.source_ref, playerPolicy.character)
      );
      [...$('rift-archetype').options].forEach((option) => {
        option.hidden = option.value !== fixed?.id;
      });
      $('rift-archetype').value = fixed?.campaign_ready === false ? '' : fixed?.id || '';
      $('rift-archetype').disabled = true;
      $('rift-create-player').hidden = true;
    } else {
      [...$('rift-archetype').options].forEach((option) => { option.hidden = false; });
      $('rift-archetype').disabled = false;
      $('rift-create-player').hidden = false;
      const current = archetypes.find((item) => item.id === $('rift-archetype').value);
      if (!current || current.campaign_ready === false) {
        $('rift-archetype').value = '';
      }
    }

    const required = Array.isArray(policy.required_companions)
      ? policy.required_companions : [];
    const minimum = Number(policy.custom_companions?.minimum ?? 0);
    const maximum = Number(policy.custom_companions?.maximum ?? 0);
    const inputs = [...$('rift-companions').querySelectorAll('input[type="checkbox"]')];
    inputs.forEach((input) => {
      const item = (state.campaignPartyOptions.companions || []).find(
        (candidate) => candidate.id === input.value
      );
      const isRequired = required.some((reference) =>
        referenceMatches(item?.source_ref, reference)
      );
      input.dataset.required = isRequired ? 'true' : 'false';
      const profileRequired = input.dataset.profileRequired === 'true';
      input.disabled = isRequired || profileRequired;
      if (profileRequired) input.checked = false;
      else if (isRequired) input.checked = true;
      const label = input.closest('label');
      if (label) {
        label.hidden = !isRequired && maximum === 0 && input.dataset.reusable !== 'true';
      }
    });
    const custom = selectedCustomCompanionInputs();
    custom.slice(maximum).forEach((input) => { input.checked = false; });
    $('rift-companion-policy').textContent = required.length
      ? `(${required.length} required; choose ${minimum}–${maximum} additional)`
      : maximum === 0
        ? '(none allowed by this Campaign Plan)'
        : `(choose ${minimum}–${maximum})`;
    enforceCompanionMaximum();
    updateCampaignPartyActionAvailability();
  }

  function exactBindingMatches(entry, binding) {
    return Boolean(entry && binding &&
      entry.package_id === binding.id &&
      entry.version === binding.version &&
      entry.sha256 === binding.content_sha256);
  }

  function resolveCampaignCreationOptions(catalog, rulesetSelection, settingId = '') {
    const rulesetChoice = catalog.find(
      (item) => item.kind === 'ruleset' && (item.selection_id === rulesetSelection ||
        item.selection_aliases?.includes(rulesetSelection))
    ) || null;
    const sourceRuleset = rulesetChoice ? {
      id: rulesetChoice.id,
      version: rulesetChoice.version,
      content_sha256: rulesetChoice.content_sha256,
    } : null;
    const settings = rulesetChoice?.compatible_settings || [];
    const setting = settings.find((item) => item.id === settingId) || settings[0] || null;
    const ruleset = setting?.ruleset || sourceRuleset;
    const plans = catalog.filter((item) =>
      item.kind === 'campaign_plan' &&
      (setting?.ruleset
        ? item.ruleset?.id === ruleset?.id && item.campaign_setting?.id === setting.id
        : exactBindingMatches({
        package_id: ruleset?.id,
        version: ruleset?.version,
        sha256: ruleset?.content_sha256,
      }, item.ruleset) &&
      exactBindingMatches({
        package_id: setting?.id,
        version: setting?.version,
        sha256: setting?.content_sha256,
      }, item.campaign_setting))
    );
    return { rulesetChoice, ruleset, settings, setting, plans };
  }

  function selectedRulesetBinding() {
    return resolveCampaignCreationOptions(
      state.campaignCreationCatalog,
      $('construction-package').value,
      $('construction-setting').value,
    ).ruleset;
  }

  function selectedCandidateSettingBindings() {
    return resolveCampaignCreationOptions(
      state.campaignCreationCatalog,
      $('construction-package').value,
      $('construction-setting').value,
    ).settings;
  }

  function savedPlanCopyLabel(plan) {
    return plan?.reusable && typeof plan.content_sha256 === 'string'
      ? `Saved copy ${plan.content_sha256.slice(0, 12)}` : '';
  }

  // Browsing filters never write an Interview answer; only the existing Continue action does.
  let campaignPlanBrowser = null;
  function renderCampaignPlanBrowser() {
    const container = $('campaign-plan-browser');
    if (!container || !window.SylviaPlanBrowser) return;
    if (!campaignPlanBrowser) {
      campaignPlanBrowser = window.SylviaPlanBrowser.create(container, (planId) => {
        $('construction-template').value = planId;
        updateConstructionMode();
      });
    }
    $('construction-template').hidden = true;
    container.hidden = false;
    campaignPlanBrowser.update({
      plans: resolveCampaignCreationOptions(state.campaignCreationCatalog,
        $('construction-package').value, $('construction-setting').value).plans,
      selectedId: $('construction-template').value,
      contextKey: [state.activeSessionId, $('construction-package').value,
        $('construction-setting').value].join('|'),
    });
  }

  function updateConstructionPlans() {
    const previous = $('construction-template').value;
    const compatiblePlans = resolveCampaignCreationOptions(
      state.campaignCreationCatalog,
      $('construction-package').value,
      $('construction-setting').value,
    ).plans;
    $('construction-template').innerHTML = '<option value="">Choose a Campaign Plan…</option>' +
      compatiblePlans.map((item) =>
      `<option value="${escapeHtml(item.id)}">${escapeHtml(item.title)}` +
      `${item.reusable ? ` · ${escapeHtml(savedPlanCopyLabel(item) || 'Saved')}` : ''}</option>`
    ).join('') +
      '<option value="custom">Create a new Campaign Plan…</option>';
    if (compatiblePlans.some(item => item.id === previous)) {
      $('construction-template').value = previous;
    }
    updateConstructionMode();
  }

  function updateConstructionCompatibility() {
    const catalogSettings = new Map(
      state.campaignCreationCatalog
        .filter((item) => item.kind === 'campaign_setting')
        .map((item) => [`${item.id}|${item.version}`, item])
    );
    const settings = selectedCandidateSettingBindings();
    $('construction-setting').innerHTML = settings.length
      ? settings.map((binding) => {
        const item = catalogSettings.get(`${binding.id}|${binding.version}`);
        const label = item?.title || `${binding.id} ${binding.version}`;
        return `<option value="${escapeHtml(binding.id)}">${escapeHtml(label)}</option>`;
      }).join('')
      : '<option value="">No compatible installed Setting</option>';
    updateConstructionPlans();
  }

  function constructionSections() {
    return [...$('construction-panel').querySelectorAll('[data-construction-step]')].filter(
      (section) => ($('construction-package').value ||
        ['ruleset', 'name', 'boundaries_preferences', 'specific_requests', 'review']
          .includes(section.dataset.stepId)) &&
        (!section.hasAttribute('data-contribution-step') ||
          Boolean(state.constructionContributions[section.dataset.stepId]))
    );
  }

  function activeConstructionStepIds() {
    return constructionSections().map((section) => section.dataset.stepId);
  }

  function currentConstructionStepId() {
    return activeConstructionStepIds()[state.constructionStep] || 'ruleset';
  }

  function constructionReviewText() {
    const companionCount = $('rift-companions').querySelectorAll(
      'input[type="checkbox"]:checked'
    ).length;
    const ruleset = $('construction-package').selectedOptions[0]?.textContent || 'No Ruleset';
    const requests = $('construction-no-requests').checked
      ? 'No additional requests'
      : $('construction-premise').value.trim();
    return [
      `Ruleset: ${ruleset}`,
      ...($('construction-package').value ? [
        `Setting: ${$('construction-setting').selectedOptions[0]?.textContent || ''}`,
        `Plan: ${$('construction-template').selectedOptions[0]?.textContent || ''}`,
      ] : []),
      `Campaign: ${$('construction-name').value.trim()}`,
      ...($('construction-package').value ? [
        `Player Character: ${selectedRiftPlayerName()}`,
        `Companions: ${companionCount}`,
      ] : []),
      `Boundaries: ${$('construction-boundaries').value.trim() || 'None specified'}`,
      `Preferences: ${$('construction-preferences').value.trim() || 'None specified'}`,
      `Specific requests: ${requests || 'None'}`,
    ].map((line) => `<div>${escapeHtml(line)}</div>`).join('');
  }

  function showConstructionStep(step) {
    const sections = constructionSections();
    $('construction-panel').querySelectorAll('[data-construction-step]').forEach(
      (section) => { section.hidden = true; }
    );
    state.constructionStep = Math.max(0, Math.min(step, sections.length - 1));
    sections[state.constructionStep].hidden = false;
    $('construction-progress').textContent =
      `Step ${state.constructionStep + 1} of ${sections.length}`;
    $('construction-back-btn').hidden = state.constructionStep === 0;
    $('construction-back-btn').disabled = false;
    $('construction-next-btn').hidden = state.constructionStep === sections.length - 1;
    // A party restriction belongs to that step, not the earlier choices used to repair it.
    $('construction-next-btn').disabled = false;
    $('begin-construction-btn').hidden = state.constructionStep !== sections.length - 1;
    if (state.constructionStep === sections.length - 1) {
      $('construction-review').innerHTML = constructionReviewText();
      $('save-reusable-plan-btn').hidden = !state.hasDerivedCampaignPlan;
    }
    updateCampaignPartyActionAvailability();
    const focusable = sections[state.constructionStep].querySelector(
      'select:not([hidden]), input:not([hidden]), textarea:not([hidden])'
    );
    if (focusable) focusable.focus();
  }

  function showConstructionStepId(stepId) {
    const index = activeConstructionStepIds().indexOf(stepId);
    showConstructionStep(index >= 0 ? index : 0);
  }

  function constructionStepIsValid() {
    const stepId = currentConstructionStepId();
    if (stepId === 'plan' && !$('construction-template').value) {
      setInlineStatus('Choose a Campaign Plan before continuing.', 'construction');
      return false;
    }
    if (stepId === 'plan' && $('construction-template').value === 'custom') {
      void startCreationSubflow('plan', 'Create a new Campaign Plan');
      return false;
    }
    if (stepId === 'setting' && !$('construction-setting').value) {
      setInlineStatus(selectedCandidateSettingBindings().length
          ? 'Choose a Campaign Setting before continuing.'
          : 'No compatible Setting is installed. Create one or go Back.', 'construction');
      return false;
    }
    if (stepId === 'name' && !$('construction-name').value.trim()) {
      setInlineStatus('Campaign name required', 'construction');
      return false;
    }
    if (stepId === 'name') {
      try { requireTextLength($('construction-name').value.trim(), 'Campaign name', 120); }
      catch (error) { setInlineStatus(error.message, 'construction'); return false; }
    }
    if (stepId === 'participants') {
      const partyProblem = campaignPartySelectionProblem();
      if (partyProblem) {
        setInlineStatus(partyProblem, 'construction');
        return false;
      }
      if (!selectedPlanRequiresPartyOptions()) return true;
      const policy = selectedStartingPartyPolicy();
      const minimum = Number(policy.custom_companions?.minimum ?? 0);
      const maximum = Number(policy.custom_companions?.maximum ?? 0);
      const count = selectedCustomCompanionInputs().length;
      if (count < minimum || count > maximum) {
        setInlineStatus(`Choose between ${minimum} and ${maximum} custom companions`, 'construction');
        return false;
      }
    }
    if (stepId === 'specific_requests' &&
        !$('construction-no-requests').checked && !$('construction-premise').value.trim()) {
      setInlineStatus('Enter a request or choose No additional requests', 'construction');
      return false;
    }
    if (stepId.endsWith('_contribution')) {
      const contribution = state.constructionContributions[stepId];
      if (!contribution) return false;
      const answers = contributionAnswer(stepId).value.answers;
      const missing = contribution.questions.some((question) => {
        const condition = question.condition;
        const active = !condition || answers[condition.question_id] === condition.equals;
        return active && question.required && !String(answers[question.id] ?? '').trim();
      });
      if (missing) {
        setInlineStatus('Answer every required artifact question', 'construction');
        return false;
      }
    }
    return true;
  }

  const constructionStepIds = [
    'ruleset', 'setting', 'plan', 'ruleset_contribution',
    'setting_contribution', 'plan_contribution', 'name', 'participants',
    'boundaries_preferences', 'specific_requests', 'review'
  ];

  function contributionAnswer(stepId) {
    const contribution = state.constructionContributions[stepId];
    const answers = {};
    const visible = [];
    if (!contribution) return { visible: '', value: { contribution_id: '', answers } };
    contribution.questions.forEach((question) => {
      const input = document.querySelector(
        `[data-contribution-step-id="${CSS.escape(stepId)}"]` +
        `[data-contribution-question-id="${CSS.escape(question.id)}"]`
      );
      if (!input || input.closest('[data-contribution-question]').hidden) return;
      const value = input.value.trim();
      if (!value) return;
      answers[question.id] = value;
      const label = question.type === 'choice'
        ? question.options.find((option) => option.id === value)?.label || value
        : value;
      visible.push(`${question.prompt} ${label}`);
    });
    return {
      visible: visible.join('; ') || 'No additional answers',
      value: { contribution_id: contribution.id, answers },
    };
  }

  function contributionNeedsAdaptive(stepId, captured) {
    const contribution = state.constructionContributions[stepId];
    if (!contribution) return false;
    const answers = captured.value.answers;
    return contribution.questions.some((question) => {
      const condition = question.condition;
      const active = !condition || answers[condition.question_id] === condition.equals;
      return active && question.adaptive && Object.hasOwn(answers, question.id);
    });
  }

  function updateContributionConditions(stepId) {
    const contribution = state.constructionContributions[stepId];
    if (!contribution) return;
    const answers = contributionAnswer(stepId).value.answers;
    const section = document.querySelector(`[data-step-id="${stepId}"]`);
    contribution.questions.forEach((question) => {
      const wrapper = section.querySelector(
        `[data-contribution-question="${question.id}"]`
      );
      const condition = question.condition;
      wrapper.hidden = Boolean(condition) && answers[condition.question_id] !== condition.equals;
    });
  }

  function renderContribution(stepId, contribution) {
    state.constructionContributions[stepId] = contribution;
    const section = document.querySelector(`[data-step-id="${stepId}"]`);
    section.querySelector('[data-contribution-title]').textContent = contribution.title;
    const container = section.querySelector('[data-contribution-questions]');
    container.innerHTML = contribution.questions.map((question) => {
      const required = question.required ? ' required' : '';
      const control = question.type === 'choice'
        ? `<select data-contribution-step-id="${escapeHtml(stepId)}" ` +
          `data-contribution-question-id="${escapeHtml(question.id)}"${required}>` +
          `<option value="">Choose…</option>` + question.options.map((option) =>
            `<option value="${escapeHtml(option.id)}">${escapeHtml(option.label)}</option>`
          ).join('') + '</select>'
        : `<textarea rows="3" maxlength="2000" autocomplete="off" ` +
          `data-contribution-step-id="${escapeHtml(stepId)}" ` +
          `data-contribution-question-id="${escapeHtml(question.id)}"${required}></textarea>`;
      return `<label data-contribution-question="${escapeHtml(question.id)}">` +
        `${escapeHtml(question.prompt)}${control}</label>`;
    }).join('');
    container.querySelectorAll('select, textarea').forEach((input) => {
      input.addEventListener('change', () => updateContributionConditions(stepId));
      input.addEventListener('input', () => updateContributionConditions(stepId));
    });
    updateContributionConditions(stepId);
  }

  async function loadContribution(stepId) {
    if (!stepId.endsWith('_contribution') ||
        !state.bridge?.guided_campaign_contribution || !state.activeSessionId) return null;
    const sessionId = state.activeSessionId;
    const revision = state.constructionRevision;
    const generation = state.constructionPanelGeneration;
    const contribution = await state.bridge.guided_campaign_contribution(
      sessionId,
      stepId,
    );
    if (state.activeSessionId !== sessionId || state.constructionRevision !== revision ||
        state.constructionPanelGeneration !== generation) return null;
    if (contribution) renderContribution(stepId, contribution);
    return contribution;
  }

  function constructionStepAnswer() {
    const stepId = currentConstructionStepId();
    if (stepId === 'ruleset') {
      const selected = $('construction-package').selectedOptions[0];
      return {
        visible: selected?.textContent || 'No Ruleset — narrative play',
        value: { candidate_id: $('construction-package').value || null },
      };
    }
    if (stepId === 'setting') {
      const selected = $('construction-setting').selectedOptions[0];
      return {
        visible: selected?.textContent || 'No Campaign Setting',
        value: {
          setting_id: $('construction-setting').value || null,
          candidate_id: selectedCandidateSettingBindings().find(
            (item) => item.id === $('construction-setting').value
          )?.candidate_id || null,
        },
      };
    }
    if (stepId === 'plan') {
      const selected = $('construction-template').selectedOptions[0];
      return {
        visible: selected?.textContent || $('construction-template').value,
        value: { plan_id: $('construction-template').value,
          ...(selectedPartySourceIdentity() ? { target_identity: selectedPartySourceIdentity() } : {}),
        },
      };
    }
    if (stepId.endsWith('_contribution')) return contributionAnswer(stepId);
    if (stepId === 'name') {
      const name = $('construction-name').value.trim();
      return { visible: name, value: { display_name: name } };
    }
    if (stepId === 'participants') {
      const companionIds = [...$('rift-companions').querySelectorAll(
        'input[type="checkbox"]:checked'
      )].map((input) => input.value);
      const playerName = selectedRiftPlayerName();
      return {
        visible: `${playerName}; ${companionIds.length} companion${companionIds.length === 1 ? '' : 's'}`,
        value: {
          archetype_id: $('rift-archetype').value,
          companion_ids: companionIds,
          ...(selectedPartySourceIdentity() ? { target_identity: selectedPartySourceIdentity() } : {}),
        },
      };
    }
    if (stepId === 'boundaries_preferences') {
      const boundaries = $('construction-boundaries').value.trim();
      const preferences = $('construction-preferences').value.trim();
      return {
        visible: `Boundaries: ${boundaries || 'None'}; Preferences: ${preferences || 'None'}`,
        value: { boundaries, preferences },
      };
    }
    const noRequests = $('construction-no-requests').checked;
    const requests = noRequests ? '' : $('construction-premise').value.trim();
    return {
      visible: noRequests ? 'No additional requests' : requests,
      value: { no_additional_requests: noRequests, requests },
    };
  }

  async function advanceConstructionInterview() {
    if ($('construction-next-btn').disabled) return;
    if (!constructionStepIsValid()) return;
    const currentStep = currentConstructionStepId();
    const captured = constructionStepAnswer();
    if (currentStep === 'specific_requests' && $('construction-package').value &&
        !captured.value.no_additional_requests) {
      await startCreationSubflow('campaign_customization', captured.visible);
      return;
    }
    const previous = state.constructionAnswers[currentStep];
    if (previous && JSON.stringify(previous.value) === JSON.stringify(captured.value)) {
      const activeSteps = activeConstructionStepIds();
      const nextKnown = activeSteps[activeSteps.indexOf(currentStep) + 1];
      await navigateConstructionInterview(nextKnown || 'review');
      return;
    }
    const currentStepIndex = constructionStepIds.indexOf(currentStep);
    const affectedSteps = constructionStepIds.slice(currentStepIndex + 1).filter(
      (stepId) => state.constructionAnswers[stepId]
    );
    if (previous && affectedSteps.length && !await askInApp({
      message: `Changing this answer will detach saved downstream work for: ${affectedSteps.join(', ')}. ` +
        'Builder chats and reusable artifacts will be kept. Continue?',
      confirmLabel: 'Continue' })) return;
    if (!state.bridge || !state.bridge.advance_guided_campaign_draft ||
        !state.constructionDraftId || !state.activeSessionId) return;
    const campaignId = state.constructionDraftId;
    const sessionId = state.activeSessionId;
    const generation = state.constructionPanelGeneration;
    const stillSelected = () => state.activeCampaignId === campaignId &&
      state.activeSessionId === sessionId && state.constructionPanelGeneration === generation;
    $('construction-next-btn').disabled = true;
    setInlineStatus('Saving answer…', 'construction');
    $('construction-back-btn').disabled = true;
    try {
      const result = await state.bridge.advance_guided_campaign_draft({
        operation_id: `guided-answer-${crypto.randomUUID()}`,
        campaign_id: campaignId,
        builder_session_id: sessionId,
        expected_construction_revision: state.constructionRevision,
        current_step: currentStep,
        visible_answer: captured.visible,
        answer: captured.value,
      });
      if (!stillSelected()) return;
      state.constructionRevision = result.construction_revision;
      constructionStepIds.slice(currentStepIndex + 1).forEach((stepId) => {
        delete state.constructionAnswers[stepId];
        if (stepId.endsWith('_contribution')) delete state.constructionContributions[stepId];
      });
      state.constructionAnswers[currentStep] = captured;
      if (currentStep === 'participants') {
        clearPendingPartySelection(localStorage, campaignId, sessionId);
      }
      await loadContribution(result.current_step);
      if (!stillSelected()) return;
      if (currentStep.endsWith('_contribution') &&
          contributionNeedsAdaptive(currentStep, captured)) {
        await startCreationSubflow(
          'adaptive_interpretation',
          captured.visible,
          result.answer_message_id,
        );
        return;
      }
      showConstructionStepId(result.current_step);
      setInlineStatus('Campaign Draft saved', 'construction');
      if (currentStep === 'name') {
        await refreshCampaignIndex();
        if (!stillSelected()) return;
        const renamed = selectedIndexEntry();
        if (renamed) {
          $('session-title').textContent = renamed.display_name || 'Campaign';
        }
      }
    } catch (e) {
      if (!stillSelected()) return;
      setInlineStatus(friendlyCommandError('Answer could not be saved', e), 'construction');
    } finally {
      if (stillSelected()) {
        $('construction-back-btn').disabled = false;
        $('construction-next-btn').disabled = false;
        updateCampaignPartyActionAvailability();
      }
    }
  }

  async function startCreationSubflow(purpose, visibleAnswer, triggerMessageId = null, profile = null, character = null) {
    if (!state.bridge || !state.bridge.start_guided_creation_subflow ||
        !state.constructionDraftId || !state.activeSessionId) return;
    const parentSessionId = state.activeSessionId;
    if (state.builderLaunchPending.has(parentSessionId)) return;
    state.builderLaunchPending.add(parentSessionId);
    updateCharacterProfileControls();
    try {
      // These purposes open an independent Builder chat whose first call starts by
      // itself, so its settings are chosen first. Other Builder chats wait for a message.
      let start = null;
      if (['ruleset', 'setting', 'plan', 'player_character', 'companion'].includes(purpose)) {
        start = await chooseChatStart({
          role: 'builder', title: 'Start Builder chat', action: 'Start Builder',
          model: selectedModelChoice() || defaultModelChoice(),
        });
        if (!start) {
          setInlineStatus('Builder chat not started. Nothing was sent to the model.', 'construction');
          return;
        }
      }
      setInlineStatus('Opening Builder chat…', 'construction');
      const result = await state.bridge.start_guided_creation_subflow({
        operation_id: `guided-subflow-${crypto.randomUUID()}`,
        campaign_id: state.constructionDraftId,
        parent_session_id: parentSessionId,
        expected_construction_revision: state.constructionRevision,
        purpose,
        visible_answer: visibleAnswer,
        trigger_message_id: triggerMessageId,
        ...(start?.provider_id ? { provider_id: start.provider_id, model_id: start.model_id,
          reasoning_effort: start.reasoning_effort, speed: start.speed } : {}),
        ...(profile ? { character_profile_id: profile.id,
          character_profile_sha256: profile.content_sha256 } : {}),
        ...(character ? { character_artifact_id: character.id,
          character_artifact_sha256: character.content_sha256 } : {}),
      });
      if (state.activeSessionId === parentSessionId) state.constructionRevision = result.construction_revision;
      if (result.status === 'independent') {
        await refreshBuilderChats();
        if (state.activeSessionId === parentSessionId) {
          state.activeCreationSubflow = null;
          await openBuilderChat(result.child_session_id);
          if (state.activeSessionId === result.child_session_id) {
            setInlineStatus('Builder ready · Campaign Interview saved', 'construction');
          }
        }
        void submitInput('', { builderStart: true, builderSessionId: result.child_session_id });
        return;
      }
      state.activeCreationSubflow = result;
      await refreshCampaignIndex();
      await openCampaign(result.campaign_id, result.child_session_id);
      setInlineStatus('Linked Builder chat · Campaign Interview suspended', 'construction');
    } catch (e) {
      if (state.activeSessionId !== parentSessionId) return;
      setInlineStatus(friendlyCommandError(
        'Creation Subflow could not open', e
      ), 'construction');
    } finally {
      state.builderLaunchPending.delete(parentSessionId);
      updateCharacterProfileControls();
    }
  }

  async function returnCreationSubflow(useResult) {
    const subflow = state.activeCreationSubflow;
    if (!subflow || !state.bridge || !state.bridge.return_guided_creation_subflow) return;
    setInlineStatus(useResult
      ? 'Validating and using Builder result…'
      : 'Returning to Campaign Interview…', 'construction');
    try {
      const result = await state.bridge.return_guided_creation_subflow({
        operation_id: `guided-subflow-return-${crypto.randomUUID()}`,
        campaign_id: subflow.campaign_id,
        parent_session_id: subflow.parent_session_id,
        child_session_id: subflow.child_session_id,
        expected_construction_revision: state.constructionRevision,
        use_result: useResult,
      });
      state.constructionRevision = result.construction_revision;
      if (useResult && ['plan', 'campaign_customization'].includes(subflow.purpose)) {
        state.hasDerivedCampaignPlan = true;
      }
      state.activeCreationSubflow = null;
      await refreshCampaignIndex();
      await openCampaign(result.campaign_id, result.parent_session_id);
      setInlineStatus(useResult
        ? 'Builder result selected · Campaign Draft saved'
        : 'Campaign Interview resumed without using Builder work', 'construction');
    } catch (e) {
      setInlineStatus(friendlyCommandError(
        useResult ? 'Builder result is not ready to use' : 'Could not return', e
      ), 'construction');
    }
  }

  async function saveReusableCampaignPlan() {
    if (!state.hasDerivedCampaignPlan || !state.bridge?.save_reusable_campaign_plan ||
        !state.constructionDraftId || !state.activeSessionId) return;
    const suggested = `${$('construction-name').value.trim() || 'Campaign'} Plan`;
    // One dialog asks for the name and states what saving keeps and removes.
    const title = await askInApp({ title: 'Save as New Campaign Plan',
      message: 'Save a reusable sibling? Sylvia will remove the current party and known private ' +
        'Interview overlays while preserving reusable GM-only story secrets. The current ' +
        'campaign will not be changed.',
      field: { label: 'Name the reusable Campaign Plan', value: suggested }, confirmLabel: 'Save' });
    if (title == null || !title.trim()) return;
    $('save-reusable-plan-btn').disabled = true;
    setInlineStatus('Reviewing and saving reusable Campaign Plan…', 'construction');
    try {
      const saved = await state.bridge.save_reusable_campaign_plan({
        operation_id: `save-reusable-plan-${crypto.randomUUID()}`,
        campaign_id: state.constructionDraftId,
        builder_session_id: state.activeSessionId,
        expected_construction_revision: state.constructionRevision,
        title: title.trim(),
      });
      const catalog = await state.bridge.campaign_creation_catalog();
      state.campaignCreationCatalog = catalog || [];
      state.reusableCampaignPlans = (catalog || []).filter(
        (item) => item.kind === 'campaign_plan' && item.reusable === true
      );
      setInlineStatus(`Saved ${saved.title} as a reusable Campaign Plan · current Draft unchanged`, 'construction');
    } catch (e) {
      setInlineStatus(friendlyCommandError(
        'Reusable Campaign Plan could not be saved', e
      ), 'construction');
    } finally {
      $('save-reusable-plan-btn').disabled = false;
    }
  }

  async function retreatConstructionInterview() {
    if (state.constructionStep > 0) {
      await navigateConstructionInterview(activeConstructionStepIds()[state.constructionStep - 1]);
    }
  }

  // Cursor movement preserves answers; saving a changed answer owns downstream invalidation.
  async function navigateConstructionInterview(targetStep) {
    if (!state.bridge?.navigate_guided_campaign_draft || !state.constructionDraftId ||
        !state.activeSessionId ||
        $('construction-back-btn').disabled) return;
    const campaignId = state.constructionDraftId;
    const sessionId = state.activeSessionId;
    const generation = state.constructionPanelGeneration;
    const stillSelected = () => state.activeSessionId === sessionId &&
      state.constructionDraftId === campaignId && state.constructionPanelGeneration === generation;
    $('construction-back-btn').disabled = true;
    $('construction-next-btn').disabled = true;
    setInlineStatus('Saving Interview position…', 'construction');
    try {
      const result = await state.bridge.navigate_guided_campaign_draft({
        operation_id: `guided-navigation-${crypto.randomUUID()}`,
        campaign_id: campaignId,
        builder_session_id: sessionId,
        expected_construction_revision: state.constructionRevision,
        target_step: targetStep,
      });
      if (!stillSelected()) return;
      state.constructionRevision = result.construction_revision;
      showConstructionStepId(result.current_step);
      setInlineStatus('Campaign Interview saved', 'construction');
    } catch (e) {
      if (stillSelected()) {
        setInlineStatus(friendlyCommandError('Could not change Interview step', e), 'construction');
      }
    } finally {
      if (stillSelected()) {
        $('construction-back-btn').disabled = false;
        $('construction-next-btn').disabled = false;
        updateCampaignPartyActionAvailability();
      }
    }
  }

  function reusableCharacterTargetLabel(item) {
    if (item?.reusable !== true) return '';
    const binding = (label, value, formatName = (id) => id) => value && typeof value.id === 'string' &&
      typeof value.version === 'string' && value.id && value.version
      ? `${label}: ${formatName(value.id)} ${value.version}` : '';
    return [binding('Saved Ruleset', item.ruleset, rulesetPackageName), binding('Setting', item.campaign_setting)]
      .filter(Boolean).join(' · ');
  }

  function renderCampaignPartyOptions(template, selection = null, fallbackDescription = '') {
    state.campaignPartyOptions = template;
    $('complete-required-characters-btn').hidden = ![
      ...(template?.player_archetypes || []), ...(template?.companions || []),
    ].some((item) => item.campaign_ready === false && item.source_ref);
    $('rift-description').textContent = template?.description || fallbackDescription;
    $('rift-archetype').innerHTML = '<option value="">Choose a Player Character</option>' +
      (template?.player_archetypes || []).map((item) => {
      const profileRequired = item.campaign_ready === false;
      const status = profileRequired
        ? ` — ${escapeHtml(item.unavailable_reason || 'Complete Character File first')}` : '';
      return `<option value="${escapeHtml(item.id)}"${profileRequired ? ' disabled' : ''}>` +
        `${escapeHtml(item.label || item.name)} - ${escapeHtml(item.summary)}${status}` +
        `${reusableCharacterTargetLabel(item) ? ` · ${escapeHtml(reusableCharacterTargetLabel(item))}` : ''}</option>`;
    }).join('');
    $('rift-companions').innerHTML = (template?.companions || []).map((item, index) => {
      const profileRequired = item.campaign_ready === false;
      const status = profileRequired
        ? ` · ${escapeHtml(item.unavailable_reason || 'Complete Character File first')}` : '';
      const deleteButton = item.reusable && item.content_sha256
        ? `<button type="button" class="btn btn-secondary btn-sm" ` +
          `data-delete-reusable-companion="${escapeHtml(item.id)}">Delete Saved Companion</button>`
        : '';
      return `<label class="companion-choice" for="rift-companion-${index}">` +
        `<input id="rift-companion-${index}" type="checkbox" value="${escapeHtml(item.id)}" ` +
        `data-profile-required="${profileRequired ? 'true' : 'false'}"` +
        ` data-reusable="${item.reusable ? 'true' : 'false'}"` +
        `${profileRequired ? ' disabled' : ''}>` +
        `<strong>${escapeHtml(item.name)}</strong>` +
        `<small>${escapeHtml(item.summary)}${status}` +
        `${item.source_profile ? ` · Adapted from ${escapeHtml(item.source_profile.name)}` : ''}` +
        `${reusableCharacterTargetLabel(item) ? `<br><span class="saved-character-target">${escapeHtml(reusableCharacterTargetLabel(item))}</span>` : ''}` +
        `</small>${deleteButton}</label>`;
    }).join('');
    $('rift-companions').querySelectorAll('input[type="checkbox"]').forEach((input) => {
      input.addEventListener('change', () => {
        enforceCompanionMaximum();
        persistSelectedPendingParty();
      });
    });
    $('rift-archetype').value = '';
    if (selection?.archetype_id && (template?.player_archetypes || []).some(
      (item) => item.id === selection.archetype_id && item.campaign_ready !== false
    )) {
      $('rift-archetype').value = selection.archetype_id;
    }
    const companionIds = new Set(
      Array.isArray(selection?.companion_ids) ? selection.companion_ids : []
    );
    $('rift-companions').querySelectorAll('input[type="checkbox"]').forEach((input) => {
      input.checked = companionIds.has(input.value) && input.dataset.profileRequired !== 'true';
    });
    applyStartingPartyPolicy();
    updateReusableLibraryDeleteControls();
    renderSelectedStarterCharacter();
  }

  function renderSelectedStarterCharacter() {
    const panel = $('starter-character-preview');
    if (!panel) return;
    const item = (state.campaignPartyOptions?.player_archetypes || []).find(
      (candidate) => candidate.id === $('rift-archetype').value && candidate.builtin_starter
    );
    const preview = item?.starter_preview;
    panel.hidden = !preview;
    if (!preview) return;
    const character = preview.participant;
    const actor = preview.entity_state;
    const className = character.classes[0].id;
    $('starter-character-heading').textContent =
      `${item.name} · ${className[0].toUpperCase() + className.slice(1)} · Level ${character.level}`;
    $('starter-character-guidance').textContent = item.summary;
    $('starter-character-stats').textContent =
      `HP ${actor.max_hp} · AC ${actor.armor_class} · Speed ${actor.speed} ft`;
    $('starter-character-profile').textContent = preview.authored_profile;
    const label = (value) => String(value).replaceAll('_', ' ');
    const equipment = actor.inventory.map((item) => {
      const quantity = actor.inventory_quantities?.[item] || 1;
      return `${label(item)}${quantity > 1 ? ` ×${quantity}` : ''}`;
    });
    const resources = Object.entries(actor.resource_maxima || {})
      .filter(([, maximum]) => maximum > 0)
      .map(([name, maximum]) => `${label(name)} ${maximum}`);
    $('starter-character-data').textContent = [
      `Ability scores: ${Object.entries(character.abilities).map(([name, score]) => `${label(name)} ${score}`).join(', ')}`,
      `Saving throws: ${character.saving_throw_proficiencies.map(label).join(', ')}`,
      `Skills: ${(character.skill_proficiencies || []).map(label).join(', ')}`,
      `Equipment: ${equipment.join(', ')}`,
      `Spells: ${actor.prepared_spells.map(label).join(', ') || 'None'}`,
      `Resources: ${resources.join(', ')}`,
    ].join('\n\n');
    $('starter-edit-copy').hidden = selectedStartingPartyPolicy().player_character?.mode === 'fixed';
  }

  function initStarterCharacterControls() {
    $('rift-archetype').addEventListener('change', renderSelectedStarterCharacter);
    $('starter-edit-copy')?.addEventListener('click', () => {
      const item = (state.campaignPartyOptions?.player_archetypes || []).find(
        (candidate) => candidate.id === $('rift-archetype').value && candidate.builtin_starter
      );
      if (item) void startCreationSubflow('player_character',
        `Edit a copy of ${item.name}`, null, null, item);
    });
  }

  function selectedRiftPlayerName() {
    const archetypeId = $('rift-archetype').value;
    const selected = (state.campaignPartyOptions?.player_archetypes || []).find(
      (item) => item.id === archetypeId
    );
    return selected?.name || selected?.label || '';
  }

  async function showConstructionPanel(mode = null) {
    const generation = ++state.constructionPanelGeneration;
    const campaignId = state.activeCampaignId;
    const sessionId = state.activeSessionId;
    const stillSelected = () => generation === state.constructionPanelGeneration &&
      campaignId === state.activeCampaignId && sessionId === state.activeSessionId;
    const panel = $('construction-panel');
    if (!state.constructionPanelHome) {
      state.constructionPanelHome = panel.parentElement;
      state.constructionPanelNext = panel.nextSibling;
    }
    const chronology = $('chronology');
    chronology.innerHTML = '';
    chronology.appendChild(panel);
    panel.classList.add('guided-construction');
    // Previous choices must stay unavailable until this Interview's library and answers are ready.
    panel.hidden = true;
    $('player-input').disabled = true;
    $('send-btn').disabled = true;
    $('builder-input-options').hidden = true;
    updateConstructionMode();
    showConstructionStep(0);
    $('construction-library-warnings').hidden = true;
    $('construction-library-warning-items').innerHTML = '';
    if (!state.bridge) return;
    if (state.bridge.campaign_creation_catalog) {
      try {
        const catalog = await state.bridge.campaign_creation_catalog(false) || [];
        if (!stillSelected()) return;
        state.campaignCreationCatalog = catalog;
        renderCharacterProfiles();
        state.reusableCampaignPlans = catalog.filter(
          (item) => item.kind === 'campaign_plan' && item.reusable === true
        );
        const unavailable = catalog.filter((item) => item.kind === 'unavailable_content');
        $('construction-library-warnings').hidden = unavailable.length === 0;
        $('construction-library-warning-items').innerHTML = unavailable.map((item) => {
          const details = (item.validation_errors || []).map((error) =>
            [error.file, error.path, error.message].filter(Boolean).join(' · ')
          ).join('; ');
          return `<li>${escapeHtml(item.title)} (${escapeHtml(String(item.id).slice(-12))}): ` +
            `${escapeHtml(item.summary)}${details ? ` ${escapeHtml(details)}` : ''}</li>`;
        }).join('');
      } catch (e) {
        if (!stillSelected()) return;
        setInlineStatus('Campaign Plan library unavailable', 'construction');
        $('construction-library-warnings').hidden = false;
        $('construction-library-warning-items').textContent = friendlyCommandError(
          'The content library could not be loaded. Reopen this Interview to try again', e
        );
      }
    }
    try {
      const select = $('construction-package');
      const rulesets = state.campaignCreationCatalog.filter(
        (item) => item.kind === 'ruleset' && item.selection_id
      );
      const requestedPlan = state.campaignCreationCatalog.find(
        (item) => item.kind === 'campaign_plan' && item.id === mode
      );
      if (requestedPlan) updateConstructionNameSuggestion(requestedPlan);
      const requestedRuleset = rulesets.find((item) => item.compatible_settings?.some(
        (setting) => setting.ruleset?.id === requestedPlan?.ruleset?.id &&
          setting.id === requestedPlan?.campaign_setting?.id
      ) || exactBindingMatches({
        package_id: item.id,
        version: item.version,
        sha256: item.content_sha256,
      }, requestedPlan?.ruleset));
      const requestedSetting = requestedRuleset?.compatible_settings?.find((item) =>
        (item.ruleset && item.id === requestedPlan?.campaign_setting?.id) || exactBindingMatches({
          package_id: item.id,
          version: item.version,
          sha256: item.content_sha256,
        }, requestedPlan?.campaign_setting)
      );
      select.innerHTML = '<option value="">No Ruleset — narrative play</option>' +
        rulesets.map((item) =>
          `<option value="${escapeHtml(item.selection_id)}">${escapeHtml(rulesetPackageName(item.id, item.title))}</option>`
        ).join('');
      if (requestedRuleset) select.value = requestedRuleset.selection_id;
      updateConstructionCompatibility();
      if (requestedSetting) {
        $('construction-setting').value = requestedSetting.id;
        updateConstructionPlans();
      }
      if (requestedPlan) {
        $('construction-template').value = requestedPlan.id;
        updateConstructionMode();
      }
    } catch (e) {
      setInlineStatus('Package library unavailable', 'construction');
    }
    if (stillSelected() && !state.constructionRestoreInProgress) {
      panel.hidden = false;
      if ([$('session-status-text').textContent, $('construction-status').textContent]
          .includes('Loading campaign Interview…')) {
        setInlineStatus('Campaign Interview ready', 'construction');
      }
    }
  }

  function restoreConstructionAnswer(stepId, content) {
    const value = content && content.interview_value || {};
    state.constructionAnswers[stepId] = {
      visible: String(content && content.text || ''),
      value,
    };
    if (stepId === 'ruleset') {
      const choice = resolveCampaignCreationOptions(
        state.campaignCreationCatalog, value.candidate_id
      ).rulesetChoice;
      $('construction-package').value = choice?.selection_id || value.candidate_id || '';
      updateConstructionCompatibility();
    }
    if (stepId === 'setting') {
      $('construction-setting').value = value.setting_id || '';
      updateConstructionPlans();
    }
    if (stepId === 'plan' && value.plan_id) {
      $('construction-template').value = value.plan_id;
      updateConstructionMode();
    }
    if (stepId.endsWith('_contribution')) {
      Object.entries(value.answers || {}).forEach(([questionId, answer]) => {
        const input = document.querySelector(
          `[data-contribution-step-id="${stepId}"]` +
          `[data-contribution-question-id="${questionId}"]`
        );
        if (input) input.value = String(answer);
      });
      updateContributionConditions(stepId);
    }
    if (stepId === 'name') {
      state.constructionNameSuggested = false;
      $('construction-name').value = value.display_name || '';
    }
    if (stepId === 'participants') {
      if (value.archetype_id) $('rift-archetype').value = value.archetype_id;
      const selected = new Set(Array.isArray(value.companion_ids) ? value.companion_ids : []);
      $('rift-companions').querySelectorAll('input[type="checkbox"]').forEach((input) => {
        input.checked = selected.has(input.value);
      });
      applyStartingPartyPolicy();
    }
    if (stepId === 'boundaries_preferences') {
      $('construction-boundaries').value = value.boundaries || '';
      $('construction-preferences').value = value.preferences || '';
    }
    if (stepId === 'specific_requests') {
      $('construction-no-requests').checked = Boolean(value.no_additional_requests);
      $('construction-premise').value = value.requests || '';
      $('construction-premise').disabled = Boolean(value.no_additional_requests);
    }
  }

  function latestCampaignInterviewState(messages) {
    const interviewStates = messages.filter(
      (message) => message.kind === 'evidence' &&
        message.content && message.content.kind === 'campaign_interview_state'
    );
    const latest = interviewStates.reduce((selected, candidate) => {
      if (!selected) return candidate;
      const selectedRevision = Number(selected.content.construction_revision || 0);
      const candidateRevision = Number(candidate.content.construction_revision || 0);
      if (candidateRevision !== selectedRevision) {
        return candidateRevision > selectedRevision ? candidate : selected;
      }
      return Number(candidate.sequence || 0) > Number(selected.sequence || 0)
        ? candidate
        : selected;
    }, null);
    return latest ? latest.content : null;
  }

  async function resumeGuidedCampaignDraft(campaignId, sessionId) {
    if (!state.bridge || !state.bridge.session_context || !sessionId) return;
    setInlineStatus('Loading campaign Interview…', 'construction');
    const stillSelected = () => state.view === 'session' && state.activeCampaignId === campaignId &&
      state.activeSessionId === sessionId;
    const context = await state.bridge.session_context(sessionId);
    if (!stillSelected()) return;
    const messages = context && Array.isArray(context.messages) ? context.messages : [];
    const interviewState = latestCampaignInterviewState(messages);
    if (!interviewState) return;
    state.constructionNameSuggested = true;
    state.constructionDraftId = campaignId;
    state.constructionRevision = Number(interviewState.construction_revision || 0);
    if (interviewState.active_subflow &&
        interviewState.active_subflow.child_session_id !== sessionId) {
      await refreshCampaignIndex();
      if (!stillSelected()) return;
      await openCampaign(campaignId, interviewState.active_subflow.child_session_id);
      return;
    }
    const byId = new Map(messages.map((message) => [message.message_id, message]));
    state.constructionAnswers = {};
    state.campaignPartyRepair = null;
    const restoration = {};
    state.constructionRestoreInProgress = restoration;
    try {
      await showConstructionPanel();
      if (!stillSelected()) return;
      // The shared form must start empty before restoring this Interview's own saved answers.
      $('construction-name').value = '';
      $('construction-boundaries').value = '';
      $('construction-preferences').value = '';
      $('construction-no-requests').checked = true;
      $('construction-premise').value = '';
      $('construction-premise').disabled = true;
      state.hasDerivedCampaignPlan = Array.isArray(interviewState.subflows) &&
        interviewState.subflows.some((subflow) => subflow && subflow.used &&
          ['plan', 'campaign_customization'].includes(subflow.purpose));
      for (const stepId of constructionStepIds.filter((id) => id.endsWith('_contribution'))) {
        if ((interviewState.answers || {})[stepId] || interviewState.current_step === stepId) {
          await loadContribution(stepId);
          if (!stillSelected()) return;
        }
      }
      // Upstream answers rebuild downstream choices; saved JSON key order is not step order.
      constructionStepIds.forEach((stepId) => {
        const answer = byId.get((interviewState.answers || {})[stepId]);
        if (answer && answer.kind === 'user') restoreConstructionAnswer(stepId, answer.content || {});
      });
      // A refreshed library is not an answer to an unfinished Setting question.
      if (interviewState.current_step === 'setting' && !state.constructionAnswers.setting &&
          selectedCandidateSettingBindings().length) {
        const setting = $('construction-setting');
        setting.innerHTML = '<option value="">Choose a Campaign Setting</option>' + setting.innerHTML;
        setting.value = '';
      }
    } finally {
      if (state.constructionRestoreInProgress === restoration) {
        state.constructionRestoreInProgress = false;
      }
    }
    if (!stillSelected()) return;
    const participantAnswer = byId.get((interviewState.answers || {}).participants);
    const participantValue = participantAnswer?.kind === 'user'
      ? participantAnswer.content?.interview_value || null
      : null;
    const pendingParty = participantValue ? null : loadPendingPartySelection(
      localStorage, campaignId, sessionId, selectedPartySourceIdentity(),
    );
    const pendingRecord = participantValue ? null :
      pendingPartySelections(localStorage)[pendingPartyStorageId(campaignId, sessionId)];
    const savedTarget = participantValue?.target_identity || pendingRecord?.source ||
      state.constructionAnswers.plan?.value?.target_identity || null;
    await refreshCampaignPartyOptions({
      savedTarget,
      preserveSelection: participantValue ? {
        archetype_id: participantValue.archetype_id || '',
        companion_ids: Array.isArray(participantValue.companion_ids)
          ? participantValue.companion_ids : [],
      } : pendingParty,
    });
    if (!stillSelected()) return;
    showConstructionStepId(interviewState.current_step);
    $('construction-panel').hidden = false;
    setInlineStatus('Campaign Draft resumed', 'construction');
  }

  function hideConstructionPanel(returnHomeWhenIdle = true) {
    const panel = $('construction-panel');
    panel.hidden = true;
    panel.classList.remove('guided-construction');
    if (state.constructionPanelHome) {
      state.constructionPanelHome.insertBefore(panel, state.constructionPanelNext);
    }
    state.constructionStep = 0;
    if (returnHomeWhenIdle && !state.activeCampaignId && !state.activeSessionId) showHome();
  }

  async function startBuilderChat(options = {}) {
    if (!state.bridge || !state.bridge.create_builder_chat) return;
    const selected = defaultModelChoice();
    if (!selected) {
      // Explain where the user is sent; the open campaign's chat status is not about Builder.
      $('models-action-status').textContent = 'Configure a provider before starting Builder';
      // Narrow Settings scrolls as one column; opening Models keeps this reason on screen
      // without moving focus from Close.
      openSettings('models');
      return;
    }
    const nonce = Date.now();
    setInlineStatus('Starting Builder...');
    try {
      const chat = await state.bridge.create_builder_chat({
        operation_id: `builder-chat-${nonce}`,
        display_name: options.displayName || 'New chat',
        provider_id: null,
        model_id: null,
      });
      await refreshBuilderChats();
      await openBuilderChat(chat.session.session_id);
      if (options.initialPrompt) {
        $('player-input').value = options.initialPrompt;
        saveSelectedSessionDraft();
      }
      setInlineStatus('');
      $('player-input').focus();
    } catch (e) {
      setInlineStatus('Builder chat could not start');
    }
  }

  async function openReadyCampaign(result) {
    let activity = null;
    const previousSelection = [state.view, state.activeCampaignId, state.activeSessionId];
    const atPreviousSelection = () => previousSelection[0] === state.view &&
      previousSelection[1] === state.activeCampaignId && previousSelection[2] === state.activeSessionId;
    const atReadySelection = () => state.view === 'session' &&
      state.activeCampaignId === result.campaign_id && state.activeSessionId === result.dm_session_id;
    try {
      await refreshCampaignIndex();
      if (atPreviousSelection()) await openCampaign(result.campaign_id, result.dm_session_id);
      if (atReadySelection()) {
        setInlineStatus('Campaign ready. The Game Master is preparing the opening.');
        controllers.tutorials?.notify('ready-started', result.dm_session_id);
      }
      if (!state.bridge.start_dm_session) return;
      activity = beginSessionActivity(ensureSessionActivity({
        sessionId: result.dm_session_id, sessionRole: 'dm', campaignId: result.campaign_id,
      }), result.dm_attempt_id);
      selectedStatus(activity, 'Campaign ready. Game Master is opening the adventure.');
      refreshActivityControls(activity);
      renderActivityIndexes();
      startProjectionPolling(activity);
      const opening = state.bridge.start_dm_session(
        result.campaign_id, result.dm_session_id, result.dm_turn_id,
      );
      startStreamHeartbeat(activity, true);
      const opened = await opening;
      if (opened?.interruption) throw new Error('The opening response was interrupted.');
      finishSessionActivity(activity, 'completed', 'Completed');
      if (selectedActivityMatches(activity)) await refreshSelectedCampaign();
    } catch (error) {
      if (activity) finishSessionActivity(activity, 'interrupted', 'Opening interrupted');
      if (activity && selectedActivityMatches(activity)) {
        try {
          await renderPlayerProjection(activity.campaignId, activity.sessionId, { loadPanels: false });
        } catch (_) { /* The saved opening failure still reports if history is unavailable. */ }
      }
      if (activity ? selectedActivityMatches(activity) : atPreviousSelection()) {
        setInlineStatus(friendlyCommandError(
          'Your prepared campaign is saved. The opening was interrupted; reopen it to continue', error,
        ));
      }
    } finally {
      if (activity) {
        stopStreamHeartbeat(activity);
        stopProjectionPolling(activity);
        refreshActivityControls(activity);
      }
    }
  }

  // Ready-party retries retain their draft identity/model; New Campaign creates a fresh interview.
  async function startCampaignBuilder(draftRequest = null) {
    if (!state.bridge || !state.bridge.create_guided_campaign_draft) return;
    hideConstructionPanel(false);
    const selected = draftRequest || defaultModelChoice();
    const operationId = draftRequest?.operation_id || `guided-draft-${crypto.randomUUID()}`;
    setInlineStatus('Creating campaign Draft…');
    try {
      const draft = await state.bridge.create_guided_campaign_draft({
        operation_id: operationId,
        display_name: 'New campaign interview',
        provider_id: selected ? selected.provider_id : 'unconfigured.local',
        model_id: selected ? selected.model_id : 'unconfigured.model',
      });
      state.constructionDraftId = draft.campaign_id;
      state.constructionRevision = draft.construction_revision;
      state.constructionAnswers = {};
      state.constructionContributions = {};
      state.constructionNameSuggested = true;
      state.hasDerivedCampaignPlan = false;
      await refreshCampaignIndex();
      await openCampaign(draft.campaign_id, draft.builder_session_id);
      $('session-title').textContent = 'New campaign interview';
      setInlineStatus('Choose a Ruleset to start your campaign.', 'construction');
      return draft;
    } catch (e) {
      const message = friendlyCommandError(
        'Campaign Draft could not be created',
        e,
      );
      setInlineStatus(message);
    }
  }

  async function beginConstruction() {
    if (!state.bridge) return;
    const selected = selectedModelChoice();
    if (!selected) {
      setInlineStatus('No configured models', 'construction');
      return;
    }
    const displayName = $('construction-name').value.trim();
    if (!displayName) {
      setInlineStatus('Campaign name required', 'construction');
      return;
    }
    const hasRuleset = Boolean($('construction-package').value);
    const partyProblem = hasRuleset ? campaignPartySelectionProblem() : null;
    if (partyProblem) {
      setInlineStatus(partyProblem, 'construction');
      return;
    }
    if (state.campaignConfirmationPending) return;
    // The Game Master's opening follows this confirmation, so its settings are chosen
    // first. Cancelling here leaves the Interview exactly as it was.
    const gameMasterStart = await chooseChatStart({
      role: 'dm', title: 'Start Game Master', action: 'Begin adventure', model: selected,
    });
    if (!gameMasterStart) {
      setInlineStatus('Not started. Nothing was sent to the model.', 'construction');
      return;
    }
    if (state.campaignConfirmationPending) return;
    state.campaignConfirmationPending = true;
    const confirmationControls = [
      $('begin-construction-btn'),
      $('cancel-construction-btn'),
      $('construction-next-btn'),
      $('construction-back-btn'),
    ].filter(Boolean);
    const confirmationControlStates = confirmationControls.map((control) => control.disabled);
    confirmationControls.forEach((control) => { control.disabled = true; });
    const nonce = Date.now();
    const boundaries = $('construction-boundaries').value.trim();
    const preferences = $('construction-preferences').value.trim();
    const specificRequests = $('construction-no-requests').checked
      ? ''
      : $('construction-premise').value.trim();
    const customizationParts = [];
    if (boundaries) customizationParts.push(`Hard boundaries: ${boundaries}`);
    if (preferences) customizationParts.push(`Preferences: ${preferences}`);
    if (specificRequests) customizationParts.push(`Specific requests: ${specificRequests}`);
    const premise = customizationParts.join('\n');
    const playerCharacterId = hasRuleset ? $('rift-archetype').value || null : null;
    const companionIds = hasRuleset ? [...$('rift-companions').querySelectorAll(
      'input[type="checkbox"]:checked'
    )].map((input) => input.value) : [];
    const constructionIntent = {
      boundaries,
      preferences,
      specific_requests: specificRequests,
      contributions: hasRuleset ? Object.fromEntries(
        Object.entries(state.constructionAnswers)
          .filter(([stepId]) => stepId.endsWith('_contribution'))
          .map(([stepId, captured]) => [stepId, captured.value])
      ) : {},
    };
    setInlineStatus('Confirming campaign…', 'construction');
    try {
      let begun;
      if (hasRuleset && usesBundledCampaignSetup() && !playerCharacterId) {
        setInlineStatus('Player Character setup is required', 'construction');
        return;
      }
      if (!state.bridge.start_guided_campaign) return;
      begun = await state.bridge.start_guided_campaign({
        operation_id: `start-guided-${nonce}`,
        campaign_id: state.constructionDraftId,
        builder_session_id: state.activeSessionId,
        display_name: displayName,
        candidate_id: $('construction-package').value || null,
        premise,
        setting_id: hasRuleset ? $('construction-setting').value || null : null,
        plan_id: hasRuleset ? selectedCampaignPlan()?.id || null : null,
        player_character_id: playerCharacterId,
        companion_ids: companionIds,
        construction_intent: constructionIntent,
      });
      hideConstructionPanel();
      await refreshCampaignIndex();
      await openCampaign(begun.campaign_id, begun.builder_session_id || null);
      setInlineStatus('Guided campaign construction started · Builder active', 'construction');
      await finalizeSelectedConstruction(gameMasterStart);
    } catch (e) {
      setInlineStatus(friendlyCommandError(
        'Construction could not start',
        e,
      ), 'construction');
    } finally {
      state.campaignConfirmationPending = false;
      confirmationControls.forEach((control, index) => {
        control.disabled = confirmationControlStates[index];
      });
      updateCampaignPartyActionAvailability();
    }
  }

  // `chosenStart` is the Game Master start already chosen for this handoff, if any.
  async function finalizeSelectedConstruction(chosenStart = null) {
    if (!state.activeCampaignId || !state.bridge ||
        !state.bridge.finalize_campaign_construction) return;
    const openingCampaignId = state.activeCampaignId;
    const interviewSessionId = state.activeSessionId;
    let openingActivity = null;
    const stillInInterview = () => state.activeCampaignId === openingCampaignId &&
      state.activeSessionId === interviewSessionId;
    let selected = selectedModelChoice();
    if (!selected) {
      setInlineStatus('No configured DM model', 'construction');
      return;
    }
    if (state.campaignHandoffPending) return;
    state.campaignHandoffPending = true;
    const handoffControls = [$('finalize-construction-btn')].filter(Boolean);
    const handoffControlStates = handoffControls.map((control) => control.disabled);
    handoffControls.forEach((control) => { control.disabled = true; });
    try {
    // Settle the Game Master's model, effort and speed before anything is committed.
    let start = chosenStart;
    if (!start) {
      start = await chooseChatStart({
        role: 'dm', title: 'Start Game Master', action: 'Begin adventure', model: selected,
      });
      if (!start) {
        if (stillInInterview()) setInlineStatus('Not started. Nothing was sent to the model.', 'construction');
        return;
      }
    }
    if (start?.provider_id) {
      selected = state.modelChoices.find((choice) => choice.provider_id === start.provider_id &&
        choice.model_id === start.model_id) || { provider_id: start.provider_id, model_id: start.model_id };
    }
    // The owner records a capability decision for the Game Master's model. Players are not asked
    // about model ratings (#258): when the owner needs an explicit go-ahead for a model it has not
    // rated for these rules, or rates lower, the handoff gives it.
    if (!state.bridge.model_guidance) return;
    let modelGuidanceOverride = false;
    try {
      const guidance = await state.bridge.model_guidance(openingCampaignId, selected.model_id, false);
      if (!stillInInterview()) return;
      modelGuidanceOverride = guidance.warning_required === true;
    } catch (e) {
      setInlineStatus(friendlyCommandError('The Game Master could not start', e), 'construction');
      return;
    }
    setInlineStatus('Admitting plan and handing off…', 'construction');
    let handoffCommitted = false;
    try {
      const result = await state.bridge.finalize_campaign_construction(
        openingCampaignId,
        selected.provider_id,
        selected.model_id,
        modelGuidanceOverride,
        start
      );
      handoffCommitted = true;
      // The Ready panel is rendered inside chronology. Restore it before polling can
      // clear chronology so later campaign refreshes never address a detached node.
      if (stillInInterview()) {
        hideConstructionPanel(false);
        saveSelectedSessionDraft();
        state.activeSessionId = result.handoff.dm_session_id;
        state.activeSessionRole = 'dm';
        restoreSelectedSessionDraft();
      }
      if (state.bridge.start_dm_session) {
        const openingSessionId = result.handoff.dm_session_id;
        const openingAttemptId = result.dm_attempt_id;
        if (!openingAttemptId) throw new Error('Campaign opening attempt is unavailable');
        openingActivity = beginSessionActivity(ensureSessionActivity({
          sessionId: openingSessionId, sessionRole: 'dm', campaignId: openingCampaignId,
        }), openingAttemptId);
        selectedStatus(openingActivity, 'Game Master is opening the campaign…');
        refreshActivityControls(openingActivity);
        renderActivityIndexes();
        startProjectionPolling(openingActivity);
        try {
          const opening = state.bridge.start_dm_session(
            openingCampaignId,
            openingSessionId,
            result.dm_turn_id,
          );
          startStreamHeartbeat(openingActivity, true);
          await opening;
          finishSessionActivity(openingActivity, 'completed', 'Completed');
        } catch (e) {
          finishSessionActivity(openingActivity, 'interrupted', 'Generation was interrupted');
          throw e;
        } finally {
          stopStreamHeartbeat(openingActivity);
          stopProjectionPolling(openingActivity);
          refreshActivityControls(openingActivity);
        }
      }
      await refreshCampaignIndex();
      if (selectedActivityMatches(openingActivity)) await refreshSelectedCampaign();
      selectedStatus(openingActivity,
        `Plan ${result.plan.plan_revision} admitted · DM started · Builder remains available · revision ` +
        result.handoff.resulting_campaign_revision);
    } catch (e) {
      // Before handoff, the Ready panel is still the player's durable recovery surface. Re-rendering
      // the session here resets the visible interview cursor even though preflight correctly left the
      // Draft untouched. Only refresh after a committed handoff, where the DM projection owns recovery.
      if (handoffCommitted && selectedActivityMatches(openingActivity)) {
        try { await refreshSelectedCampaign(); } catch (refreshError) { /* preserve start failure */ }
      }
      if (stillInInterview() || selectedActivityMatches(openingActivity)) {
        setInlineStatus(friendlyCommandError(
          handoffCommitted ? 'Opening narration was interrupted' : 'Game Master could not start',
          e,
        ), 'construction');
      }
    }
    } finally {
      state.campaignHandoffPending = false;
      handoffControls.forEach((control, index) => {
        if (stillInInterview()) control.disabled = handoffControlStates[index];
      });
    }
  }

  function selectedIndexEntry() {
    return state.campaigns.find((entry) => entry.campaign_id === state.activeCampaignId) || null;
  }

  function selectedSessionEntry(entry = selectedIndexEntry()) {
    if (!entry || !Array.isArray(entry.sessions)) return null;
    return entry.sessions.find((session) => session.session_id === state.activeSessionId) || null;
  }

  // Return the selected session regardless of whether it belongs to a campaign or Builder home.
  function activeSessionEntry() {
    const campaignSession = selectedSessionEntry();
    if (campaignSession) return campaignSession;
    const chat = state.builderChats.find(
      (entry) => entry.session && entry.session.session_id === state.activeSessionId
    );
    return chat ? chat.session : null;
  }

  // Keep input admission derived from the authoritative session and turn lifecycle.
  function refreshSessionInputAdmission() {
    const session = activeSessionEntry();
    const configured = Boolean(
      state.bridge && state.bridge.submit_session_input && state.activeSessionId &&
      session && session.status === 'active' && session.provider_id &&
      session.provider_id !== 'preview.synthetic' && session.model_id
    );
    const activity = selectedActivity();
    const unresolvedDmTurn = state.activeSessionRole === 'dm' &&
      (activityIsWorking(activity) || Boolean(activity && activity.retryBasis && !activity.retryBasis.can_redirect));
    const canSubmit = configured && !unresolvedDmTurn && !campaignDisplayPending() &&
      !state.deletingBuilderChats.has(state.activeSessionId) && !state.archivingItems.has(state.activeSessionId);
    if ($('compact-context-btn')) $('compact-context-btn').disabled = !configured ||
      activityIsWorking(activity) || (state.activeSessionRole === 'builder' &&
        state.activeCampaignId && state.constructionDraftId === state.activeCampaignId &&
        !state.activeCreationSubflow);
    $('campaign-sequel-btn').disabled = !configured || activityIsWorking(activity) || Boolean(activity?.retryBasis);
    $('player-input').disabled = !canSubmit;
    $('player-input').setAttribute('aria-label', state.activeSessionRole === 'dm'
      ? 'In-character message or action' : 'Message to Builder');
    $('ooc-input').disabled = !canSubmit || state.activeSessionRole !== 'dm';
    $('ooc-note').hidden = state.activeSessionRole !== 'dm';
    $('send-btn').disabled = !canSubmit;
    $('stop-btn').disabled = !activityIsWorking(activity) || Boolean(activity.stopRequestedAttemptId);
    $('stop-btn').hidden = !activityIsWorking(activity);
    $('send-btn').hidden = activityIsWorking(activity);
    $('composer-steering-hint').hidden = !canSubmit || !activityIsWorking(activity) ||
      state.activeSessionRole !== 'builder';
    $('ooc-note').classList.toggle('has-note', Boolean($('ooc-input').value.trim()));
    controllers.tutorials?.refresh();
    currentDictation()?.sync();
    return canSubmit;
  }

  function failureCategoryCopy(category) {
    const messages = {
      provider_empty_completion: 'The provider returned an empty completion. Retry this exact turn.',
      provider_unavailable: 'The provider was unavailable. Retry this exact turn when it is ready.',
      transient: 'The provider failed temporarily. Retry this exact turn.',
      rate_limit: 'The provider rate limit interrupted this turn. Retry it later.',
      auth_failure: 'The provider rejected its credentials. Fix the model connection, then retry.',
      context_overflow: 'The model context was too large for this turn.',
      invalid_request: 'The provider rejected this model request.',
      user_cancelled: 'This turn was stopped.',
      local_adapter_error: 'The local model adapter interrupted this turn.',
    };
    return messages[category] || 'This turn was interrupted.';
  }

  async function refreshSelectedCampaign() {
    if (window.__sylviaPanelContext) return gamePanels().request('refresh', {});
    const campaignId = state.activeCampaignId;
    const sessionId = state.activeSessionId;
    await refreshCampaignIndex();
    if (state.activeCampaignId === campaignId && state.activeSessionId === sessionId &&
        campaignId && state.campaigns.some((entry) => entry.campaign_id === campaignId)) {
      await openCampaign(campaignId, sessionId);
    }
  }

  async function renameSelectedCampaign() {
    if (!state.activeSnapshot || !state.bridge || !state.bridge.rename_campaign) return;
    const displayName = await askInApp({ title: 'Rename',
      field: { label: 'Campaign name', value: state.activeSnapshot.display_name || '' }, confirmLabel: 'Rename' });
    if (displayName == null || !displayName.trim()) return;
    try {
      await state.bridge.rename_campaign(
        `rename-${Date.now()}`,
        state.activeCampaignId,
        displayName.trim(),
        state.activeSnapshot.revision
      );
      await refreshSelectedCampaign();
      setInlineStatus('Campaign renamed', 'campaign-management');
    } catch (e) {
      setInlineStatus('Rename rejected', 'campaign-management');
    }
  }

  async function stopSelectedSession() {
    const entry = selectedIndexEntry();
    if (!entry || !state.activeSessionId || !state.bridge || !state.bridge.stop_agent_session) return;
    const sessionId = state.activeSessionId;
    const activity = selectedActivity();
    try {
      if (activityIsWorking(activity)) await stop();
      await state.bridge.stop_agent_session(sessionId);
      if (state.activeSessionId === sessionId) await refreshSelectedCampaign();
      selectedStatus(activity, 'DM stopped · Builder remains available', 'campaign-management');
    } catch (e) {
      selectedStatus(activity, 'Stop Session rejected', 'campaign-management');
    }
  }

  async function resumeSelectedSession() {
    const entry = selectedIndexEntry();
    if (!entry || !state.activeSessionId || !state.bridge || !state.bridge.resume_agent_session) return;
    try {
      await state.bridge.resume_agent_session(state.activeSessionId);
      await refreshSelectedCampaign();
      setInlineStatus('Session resumed', 'campaign-management');
    } catch (e) {
      setInlineStatus('Resume Session rejected', 'campaign-management');
    }
  }

  async function archiveSelectedCampaign() {
    const entry = selectedIndexEntry();
    if (!entry || !state.activeSnapshot || !state.bridge || !state.bridge.archive_campaign) return;
    if (entry.turn_status === 'open') {
      setInlineStatus('Complete current work before Archive', 'campaign-management');
      return;
    }
    try {
      await state.bridge.archive_campaign(
        `archive-${Date.now()}`,
        entry.campaign_id,
        state.activeSnapshot.revision,
        state.activeSessionId
      );
      await refreshSelectedCampaign();
      setInlineStatus('Campaign archived', 'campaign-management');
    } catch (e) {
      setInlineStatus('Archive rejected', 'campaign-management');
    }
  }

  async function restoreSelectedCampaign() {
    const entry = selectedIndexEntry();
    if (!entry || !state.activeSnapshot || !state.bridge) return;
    const lifecycle = (state.activeSnapshot.lifecycle && state.activeSnapshot.lifecycle.value) ||
      state.activeSnapshot.lifecycle;
    try {
      if (lifecycle === 'archived') {
        await state.bridge.restore_archived_campaign(
          `restore-${Date.now()}`,
          entry.campaign_id,
          state.activeSnapshot.revision,
          state.activeSessionId
        );
      } else {
        await state.bridge.restore_trashed_campaign(
          `restore-${Date.now()}`,
          entry.campaign_id,
          state.activeSnapshot.revision
        );
      }
      await refreshSelectedCampaign();
      setInlineStatus('Campaign restored', 'campaign-management');
    } catch (e) {
      setInlineStatus('Restore rejected', 'campaign-management');
    }
  }

  async function trashSelectedCampaign() {
    if (!state.activeSnapshot || !state.bridge || !state.bridge.trash_campaign) return;
    try {
      await state.bridge.trash_campaign(
        `trash-${Date.now()}`,
        state.activeCampaignId,
        state.activeSnapshot.revision,
        state.activeSessionId
      );
      await refreshSelectedCampaign();
      setInlineStatus('Campaign moved to Trash', 'campaign-management');
    } catch (e) {
      setInlineStatus('Trash rejected', 'campaign-management');
    }
  }

  async function purgeSelectedCampaign() {
    if (!state.activeSnapshot || !state.bridge || !state.bridge.purge_campaign) return;
    const phrase = `permanently purge ${state.activeCampaignId}`;
    const confirmation = await askInApp({ title: 'Delete permanently', message: 'Type exactly:',
      field: { match: phrase }, confirmLabel: 'Delete permanently', danger: true });
    if (confirmation !== phrase) {
      setInlineStatus('Permanent deletion cancelled', 'campaign-deletion');
      return;
    }
    try {
      await state.bridge.purge_campaign(
        `purge-${Date.now()}`,
        state.activeCampaignId,
        state.activeSnapshot.revision,
        confirmation
      );
      state.activeCampaignId = null;
      state.activeSessionId = null;
      state.activeSessionRole = null;
      state.activeSnapshot = null;
      updateModelSwitchButtons();
      await refreshCampaignIndex();
      updateLifecycleControls(null, null);
      clearCampaignFrame();
      $('chronology').innerHTML = '<div class="empty-state"><div class="empty-icon">◆</div><div>Campaign permanently deleted.</div></div>';
      setInlineStatus('Campaign permanently deleted', 'campaign-deletion');
    } catch (e) {
      setInlineStatus('Permanent deletion could not be completed', 'campaign-deletion');
    }
  }

  // ---- Start a no-rules campaign through the standard Builder construction path ----
  async function createNoRulesCampaign() {
    const draft = await startCampaignBuilder();
    if (!draft || state.activeCampaignId !== draft.campaign_id ||
        state.activeSessionId !== draft.builder_session_id) return;
    $('construction-package').value = '';
    updateConstructionCompatibility();
    state.constructionNameSuggested = true;
    $('construction-name').value =
      'No-Rules Campaign ' + new Date().toLocaleTimeString();
    showConstructionStepId('ruleset');
    setInlineStatus('Campaign Draft · narrative play', 'construction');
  }

  // Keep archive results visible in the Settings panel where the operation began.
  function setCampaignDataStatus(message) {
    $('campaign-data-status').textContent = message;

  }

  function sequelSelectionIsCurrent(dialog = state.sequelDialog) {
    return dialog && state.sequelDialog === dialog && state.view === 'session' &&
      state.activeCampaignId === dialog.campaign_id && state.activeSessionId === dialog.session_id;
  }

  function refreshSequelConfirmation() {
    const dialog = state.sequelDialog;
    $('campaign-sequel-append').disabled = !dialog?.preview || dialog.busy ||
      (!dialog.request && (!$('campaign-sequel-reviewed').checked ||
        !$('campaign-sequel-connection').value.trim()));
  }

  function resetSequelReview() {
    if (state.sequelDialog) state.sequelDialog.preview = null;
    $('campaign-sequel-review').hidden = true;
    $('campaign-sequel-confirmation').hidden = true;
    $('campaign-sequel-reviewed').checked = false;
    refreshSequelConfirmation();
  }

  async function openCampaignSequel() {
    if (selectedSessionIsWorking() || selectedActivity()?.retryBasis || state.activeSessionRole !== 'dm') return;
    const dialog = { campaign_id: state.activeCampaignId, session_id: state.activeSessionId,
      operation_id: `append-adventure-${crypto.randomUUID()}`, preview: null, request: null,
      busy: false, context: null };
    state.sequelDialog = dialog;
    resetSequelReview();
    $('campaign-sequel-connection').value = '';
    for (const id of ['campaign-sequel-source', 'campaign-sequel-connection', 'campaign-sequel-reviewed'])
      $(id).disabled = false;
    $('campaign-sequel-append').textContent = 'Append adventure';
    $('campaign-sequel-status').textContent = 'Loading your adventure library…';
    $('campaign-sequel-dialog').showModal();
    try {
      const [catalog, context] = await Promise.all([
        state.bridge.campaign_creation_catalog(),
        state.bridge.campaign_sequel_context({ campaign_id: dialog.campaign_id,
          session_id: dialog.session_id }),
      ]);
      if (!sequelSelectionIsCurrent(dialog)) return;
      dialog.context = context;
      $('campaign-sequel-source').innerHTML = '<option value="">Choose an adventure…</option>' +
        catalog.filter(item => item.kind === 'campaign_plan').map(item =>
          `<option value="${escapeHtml(item.id)}">${escapeHtml(item.title)}</option>`).join('');
      $('campaign-sequel-status').textContent =
        'Choose an adventure to check its exact world and rules. You can also author a compatible next adventure in Builder.';
    } catch (error) {
      if (sequelSelectionIsCurrent(dialog)) $('campaign-sequel-status').textContent =
        friendlyCommandError('Adventure library could not load', error);
    }
  }

  async function previewCampaignSequel() {
    const dialog = state.sequelDialog;
    const sourceId = $('campaign-sequel-source').value;
    if (!sequelSelectionIsCurrent(dialog) || !sourceId || dialog.busy || dialog.request) return;
    resetSequelReview();
    dialog.busy = true;
    $('campaign-sequel-status').textContent = 'Checking this adventure against the campaign…';
    try {
      const preview = await state.bridge.preview_campaign_sequel({ campaign_id: dialog.campaign_id,
        session_id: dialog.session_id, source_id: sourceId });
      if (!sequelSelectionIsCurrent(dialog) || sourceId !== $('campaign-sequel-source').value) return;
      dialog.preview = preview;
      const initial = preview.source_initial_state || {};
      const facts = (initial.facts || []).map(item => typeof item === 'string' ? item : item.fact);
      $('campaign-sequel-review').innerHTML =
        `<h3>${escapeHtml(preview.title)}</h3><p>${escapeHtml(preview.summary)}</p>` +
        `<p>${escapeHtml(preview.warning)}</p>` +
        `<p><strong>Retained characters:</strong> ${preview.participants.map(item => escapeHtml(item.name)).join(', ') || 'Current campaign party'}</p>` +
        (preview.ending.choice === 'finish' && preview.ending.has_after_story
          ? '<p><strong>This campaign already chose its after-story.</strong> Review the saved future in history. The next adventure must follow those events.</p>' : '') +
        '<h4>New sequence</h4><ol>' + preview.acts.map(item =>
          `<li>Act ${item.number}: ${escapeHtml(item.title)}</li>`).join('') + '</ol>' +
        '<details><summary>Retained story for review</summary>' +
        '<p>This excerpt includes up to 64 recent history entries and current facts. The complete saved history remains authoritative.</p>' +
        `<pre>${escapeHtml(JSON.stringify({ scene: preview.current_scene,
          facts: preview.retained_facts, recent_history: dialog.context?.recent_history }, null, 2))}</pre></details>` +
        '<details><summary>Review preparation and setup assumptions (contains story spoilers)</summary>' +
        '<p>Authored starting facts are shown for compatibility review. They are not applied to the campaign.</p>' +
        (facts.length ? '<ul>' + facts.map(item => `<li>${escapeHtml(item)}</li>`).join('') + '</ul>' : '') +
        `<pre>${escapeHtml(preview.source_markdown)}</pre>` +
        '<details><summary>Exact authored setup</summary>' +
        `<pre>${escapeHtml(JSON.stringify({ initial_state: initial,
          starting_location: preview.source_plan?.starting_location,
          starting_party: preview.source_plan?.starting_party }, null, 2))}</pre></details></details>` +
        '<details><summary>Review separate story identities</summary>' +
        '<p>These mappings keep new progress separate from earlier acts and objectives. World identities are retained.</p>' +
        '<table><thead><tr><th>Authored reference</th><th>Campaign reference</th></tr></thead><tbody>' +
        Object.entries(preview.identity_mapping).map(([from, to]) =>
          `<tr><td>${escapeHtml(from)}</td><td>${escapeHtml(to)}</td></tr>`).join('') +
        '</tbody></table></details>' +
        `<details><summary>Exact source</summary><pre>${escapeHtml(JSON.stringify({
          id: preview.basis.source_id, sha256: preview.basis.source_sha256,
          bindings: preview.source_bindings }, null, 2))}</pre></details>`;
      $('campaign-sequel-review').hidden = false;
      $('campaign-sequel-confirmation').hidden = false;
      $('campaign-sequel-status').textContent =
        'Review the adventure against your history. Resolve incompatible assumptions in Builder before appending.';
    } catch (error) {
      if (sequelSelectionIsCurrent(dialog)) $('campaign-sequel-status').textContent =
        friendlyCommandError('This adventure cannot be appended', error);
    } finally {
      dialog.busy = false;
      if (sequelSelectionIsCurrent(dialog)) refreshSequelConfirmation();
    }
  }

  async function appendCampaignSequel() {
    const dialog = state.sequelDialog;
    if (!sequelSelectionIsCurrent(dialog) || !dialog.preview || dialog.busy ||
        $('campaign-sequel-append').disabled) return;
    if (!dialog.request) dialog.request = {
      campaign_id: dialog.campaign_id, session_id: dialog.session_id,
      operation_id: dialog.operation_id, source_id: dialog.preview.basis.source_id,
      expected_revision: dialog.preview.basis.expected_revision,
      preview_sha256: dialog.preview.preview_sha256,
      review: { connection: $('campaign-sequel-connection').value.trim(), timeline: 'after', reviewed: true },
    };
    dialog.busy = true;
    for (const id of ['campaign-sequel-source', 'campaign-sequel-connection', 'campaign-sequel-reviewed'])
      $(id).disabled = true;
    refreshSequelConfirmation();
    $('campaign-sequel-status').textContent = 'Appending the reviewed adventure…';
    try {
      await state.bridge.append_campaign_sequel(dialog.request);
      if (!sequelSelectionIsCurrent(dialog)) return;
      $('campaign-sequel-dialog').close();
      await openCampaign(dialog.campaign_id, dialog.session_id);
      setInlineStatus('Adventure added. Continue with your Game Master when you are ready.');
    } catch (error) {
      if (sequelSelectionIsCurrent(dialog)) {
        $('campaign-sequel-status').textContent = friendlyCommandError(
          'Append was not confirmed. Retry this exact request to recover its result; if the review is stale, cancel and review again', error);
        $('campaign-sequel-append').textContent = 'Retry append';
      }
    } finally {
      dialog.busy = false;
      if (sequelSelectionIsCurrent(dialog)) refreshSequelConfirmation();
    }
  }

  async function authorCampaignSequel() {
    const dialog = state.sequelDialog;
    if (!sequelSelectionIsCurrent(dialog) || dialog.busy || dialog.request || !dialog.context) return;
    const context = dialog.context;
    const preparation = {
      source_plan_id: context.accepted_plan?.id, source_references: context.source_references,
      bindings: context.accepted_plan?.bindings,
      boundaries: context.accepted_plan?.boundaries, current_scene: context.current_scene,
      participants: context.participants.map(item => ({ id: item.id, name: item.data.name })),
      recent_facts: context.facts.slice(-64), recent_history: context.recent_history,
      ending: context.ending,
    };
    const fullContext = JSON.stringify(preparation, null, 2);
    const contextExcerpt = fullContext.length <= 60000 ? fullContext :
      fullContext.slice(0, 60000) + '\n\n[Context excerpt truncated at 60,000 characters. ' +
      'It may end during a field. Complete saved history and boundaries remain authoritative. ' +
      'Ask me for missing material rather than treating it as absent.]';
    $('campaign-sequel-dialog').close();
    await startBuilderChat({ displayName: `Next adventure: ${context.campaign_name}`,
      initialPrompt: 'Help me author or adapt a compatible next Campaign Plan for this existing campaign. ' +
        'Keep its exact Setting and Ruleset snapshots, characters, boundaries, played events, ' +
        'unresolved consequences and already narrated future. This independent Builder may publish ' +
        'a reusable Plan; it cannot change the live campaign. Its starting setup will not reset ' +
        'the campaign. Ask about genuine narrative conflicts. I will review and append it separately. ' +
        'This context includes up to 64 recent facts and history excerpts (up to 4000 characters each); ' +
        'my complete saved history remains authoritative.\n\n' +
        contextExcerpt });
  }

  async function exportSelectedCampaign() {
    if (!state.activeCampaignId || !state.bridge || !state.bridge.export_campaign_file) return;
    const includeThinking = $('export-include-thinking')?.checked === true;
    if ($('export-include-thinking')) $('export-include-thinking').checked = false;
    const nonce = Date.now();
    setCampaignDataStatus('Choose export destination…');
    try {
      const result = await state.bridge.export_campaign_file(
        `export-file-${nonce}`,
        `export-file-operation-${nonce}`,
        state.activeCampaignId,
        includeThinking
      );
      setCampaignDataStatus(result.status === 'cancelled'
        ? 'Export cancelled'
        : `Exported ${result.file_name || 'campaign archive'}`);
    } catch (e) {
      setCampaignDataStatus(friendlyCommandError('Export failed', e));
    }
  }

  async function recoverCampaignFile() {
    if (!state.bridge || !state.bridge.recover_campaign_file) return;
    setCampaignDataStatus('Choose campaign archive…');
    try {
      const result = await state.bridge.recover_campaign_file(`recover-file-${Date.now()}`);
      if (result.status === 'cancelled') {
        setCampaignDataStatus('Recovery cancelled');
        return;
      }
      await refreshCampaignIndex();
      const campaignId = result.recovery && result.recovery.campaign_id;
      if (campaignId) await openCampaign(campaignId);
      setCampaignDataStatus(`Recovered ${result.file_name || 'campaign archive'}`);
    } catch (e) {
      // Read the owner's code from the raw rejection; the shown text no longer carries it.
      const collision = String(e?.message ?? e).includes('portable_recovery_campaign_collision');
      setCampaignDataStatus(collision
        ? 'This campaign already exists here. Your current campaign is unchanged.'
        : uploadCommandError('Recovery', e));
    }
  }

  async function attachBuilderSources() {
    if (state.activeSessionRole !== 'builder' || selectedSessionIsWorking() ||
        !state.activeSessionId) return;
    if (!state.bridge || !state.bridge.ingest_builder_sources) return;
    const activity = selectedActivity();
    const sessionId = state.activeSessionId;
    setInlineStatus('Choose text or PDF sources…');
    try {
      const result = await state.bridge.ingest_builder_sources(
        sessionId,
        'source-ingestion-' + Date.now()
      );
      if (!selectedActivityMatches(activity)) return;
      if (result.status === 'cancelled') {
        setInlineStatus('Source attachment cancelled');
        return;
      }
      setInlineStatus(`Attached ${result.source_count} local source${result.source_count === 1 ? '' : 's'}`);
      await renderBuilderSession(sessionId);
    } catch (e) {
      selectedStatus(activity, uploadCommandError('Source attachment', e));
    }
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
    applySidebarWidth, clearAcceptedInput, finalizeSelectedConstruction, finishSessionActivity,
    hideConstructionPanel, persistDisconnectedActivities, refreshSelectedCampaign,
    refreshSessionInputAdmission, renderCharacterProfiles, renderResponseBlocks, renderSidebarState,
    resolveCampaignCreationOptions, respondToPlayerAction, restoreSelectedSessionDraft,
    resumeGuidedCampaignDraft, retry, returnCreationSubflow, saveSelectedSessionDraft,
    savedPlanCopyLabel, selectedIndexEntry, selectedSessionEntry, showConstructionPanel,
    startCampaignBuilder, startProjectionPolling, startStreamHeartbeat, stopProjectionPolling,
    stopStreamHeartbeat, submitInput, updateConstructionCompatibility, updateConstructionPlans,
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
