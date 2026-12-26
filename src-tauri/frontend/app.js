// @ts-check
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
    $,
    friendlyCommandError,
    narrationProjectionIdentity,
    ownerErrorText,
    problem,
    renderNarrationMarkdown,
    reportedProblem,
    say,
  } = window.SylviaDom;
  const { anySessionIsWorking, setInlineStatus, setWebResearchPermission, webResearchPermission } =
    window.SylviaSessionActivity;
  const { initDictation } = window.SylviaDictationControls;
  const {
    beginModelConnection,
    chatgptAccountSnapshot,
    clearStaleDiscoveredProviderCapacity,
    closeSettings,
    continueModelConnection,
    copyVisibleAdminAudit,
    detectLocalProviders,
    discoverSelectedProviderModels,
    editConfiguredProvider,
    exportAdminAudit,
    initTheme,
    openAdminAuditWindow,
    openClaudeTerms,
    openProviderSetup,
    openSettings,
    refreshAdminAudit,
    refreshApplicationInfo,
    refreshProviderSettings,
    removeConfiguredProvider,
    renderAdminAuditTraces,
    renderChatGPTCapacity,
    renderProviderCapacity,
    renderSelectedProviderPreset,
    resetModelsPage,
    saveSelectedProvider,
    selectChatGPTModel,
    selectClaudeModel,
    selectDiscoveredProviderModel,
    selectedChatGPTFacts,
    setTheme,
    showAccountView,
    showAddModelChoices,
    showModelEditorStep,
    showModelsOverview,
    showSettingsTab,
    toggleAdminAudit,
    updateChatGPTConnection,
    updateClaudeConnection,
    updateConfiguredProviderCapacity,
    useExistingModelConnection,
    validateSelectedProvider,
  } = window.SylviaSettingsProviders;
  const {
    chooseChatStart,
    closeChatModelPicker,
    closeReasoningPicker,
    defaultModelChoice,
    newChatModelChoice,
    refreshModelChoices,
    renderChatDefaultChoices,
    renderChatModelPicker,
    selectedModelChoice,
    setSelectedDefaultModel,
    switchSelectedSessionModel,
    switchSessionReasoning,
    switchSessionSpeed,
    updateModelSwitchButtons,
  } = window.SylviaSettingsModels;
  const {
    compareRulesetCandidates,
    confirmSelectedCharacterCard,
    exportRulesetCandidate,
    inspectSelectedRulesetCandidate,
    installSelectedPackage,
    previewRulesetFile,
    previewSelectedCharacterCard,
    editCharacterNote,
    renderCharacterCardPreview,
    refreshRulesetBrowser,
    selectRulesetPackage,
    startImportRepair,
    updateRulesetCompareButton,
  } = window.SylviaRulesetBrowser;
  const { initSavedCharacterControls } = window.SylviaSavedCharacters;
  const { initLorebookControls } = window.SylviaLorebooks;
  const {
    discardConstructionDraft,
    keepConstructionDraft,
    openBuilderChat,
    refreshCampaignIndex,
    refreshNavigationIndexes,
    showHome,
  } = window.SylviaCampaignIndex;
  const { gamePanels, panelWindowBridge } = window.SylviaGamePanels;
  const { followStoryLatest, openCampaign } = window.SylviaSessionView;
  const { toolResultMarkup } = window.SylviaResultCards;
  const { groupedAgentActivity, renderPlayerProjection, withActMarkers, withCampaignEnding, withLevelUpCards } =
    window.SylviaSessionRender;
  const {
    adaptSelectedCharacterProfile,
    advanceConstructionInterview,
    applyStartingPartyPolicy,
    currentConstructionStepId,
    deleteReusableLibraryEntry,
    deleteSelectedReusablePlan,
    exportSelectedCampaignPlan,
    initNoRulesetPartyControls,
    initStarterCharacterControls,
    latestCampaignInterviewState,
    persistSelectedPendingParty,
    reselectCampaignParty,
    resolveCampaignCreationOptions,
    retreatConstructionInterview,
    returnToCampaignSetup,
    saveReusableCampaignPlan,
    showConstructionPanel,
    startCreationSubflow,
    updateCampaignLorebooks,
    updateCampaignPartyActionAvailability,
    updateCharacterProfileControls,
    updateConstructionCompatibility,
    updateConstructionMode,
    updateConstructionPlans,
    updateReusableLibraryDeleteControls,
  } = window.SylviaCampaignConstruction;
  const { initOnePromptControls } = window.SylviaOnePrompt;
  const {
    appendCampaignSequel,
    archiveSelectedCampaign,
    attachBuilderSources,
    authorCampaignSequel,
    beginConstruction,
    createNoRulesCampaign,
    exportSelectedCampaign,
    finalizeSelectedConstruction,
    openCampaignSequel,
    openReadyCampaign,
    previewCampaignSequel,
    purgeSelectedCampaign,
    recoverCampaignFile,
    refreshSelectedCampaign,
    refreshSequelConfirmation,
    renameSelectedCampaign,
    resetSequelReview,
    restoreSelectedCampaign,
    resumeSelectedSession,
    selectedIndexEntry,
    startBuilderChat,
    startCampaignBuilder,
    stopSelectedSession,
    trashSelectedCampaign,
    wirePlayFocus,
  } = window.SylviaCampaignActions;
  const {
    reconnect,
    renderResponseBlocks,
    restoreDisconnectedStream,
    retry,
    saveSelectedSessionDraft,
    editQueuedSend,
    setBrowserVisibility,
    signalActiveStreamDisconnect,
    startProjectionPolling,
    stop,
    stopProjectionPolling,
    submitInput,
  } = window.SylviaPlayLoop;
  const {
    initComposerResize,
    initSidebarResize,
    narrowShell,
    openBuilderMode,
    playLatestCampaign,
    revealQueuedActions,
    selectViewMode,
    setSidebarCollapsed,
    toggleNarrowDrawer,
  } = window.SylviaShell;
  // ---- End of imports ----

  /** A click whose target is an element: the page's handlers look up the control it landed in. */
  /** @typedef {MouseEvent & { target: Element }} ElementClick */

  document.addEventListener(
    'pointerdown',
    () => {
      if (!window.__sylviaPanelContext) gamePanels().effects.unlockAudio();
    },
    { capture: true },
  );
  document.addEventListener(
    'keydown',
    () => {
      if (!window.__sylviaPanelContext) gamePanels().effects.unlockAudio();
    },
    { capture: true },
  );
  // "Report a problem" beside any error (dom.js). A panel window asks the main window to show it.
  document.addEventListener('click', (event) => {
    const shown = reportedProblem(event.target);
    if (!shown) return;
    if (window.__sylviaPanelContext)
      void gamePanels()
        .request('report_problem', { ...shown })
        .catch(() => {});
    else void window.SylviaProblemReport.open(shown);
  });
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
        setInlineStatus(
          problem(
            `Could not load campaign panels: ${ownerErrorText(error)}. Close this window to return the panels to the sidebar, then try again.`,
            error,
          ),
          'panels',
        );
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
      $('connecting-overlay').querySelector('.connecting-text').textContent = 'Starting Sylvia GM…';
      // Poll lightly — the host may inject the bridge shortly after load.
      setTimeout(() => {
        void init();
      }, 500);
      return;
    }
    window.SylviaProblemReport.init(state.bridge, () => {
      const open = state.view === 'session';
      return {
        campaignId: (open && state.activeCampaignId) || null,
        sessionId: (open && state.activeSessionId) || null,
      };
    });
    /** @type {{ pending: false } | { pending: true, operation_id: string }} */
    let updateStartup = { pending: false };
    try {
      if (state.bridge.desktop_update_startup_state) {
        updateStartup = await state.bridge.desktop_update_startup_state();
        if (
          !updateStartup ||
          typeof updateStartup.pending !== 'boolean' ||
          (updateStartup.pending && !/^[0-9a-f]{32}$/.test(updateStartup.operation_id || ''))
        )
          throw new Error('Invalid startup state');
      }
    } catch (error) {
      $('connecting-overlay').classList.remove('hidden');
      say(
        $('connecting-overlay').querySelector('.connecting-text'),
        problem('Update startup status is unavailable. Close Sylvia and use update recovery.', error),
      );
      return;
    }
    const startupFrameWasInert = $('session-frame').inert;
    // The starting overlay covers the page until Home is ready: the empty play page under it says no
    // campaign is open, which nobody knows yet.
    $('session-frame').inert = true;
    const uncoverPage = () => {
      $('session-frame').inert = startupFrameWasInert;
      $('connecting-overlay').classList.add('hidden');
    };
    let controlsReady = false;
    /** @type {{ error: unknown } | null} */
    let startupFailure = null;
    try {
      // Load local text before wiring compose controls; restoration never submits it.
      state.desktopDrafts = window.SylviaDesktopDrafts?.mount(state.bridge, {
        sessionDrafts: state.sessionDrafts,
        builderQuestionDrafts: state.builderQuestionDrafts,
        failed: (/** @type {unknown} */ error) => {
          say(
            $('desktop-draft-status'),
            problem('Unsent drafts could not be saved. Keep this window open until saving succeeds.', error),
          );
          $('desktop-draft-status').hidden = false;
        },
        saved: () => {
          $('desktop-draft-status').hidden = true;
        },
      });
      const draftsLoaded = await state.desktopDrafts?.load();
      if (updateStartup.pending && draftsLoaded !== true) throw new Error('Draft restoration unavailable');
      $('session-frame').style.display = 'flex';
      wireControls();
      controlsReady = true;
      window.SylviaLocalDiagnostics?.init(state.bridge);
      state.desktopUpdater = window.SylviaDesktopUpdates?.mount(
        $('desktop-updates'),
        state.bridge,
        async (/** @type {string} */ operationId) => {
          const frame = $('session-frame'),
            wasInert = frame.inert;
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
              say(
                $('connecting-overlay').querySelector('.connecting-text'),
                problem(
                  'Sylvia cannot continue using its data owner, and the update could not finish. Saved work and recovery files are retained. Close this window and use update recovery.',
                ),
              );
            }
            return result;
          } finally {
            if (!closing) frame.inert = wasInert;
          }
        },
      );
      window.SylviaProblemReport.remember();
      initTheme();
      initSidebarResize();
      await gamePanels().init();
      await refreshApplicationInfo();
      await refreshProviderSettings();
      await refreshModelChoices();
      await refreshNavigationIndexes();
    } catch (error) {
      // An ordinary start still reaches Home, which loads the list again, and reports the error below.
      if (!updateStartup.pending) {
        if (!controlsReady) throw error;
        startupFailure = { error };
      } else {
        $('connecting-overlay').classList.remove('hidden');
        say(
          $('connecting-overlay').querySelector('.connecting-text'),
          problem(
            'The updated app could not finish opening your saved state. Close Sylvia and use update recovery.',
            error,
          ),
        );
        return;
      }
    }
    if (updateStartup.pending) {
      // A restart restores saved presentation, never a provider submission or action queue.
      showHome();
      try {
        for (;;) {
          const confirmed = await state.bridge.desktop_update_confirm_startup();
          if (confirmed?.status === 'confirmed') break;
          if (confirmed?.status !== 'waiting_for_helper') throw new Error('Startup unconfirmed');
          $('connecting-overlay').querySelector('.connecting-text').textContent = 'Finishing the application update.';
          await new Promise((resolve) => setTimeout(resolve, 250));
        }
        try {
          await restoreUpdateView(updateStartup.operation_id);
        } catch (error) {
          showHome();
          setInlineStatus(
            problem(
              'The application updated, but the previous view could not load. Open it from Home; saved history is retained.',
              error,
            ),
          );
        }
      } catch (error) {
        const rejection =
          typeof error === 'string' ? error : /** @type {{ message?: unknown } | null | undefined} */ (error)?.message;
        const code = typeof rejection === 'string' ? /^([a-z_]{1,64}):/.exec(rejection)?.[1] : null;
        $('connecting-overlay').classList.remove('hidden');
        say(
          $('connecting-overlay').querySelector('.connecting-text'),
          problem(
            'Update startup could not be confirmed. Close Sylvia and use update recovery.' +
              (code ? ` Error code: ${code}.` : ''),
            error,
          ),
        );
        return;
      }
      uncoverPage();
    } else {
      if (!startupFailure) await restoreDisconnectedStream();
      // Uncovered first, in the same frame, so Home's welcome can take the focus.
      uncoverPage();
      showHome();
      if (startupFailure) void refreshNavigationIndexes();
    }
    // Periodically refresh the navigation rails without monopolizing the owner lane.
    setInterval(() => {
      // Keep the owner command lane clear for stream heartbeats. Large local-model
      // prefills can make index reads slow enough to queue past the attachment lease.
      if (anySessionIsWorking()) return;
      void refreshNavigationIndexes();
    }, 15000);
    if (startupFailure) throw startupFailure.error;
  }

  // Restore presentation through read-only opens; no guided draft continuation or stream replay.
  /** @param {string} operationId */
  async function restoreUpdateView(operationId) {
    const saved = state.desktopDrafts?.updateView?.(operationId);
    if (saved?.kind !== 'session') return;
    if (saved.campaign_id) {
      const campaign = state.campaigns.find(
        (/** @type {{ campaign_id: string, lifecycle?: string, sessions?: { session_id: string }[] }} */ item) =>
          item.campaign_id === saved.campaign_id &&
          item.lifecycle === 'active' &&
          item.sessions?.some((session) => session.session_id === saved.session_id),
      );
      if (campaign) await openCampaign(saved.campaign_id, saved.session_id, { restoreOnly: true });
    } else if (
      state.builderChats.some(
        (/** @type {{ session?: { session_id: string, status?: string } }} */ chat) =>
          chat.session?.session_id === saved.session_id && chat.session?.status !== 'stopped',
      )
    ) {
      await openBuilderChat(saved.session_id);
    }
  }

  function wireControls() {
    window.SylviaPortraits?.configure(() => state.bridge);
    if (state.controlsWired) return;
    state.controlsWired = true;
    initComposerResize();
    wirePlayFocus();
    $('story-jump-btn')?.addEventListener('click', () => followStoryLatest());

    document.querySelectorAll('.theme-btn').forEach((button) => {
      button.addEventListener('click', () => setTheme(button.dataset.theme));
    });
    $('open-settings-btn').addEventListener('click', () => openSettings());
    $('close-settings-btn').addEventListener('click', closeSettings);
    $('settings-problem-report-btn').addEventListener('click', () => window.SylviaProblemReport.open());
    document.querySelectorAll('[data-settings-tab]').forEach((button) => {
      button.addEventListener('click', () => {
        showSettingsTab(button.dataset.settingsTab);
        if (button.dataset.settingsTab === 'admin') void refreshAdminAudit();
        if (button.dataset.settingsTab === 'packages') void refreshRulesetBrowser();
      });
    });
    $('settings-overlay').addEventListener('click', (/** @type {MouseEvent} */ event) => {
      if (event.target === $('settings-overlay')) closeSettings();
    });
    // Arrow keys move between sections while focus is in the section list (vertical or narrow strip).
    const settingsNav = /** @type {HTMLElement | null} */ (document.querySelector('.settings-nav'));
    settingsNav?.addEventListener('keydown', (/** @type {KeyboardEvent} */ event) => {
      const keys = ['ArrowDown', 'ArrowRight', 'ArrowUp', 'ArrowLeft', 'Home', 'End'];
      if (!keys.includes(event.key) || event.altKey || event.ctrlKey || event.metaKey) return;
      const tabs = [...document.querySelectorAll('[data-settings-tab]')].filter((tab) => !tab.disabled);
      const active = document.activeElement;
      const current = active ? tabs.indexOf(active) : -1;
      if (current < 0) return;
      const next =
        event.key === 'Home'
          ? 0
          : event.key === 'End'
            ? tabs.length - 1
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
      const focusable = [
        ...$('settings-overlay').querySelectorAll(
          'button:not(:disabled), select:not(:disabled), input:not(:disabled), ' +
            'textarea:not(:disabled), summary, [tabindex]:not([tabindex="-1"])',
        ),
      ].filter((element) => element.offsetParent !== null && !element.closest('details:not([open]) > :not(summary)'));
      if (focusable.length === 0) return;
      const current = focusable.indexOf(document.activeElement);
      const next = event.shiftKey
        ? current <= 0
          ? focusable.length - 1
          : current - 1
        : current === focusable.length - 1
          ? 0
          : current + 1;
      event.preventDefault();
      focusable[next].focus();
    });
    $('install-package-btn').addEventListener('click', () => {
      void installSelectedPackage();
    });
    $('import-character-card-btn').addEventListener('click', () => {
      void previewSelectedCharacterCard();
    });
    $('character-card-preview-item').addEventListener('change', renderCharacterCardPreview);
    $('character-card-preview-note-text').addEventListener('input', editCharacterNote);
    $('confirm-character-card-btn').addEventListener('click', () => {
      void confirmSelectedCharacterCard();
    });
    $('cancel-character-card-btn').addEventListener('click', () => {
      if (state.characterCardBusy) return;
      state.pendingCharacterCard = null;
      $('character-card-preview').hidden = true;
    });
    initSavedCharacterControls();
    initLorebookControls();
    $('repair-import-btn').addEventListener('click', () => {
      void startImportRepair();
    });
    $('ruleset-refresh-btn').addEventListener('click', () => {
      void refreshRulesetBrowser();
    });
    $('ruleset-candidate-select').addEventListener('change', () => {
      void inspectSelectedRulesetCandidate();
    });
    $('ruleset-compare-select').addEventListener('change', updateRulesetCompareButton);
    $('ruleset-compare-btn').addEventListener('click', () => {
      void compareRulesetCandidates();
    });
    $('ruleset-export-btn').addEventListener('click', () => {
      void exportRulesetCandidate();
    });
    $('ruleset-package-list').addEventListener('click', (/** @type {ElementClick} */ event) => {
      const button = event.target.closest('[data-ruleset-package-index]');
      if (button) selectRulesetPackage(Number(button.dataset.rulesetPackageIndex));
    });
    $('ruleset-file-list').addEventListener('click', (/** @type {ElementClick} */ event) => {
      const button = event.target.closest('[data-ruleset-file-path]');
      if (button && !button.disabled) void previewRulesetFile(button.dataset.rulesetFilePath);
    });
    $('provider-preset').addEventListener('change', () => {
      state.modelEditor = { ...state.modelEditor, providerId: null, modelId: null };
      renderSelectedProviderPreset();
    });
    $('add-model-btn').addEventListener('click', showAddModelChoices);
    document
      .querySelectorAll('[data-models-back]')
      .forEach((button) => button.addEventListener('click', () => showModelsOverview()));
    document
      .querySelectorAll('[data-model-route]')
      .forEach((button) => button.addEventListener('click', () => beginModelConnection(button.dataset.modelRoute)));
    $('use-existing-provider-btn').addEventListener('click', useExistingModelConnection);
    $('provider-continue-btn').addEventListener('click', () => {
      void continueModelConnection();
    });
    $('provider-setup-btn').addEventListener('click', () => {
      void openProviderSetup();
    });
    $('provider-edit-connection-btn').addEventListener('click', () => showModelEditorStep('connection'));
    $('provider-manual-entry-btn').addEventListener('click', () => {
      showModelEditorStep('model');
      $('provider-manual-model').open = true;
      $('provider-model-id').focus();
    });
    $('set-added-model-default-btn').addEventListener('click', () => {
      const saved = state.savedModelNotice;
      const index = state.modelChoices.findIndex(
        (/** @type {{ provider_id: string, model_id: string }} */ choice) =>
          choice.provider_id === saved?.provider_id && choice.model_id === saved?.canonical_model_id,
      );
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
      button.addEventListener('click', () =>
        updateClaudeConnection(button.dataset.claudeAction, button.dataset.claudeAccount),
      );
    });
    document.querySelectorAll('[data-claude-alias]').forEach((button) => {
      button.addEventListener('click', () => {
        $('claude-model-id').value = button.dataset.claudeAlias;
        selectClaudeModel();
        $('claude-model-id').focus();
      });
    });
    $('claude-model-id').addEventListener('input', selectClaudeModel);
    $('claude-terms-btn').addEventListener('click', () => {
      void openClaudeTerms();
    });
    $('claude-api-route-btn').addEventListener('click', () => {
      resetModelsPage();
      showSettingsTab('models');
      beginModelConnection('api');
      if ([...$('provider-preset').options].some((option) => option.value === 'anthropic')) {
        $('provider-preset').value = 'anthropic';
        $('provider-preset').dispatchEvent(new Event('change'));
      }
    });
    $('account-models-btn').addEventListener('click', () => showModelsOverview());
    $('chatgpt-model-choice').addEventListener('change', selectChatGPTModel);
    ['chatgpt-model-context', 'chatgpt-model-output'].forEach((id) =>
      $(id).addEventListener('input', renderChatGPTCapacity),
    );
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
    $('save-provider-btn').addEventListener('click', () => {
      void saveSelectedProvider();
    });
    $('toggle-admin-audit-btn').addEventListener('click', () => {
      void toggleAdminAudit();
    });
    $('refresh-admin-audit-btn').addEventListener('click', () => {
      void refreshAdminAudit();
    });
    $('open-admin-audit-btn').addEventListener('click', () => {
      void openAdminAuditWindow();
    });
    $('admin-audit-search').addEventListener('input', renderAdminAuditTraces);
    $('copy-admin-audit-btn').addEventListener('click', () => {
      void copyVisibleAdminAudit();
    });
    $('export-admin-audit-btn').addEventListener('click', () => {
      void exportAdminAudit();
    });
    $('configured-provider-list').addEventListener('click', (/** @type {ElementClick} */ event) => {
      const model = event.target.closest('[data-edit-model]');
      if (model) {
        const provider = state.providerSettings?.configured?.find(
          (/** @type {{ provider_id: string, mode?: string }} */ item) =>
            item.provider_id === model.dataset.modelProvider,
        );
        if (provider)
          beginModelConnection(
            provider.mode === 'local' ? 'local' : 'api',
            provider.provider_id,
            model.dataset.editModel,
          );
        return;
      }
      const add = event.target.closest('[data-add-provider]');
      if (add) {
        const provider = state.providerSettings?.configured?.find(
          (/** @type {{ provider_id: string, mode?: string }} */ item) => item.provider_id === add.dataset.addProvider,
        );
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
    document
      .querySelectorAll('[data-view-mode]')
      .forEach((button) => button.addEventListener('click', () => selectViewMode(button.dataset.viewMode)));
    for (const side of ['left', 'right']) {
      $(`toggle-${side}-sidebar-btn`).addEventListener('click', () => {
        if (side === 'left' && narrowShell()) toggleNarrowDrawer();
        else setSidebarCollapsed(side, !state.sidebarCollapsed[side]);
      });
    }
    $('home-new-campaign-btn').addEventListener('click', () => {
      void startCampaignBuilder();
    });
    controllers.chatStart =
      window.SylviaChatStart?.create({
        document,
        models: () => state.modelChoices,
        defaults: () => state.providerSettings?.chat_defaults || {},
      }) || null;
    controllers.readyCampaigns = window.SylviaReadyCampaigns?.create({
      document,
      storage: window.localStorage,
      uuid: () => crypto.randomUUID(),
      catalog: () => state.bridge.ready_campaign_catalog(),
      start: (/** @type {unknown} */ command) => state.bridge.start_ready_campaign(command),
      customize: (/** @type {unknown} */ command) => state.bridge.customize_ready_campaign(command),
      // The Game Master's opening follows the start, so its settings are chosen first. The dialog
      // starts from the defaults saved in Settings, not from whichever chat happens to be open.
      model: async () => {
        const model = defaultModelChoice() || selectedModelChoice() || newChatModelChoice();
        if (!model) return null;
        return (
          (await chooseChatStart({
            role: 'dm',
            title: 'Start Game Master',
            action: 'Start campaign',
            model,
          })) || { cancelled: true }
        );
      },
      customizationModel: () => newChatModelChoice(),
      error: friendlyCommandError,
      onStarted: openReadyCampaign,
      /**
       * @param {{ title: string }} row
       * @param {{ characters: { name: string }[] }} result
       * @param {{ provider_id: string, model_id: string, operation_id?: string }} draftRequest
       */
      onCustomize: async (row, result, draftRequest) => {
        const draft = await startCampaignBuilder(draftRequest);
        if (!draft) throw new Error('Party files are saved, but campaign setup did not open. Retry to resume it.');
        setInlineStatus(
          `Choose ${row.title} and your saved party: ` +
            result.characters.map((character) => character.name).join(', ') +
            '. Each character is an independent editable copy.',
          'construction',
        );
      },
    });
    $('home-ready-campaign-btn').addEventListener('click', () => {
      void controllers.readyCampaigns?.open();
    });
    // Character chat is created on first use, so startup does no extra work.
    $('home-character-chat-btn')?.addEventListener('click', () => {
      characterChat ||=
        window.SylviaCharacterChat?.create({
          document,
          uuid: () => crypto.randomUUID(),
          bridge: () => state.bridge,
          models: () => state.modelChoices,
          defaultModel: defaultModelChoice,
          error: friendlyCommandError,
        }) || null;
      void characterChat?.open();
    });
    $('home-build-btn').addEventListener('click', () => {
      void startBuilderChat();
    });
    $('campaign-sequel-btn').addEventListener('click', () => {
      void openCampaignSequel();
    });
    $('campaign-sequel-preview').addEventListener('click', () => {
      void previewCampaignSequel();
    });
    $('campaign-sequel-append').addEventListener('click', () => {
      void appendCampaignSequel();
    });
    $('campaign-sequel-author').addEventListener('click', () => {
      void authorCampaignSequel();
    });
    $('campaign-sequel-cancel').addEventListener('click', () => {
      if (!state.sequelDialog?.busy) $('campaign-sequel-dialog').close();
    });
    $('campaign-sequel-dialog').addEventListener('cancel', (/** @type {Event} */ event) => {
      if (state.sequelDialog?.busy) event.preventDefault();
    });
    $('campaign-sequel-dialog').addEventListener('close', () => {
      state.sequelDialog = null;
    });
    $('campaign-sequel-source').addEventListener('change', () => {
      if (!state.sequelDialog?.request) resetSequelReview();
    });
    for (const id of ['campaign-sequel-connection', 'campaign-sequel-reviewed']) {
      $(id).addEventListener('input', refreshSequelConfirmation);
    }
    $('home-settings-btn').addEventListener('click', () => openSettings());
    initTutorials();
    $('new-builder-chat-btn').addEventListener('click', () => {
      void startBuilderChat();
    });
    $('open-campaign-setup-btn').addEventListener('click', () => {
      void showConstructionPanel();
    });
    $('back-to-campaign-setup-btn').addEventListener('click', () => {
      void returnToCampaignSetup();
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
      applyStartingPartyPolicy();
      persistSelectedPendingParty();
      updateCampaignPartyActionAvailability();
      updateReusableLibraryDeleteControls();
      updateCampaignLorebooks();
    });
    initStarterCharacterControls();
    initNoRulesetPartyControls();
    initOnePromptControls();
    $('delete-reusable-player-btn').addEventListener('click', () => {
      const item = (state.campaignPartyOptions?.player_archetypes || []).find(
        (/** @type {{ id: string }} */ candidate) => candidate.id === $('rift-archetype').value,
      );
      if (item) void deleteReusableLibraryEntry(item);
    });
    $('rift-companions').addEventListener('click', (/** @type {ElementClick} */ event) => {
      const button = event.target.closest('[data-delete-reusable-companion]');
      if (!button) return;
      event.preventDefault();
      event.stopPropagation();
      const item = (state.campaignPartyOptions?.companions || []).find(
        (/** @type {{ id: string }} */ candidate) => candidate.id === button.dataset.deleteReusableCompanion,
      );
      if (item) void deleteReusableLibraryEntry(item);
    });
    document.querySelectorAll('[data-start-creation-subflow]').forEach((button) => {
      button.addEventListener('click', () => {
        void startCreationSubflow(button.dataset.startCreationSubflow, button.textContent.trim());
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
    $('begin-construction-btn').addEventListener('click', () => {
      void beginConstruction();
    });
    $('save-reusable-plan-btn').addEventListener('click', () => {
      void saveReusableCampaignPlan();
    });
    $('cancel-construction-btn').addEventListener('click', () => {
      void keepConstructionDraft();
    });
    $('discard-construction-btn').addEventListener('click', () => {
      void discardConstructionDraft();
    });
    $('rename-campaign-btn').addEventListener('click', () => {
      void renameSelectedCampaign();
    });
    state.rulesUpdateController = window.SylviaCampaignRulesUpdate?.mount({
      root: $('campaign-rules-update'),
      bridge: () => state.bridge,
      campaign: () => (state.activeSessionRole === 'dm' ? state.activeCampaignId : null),
      adopted: async (/** @type {string} */ campaignId) => {
        if (state.activeCampaignId === campaignId) await refreshSelectedCampaign();
      },
    });
    $('stop-session-btn').addEventListener('click', () => {
      void stopSelectedSession();
    });
    $('resume-session-btn').addEventListener('click', () => {
      void resumeSelectedSession();
    });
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
    $('chat-model-results').addEventListener('click', (/** @type {ElementClick} */ event) => {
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
    $('archive-campaign-btn').addEventListener('click', () => {
      void archiveSelectedCampaign();
    });
    $('open-archived-items-btn').addEventListener('click', () => {
      showHome();
      $('archived-items').open = true;
      $('archived-items').scrollIntoView({ block: 'nearest' });
      $('archived-items').querySelector('summary').focus();
    });
    $('restore-campaign-btn').addEventListener('click', () => {
      void restoreSelectedCampaign();
    });
    $('trash-campaign-btn').addEventListener('click', () => {
      void trashSelectedCampaign();
    });
    $('purge-campaign-btn').addEventListener('click', () => {
      void purgeSelectedCampaign();
    });
    $('export-campaign-btn').addEventListener('click', () => {
      void exportSelectedCampaign();
    });
    $('recover-campaign-btn').addEventListener('click', () => {
      void recoverCampaignFile();
    });
    $('attach-builder-sources-btn').addEventListener('click', () => {
      void attachBuilderSources();
    });
    $('allow-public-web').addEventListener('click', () => {
      setWebResearchPermission(!webResearchPermission());
    });
    $('send-btn').addEventListener('click', () => {
      void submitInput($('player-input').value);
    });
    $('composer-queued-edit').addEventListener('click', editQueuedSend);
    $('compact-context-btn')?.addEventListener('click', () => {
      $('session-menu').open = false;
      void submitInput('/compact');
    });
    // Keep the open session menu inside the window at any size: shift it back from either edge.
    const placeSessionMenu = () => {
      const menu = $('session-menu');
      const popover = menu.querySelector('.session-menu-popover');
      if (!menu.open || !(popover instanceof HTMLElement)) return;
      popover.style.translate = '';
      const box = popover.getBoundingClientRect();
      const margin = 8;
      const shift =
        box.right > window.innerWidth - margin
          ? window.innerWidth - margin - box.right
          : box.left < margin
            ? margin - box.left
            : 0;
      if (shift) popover.style.translate = `${Math.max(shift, margin - box.left)}px 0`;
    };
    $('session-menu').addEventListener('toggle', placeSessionMenu);
    window.addEventListener('resize', placeSessionMenu);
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
    $('player-input').addEventListener('keydown', (/** @type {KeyboardEvent} */ event) => {
      if (event.key !== 'Enter' || event.shiftKey || event.isComposing) return;
      if (window.__sylviaBrowserInvoke && window.matchMedia?.('(pointer: coarse)').matches) return;
      event.preventDefault();
      void submitInput(/** @type {HTMLTextAreaElement} */ (event.currentTarget).value);
    });
    $('player-input').addEventListener('input', saveSelectedSessionDraft);
    initDictation();
    $('ooc-input').addEventListener('input', () => {
      saveSelectedSessionDraft();
      $('ooc-note').classList.toggle('has-note', Boolean($('ooc-input').value.trim()));
    });
    $('ooc-note').addEventListener('toggle', saveSelectedSessionDraft);
    $('stop-btn').addEventListener('click', () => {
      void stop();
    });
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
          view: state.view,
          loaded: state.campaignIndexStatus === 'ready',
          hasContent: Boolean(state.campaigns.length || state.builderChats.length),
          sessionId: state.activeSessionId,
          campaign,
          combatGuide: campaign && window.SylviaTutorials.supportsCombat(ruleset),
          interview:
            state.view === 'session' &&
            Boolean(state.activeCampaignId) &&
            state.activeCampaignId === state.constructionDraftId &&
            state.activeSessionRole === 'builder',
          builder: state.view === 'session' && state.activeSessionRole === 'builder' && !state.activeCampaignId,
          modelReady: Boolean(defaultModelChoice()),
          hasModels: state.modelChoices.length > 0,
          signedIn: chatgptAccountSnapshot().signed_in === true,
          subscriptionModel: state.modelChoices.some((/** @type {{ provider_id: string }} */ choice) =>
            state.providerSettings?.configured?.some(
              (/** @type {{ provider_id: string, preset_id?: string }} */ provider) =>
                provider.provider_id === choice.provider_id && provider.preset_id === 'chatgpt_subscription',
            ),
          ),
          modelEditorReady: state.modelEditor.step === 'model',
          interviewStep:
            state.activeCampaignId && state.activeCampaignId === state.constructionDraftId
              ? currentConstructionStepId()
              : null,
          apiRoute: state.modelEditor.route !== 'local',
          localRoute: state.modelEditor.route === 'local',
        };
      },
      navigate: async (/** @type {string} */ route) => {
        // The guide's own route keeps an open Ready dialog and the player's choices in it.
        if (route !== 'ready') controllers.readyCampaigns?.close();
        if (route === 'home') {
          closeSettings();
          showHome();
        } else if (route === 'session') closeSettings();
        else if (route === 'interview') {
          closeSettings();
          if (
            !state.activeCampaignId ||
            state.activeCampaignId !== state.constructionDraftId ||
            state.activeSessionRole !== 'builder'
          )
            showHome();
        } else if (route === 'ready') {
          closeSettings();
          await controllers.readyCampaigns?.open();
        } else if (route === 'api' || route === 'local') {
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

  // ---- Public API ----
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
    withLevelUpCards,
    renderNarrationMarkdown,
    renderResponseBlocks,
    narrationProjectionIdentity,
  };
})();

// Expose for inline onclick handlers in app.html
window.SylviaGMFrontend = SylviaGMFrontend;

document.addEventListener('DOMContentLoaded', () => {
  void SylviaGMFrontend.init();
});
