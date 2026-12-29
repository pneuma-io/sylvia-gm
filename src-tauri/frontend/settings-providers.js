// @ts-check
/* Sylvia GM — Settings: its tabs, the application version, model connections, ChatGPT and Claude sign-in, provider setup and the Full Audit (window.SylviaSettingsProviders). */
(() => {
  'use strict';
  // ---- Imports ----
  const { VALID_SETTINGS_TABS, VALID_THEMES, controllers, lateBound, state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError, ownerErrorText } = window.SylviaDom;
  const { anySessionIsWorking } = window.SylviaSessionActivity;
  const { dictationModelDownloading, refreshDictationOptions } = window.SylviaDictationControls;
  // Defined in scripts that load after this one: looked up when called.
  const { refreshModelChoices, refreshSavedSubscriptionCapabilities } = lateBound('SylviaSettingsModels', [
    'refreshModelChoices',
    'refreshSavedSubscriptionCapabilities',
  ]);
  const { refreshRulesetBrowser } = lateBound('SylviaRulesetBrowser', ['refreshRulesetBrowser']);
  const { askInApp, publishPanelWorkspace } = lateBound('SylviaGamePanels', ['askInApp', 'publishPanelWorkspace']);
  const { readableToolName } = lateBound('SylviaSessionView', ['readableToolName']);
  // ---- End of imports ----
  /**
   * @typedef {{ provider_id: string, model_id: string, model_name?: string }} SavedChoice
   * @typedef {ReturnType<typeof normalizeProviderCapacity>} ProviderCapacity
   */

  /** @type {Element | null} */
  let settingsReturnFocus = null;
  // The accounts' own answers for the marks in Models, asked for when it was last opened.
  /** @type {Promise<void>} */
  let signInMarks = Promise.resolve();
  /** @param {string} tab */
  function showSettingsTab(tab) {
    if (!VALID_SETTINGS_TABS.has(tab)) return;
    // Each tab starts at its own top; another panel's scroll offset never applies.
    const content = document.querySelector('.settings-content');
    if (content) content.scrollTop = 0;
    chatgptPageVisible = tab === 'accounts' && state.accountView === 'chatgpt';
    claudePageVisible = tab === 'accounts' && state.accountView === 'claude';
    clearTimeout(chatgptStatusTimer);
    clearTimeout(claudeStatusTimer);
    document.querySelectorAll('[data-settings-tab]').forEach((button) => {
      const selected = button.dataset.settingsTab === tab;
      button.classList.toggle('active', selected);
      button.setAttribute('aria-selected', selected ? 'true' : 'false');
      // The narrow section strip scrolls sideways; keep the chosen section in view.
      if (selected) button.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
    });
    document.querySelectorAll('[data-settings-panel]').forEach((panel) => {
      const selected = panel.dataset.settingsPanel === tab;
      panel.classList.toggle('active', selected);
      panel.hidden = !selected;
    });
    // A waiting Models notice, such as a save that failed while Settings was closed, must be on
    // screen. Fonts differ between systems and wrap the section above it differently, so the
    // tab's top does not always include it; scroll only as far as showing it needs.
    const modelsNotice = $('models-action-status');
    if (tab === 'models' && modelsNotice?.textContent) modelsNotice.scrollIntoView?.({ block: 'nearest' });
    if (tab === 'accounts') renderAccountView();
    if (chatgptPageVisible) void updateChatGPTConnection('status');
    if (claudePageVisible) resumeClaudeConnection();
    state.desktopUpdater?.setVisible(tab === 'about');
    controllers.tutorials?.refresh();
    if (tab === 'dictation' && !dictationModelDownloading()) {
      void refreshDictationOptions(state.bridge).catch(() => {
        // The browser never offers recording; only the desktop app can lack its speech runtime.
        $('dictation-model-status').textContent = window.__sylviaBrowserInvoke
          ? 'Dictation is only available in the Sylvia desktop app. You can keep typing here.'
          : state.applicationInfo?.platform === 'linux'
            ? 'Dictation is not available in the Linux app yet. You can keep typing.'
            : 'Local speech isn’t available in this copy of Sylvia. You can keep typing.';
      });
    }
  }
  function openSettings(tab = 'models') {
    settingsReturnFocus = document.activeElement;
    const selectedTab = VALID_SETTINGS_TABS.has(tab) ? tab : 'models';
    // How the last delete went was told then. Here it would read as news.
    $('lorebook-library-status').textContent = '';
    // Shown first: a hidden pane ignores the tab's scroll reset, so a reopen would keep the old offset.
    $('settings-overlay').hidden = false;
    showSettingsTab(selectedTab);
    document.querySelector('.settings-tab.active')?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
    $('close-settings-btn').focus();
    if (selectedTab === 'packages') void refreshRulesetBrowser();
    // Models is where a default speed is chosen, so saved ChatGPT models learn their tiers here.
    if (selectedTab === 'models') {
      signInMarks = refreshSignInMarks();
      void refreshSavedSubscriptionCapabilities();
    }
  }
  // Settings at the sign-in or the key of the connection a failed reply came from. Models stays open
  // when that connection isn't saved, or when the player has gone on to something else meanwhile.
  /** @param {string} providerId */
  async function openConnectionSettings(providerId) {
    openSettings('models');
    await refreshProviderSettings();
    const account = ['chatgpt_subscription', CLAUDE_RUNTIME_PRESET].includes(savedConnection(providerId)?.preset_id);
    if (account) await signInMarks;
    const overview = $('models-overview');
    if ($('settings-overlay').hidden || overview.hidden || overview.closest('[data-settings-panel]')?.hidden) return;
    editConfiguredProvider(providerId);
  }
  function closeSettings() {
    if ($('settings-overlay').hidden) return;
    if (controllers.localSupportReport?.close() === false) return;
    $('settings-overlay').hidden = true;
    // An unsaved model setup ends with Settings, so Models (and any Builder refusal) reopens on its overview.
    resetModelsPage();
    state.desktopUpdater?.setVisible(false);
    chatgptPageVisible = false;
    claudePageVisible = false;
    clearTimeout(chatgptStatusTimer);
    clearTimeout(claudeStatusTimer);
    if (settingsReturnFocus && typeof settingsReturnFocus.focus === 'function') {
      settingsReturnFocus.focus();
    }
    settingsReturnFocus = null;
  }
  // The page ships the wording for Windows. A host that says it runs on Linux gets the Linux
  // wording for the few sentences that name the operating system; anything else keeps the page's.
  /** @type {Record<string, string>} */
  const LINUX_COPY = {
    'key-protection':
      'Saved API keys and private headers are encrypted with a key file that only ' +
      'your Linux user account can read. They are sent only to the selected service for ' +
      'authentication and are never put in chats or campaign backups. If they cannot be ' +
      'unlocked, enter them again in Connection settings.',
    'key-protection-limits':
      'This protects a settings file copied on its own. It does not protect ' +
      'against software running as your Linux user or a copy of your whole home folder, or ' +
      'erase older plaintext copies of your settings.',
    'unsigned-download':
      'This Alpha prerelease is unsigned. Before running a download, check its ' +
      'SHA-256 against the supplied release manifest.',
  };
  /** @param {unknown} platform */
  function applyPlatformCopy(platform) {
    if (platform !== 'linux') return;
    // The stylesheet uses this to give the Linux web view dark native controls.
    document.documentElement.dataset.hostPlatform = 'linux';
    for (const node of document.querySelectorAll('[data-platform-copy]')) {
      const text = LINUX_COPY[/** @type {string} */ (node.dataset.platformCopy)];
      if (text) node.textContent = text;
    }
  }
  async function refreshApplicationInfo() {
    const version = $('application-version');
    const channel = $('application-channel');
    const signing = $('application-signing');
    try {
      if (!state.bridge || typeof state.bridge.application_info !== 'function') {
        throw new Error('Host supplies no application identity command');
      }
      const info = await state.bridge.application_info();
      if (!info || typeof info.version !== 'string' || !info.version) {
        throw new Error('Host returned no application version');
      }
      state.applicationInfo = info;
      version.textContent = `Version ${info.version}`;
      const releaseChannel = typeof info.release_channel === 'string' ? info.release_channel : '';
      channel.textContent =
        releaseChannel === 'stable'
          ? 'Stable release'
          : releaseChannel
            ? `${releaseChannel.charAt(0).toUpperCase()}${releaseChannel.slice(1)} prerelease`
            : 'Release channel unavailable';
      signing.textContent =
        info.signing_status !== 'unsigned'
          ? 'Signing status supplied by the host'
          : info.platform === 'linux'
            ? 'Publisher signature: unsigned'
            : 'Windows publisher signature: unsigned';
      applyPlatformCopy(info.platform);
    } catch {
      state.applicationInfo = null;
      version.textContent = 'Version unavailable';
      channel.textContent = 'Release information unavailable';
      signing.textContent = 'Signing status unavailable';
    }
  }
  /** @param {string} theme */
  function setTheme(theme) {
    if (!VALID_THEMES.has(theme)) return;
    state.selectedTheme = theme;
    document.body.setAttribute('data-theme', theme);
    try {
      localStorage.setItem('sylvia-gm-theme', theme);
    } catch {
      /* ignore */
    }
    document.querySelectorAll('.theme-btn').forEach((btn) => {
      btn.classList.toggle('active', btn.dataset.theme === theme);
      btn.setAttribute('aria-pressed', String(btn.dataset.theme === theme));
    });
    publishPanelWorkspace();
  }
  function initTheme() {
    let saved = 'slate';
    try {
      saved = localStorage.getItem('sylvia-gm-theme') || 'slate';
    } catch {
      /* ignore */
    }
    setTheme(saved);
  }
  // ---- Owner-controlled provider settings; saved credentials are never projected back ----
  // Leaving setup discards only unsaved form values, never saved connections or chat selections.
  function resetModelsPage() {
    state.modelEditor = { route: 'api', providerId: null, modelId: null, step: 'connection' };
    $('models-overview').hidden = false;
    $('model-add-choices').hidden = true;
    $('provider-editor').hidden = true;
    $('provider-credential').value = '';
    $('provider-headers').value = '';
  }
  /** @param {JsonRecord} saved */
  function noteSavedModel(saved) {
    state.savedModelNotice = saved;
    // Say at once when the saved model's context limit is unknown, not only when a turn is refused.
    const choice = state.modelChoices.find(
      (/** @type {SavedChoice} */ item) =>
        item.provider_id === saved.provider_id && item.model_id === saved.canonical_model_id,
    );
    const contextNote = window.SylviaChatStart?.contextNote(choice) || '';
    $('models-action-status').textContent =
      `${saved.name || 'Model'} saved. Your chats keep their current models.` + (contextNote ? ` ${contextNote}` : '');
    $('set-added-model-default-btn').hidden = !saved.provider_id || !saved.canonical_model_id;
  }
  /** @param {JsonRecord | null} [saved] */
  function showModelsOverview(saved = null) {
    resetModelsPage();
    if (saved) noteSavedModel(saved);
    showSettingsTab('models');
    $('add-model-btn').focus();
  }
  function showAddModelChoices() {
    $('models-overview').hidden = true;
    $('model-add-choices').hidden = false;
    $('provider-editor').hidden = true;
    const providers = state.providerSettings?.configured || [];
    $('model-existing-connection').hidden = !providers.length;
    $('model-existing-provider').innerHTML = providers
      .map(
        (/** @type {JsonRecord} */ provider) =>
          `<option value="${escapeHtml(provider.provider_id)}">${escapeHtml(provider.name || provider.provider_id)}</option>`,
      )
      .join('');
    (providers.length ? $('model-existing-provider') : $('open-account-signin-btn')).focus();
  }
  // Only the selected connection route is shown; provider identity stays exact while editing.
  /** @param {string} route @param {string | null} [providerId] @param {string | null} [modelId] */
  function beginModelConnection(route, providerId = null, modelId = null) {
    const provider = state.providerSettings?.configured?.find(
      (/** @type {JsonRecord} */ item) => item.provider_id === providerId,
    );
    if (provider?.preset_id === 'chatgpt_subscription') {
      state.pendingChatGPTModelId = modelId;
      state.accountView = 'chatgpt';
      showSettingsTab('accounts');
      return;
    }
    if (provider?.preset_id === CLAUDE_RUNTIME_PRESET) {
      const saved = provider.models?.find((/** @type {JsonRecord} */ item) => item.id === modelId);
      state.pendingClaudeModel = { id: saved?.id || '', context_window: saved?.configured_context_window || null };
      state.accountView = 'claude';
      showSettingsTab('accounts');
      return;
    }
    state.modelEditor = { route, providerId, modelId, step: 'connection' };
    $('models-overview').hidden = true;
    $('model-add-choices').hidden = true;
    $('provider-editor').hidden = false;
    const presets = (state.providerSettings?.presets || []).filter(
      (/** @type {JsonRecord} */ preset) =>
        preset.provider_id !== 'chatgpt_subscription' &&
        preset.provider_id !== CLAUDE_RUNTIME_PRESET &&
        (preset.provider_id === 'custom' || (route === 'local' ? preset.mode === 'local' : preset.mode !== 'local')),
    );
    $('provider-preset').innerHTML = presets
      .map(
        (/** @type {JsonRecord} */ preset) =>
          `<option value="${escapeHtml(preset.provider_id)}">${escapeHtml(preset.name)}</option>`,
      )
      .join('');
    $('provider-preset').disabled = Boolean(provider);
    if (provider) $('provider-preset').value = provider.preset_id || 'custom';
    $('provider-route-help').textContent =
      route === 'local'
        ? 'Start your model server first. Sylvia connects to it; it does not download or start models.'
        : 'Choose your API service. Its usual address is filled in for you.';
    $('detect-local-providers-btn').hidden = route !== 'local';
    $('local-provider-detection-status').textContent = '';
    $('provider-editor-title').textContent = modelId ? 'Model settings' : 'Add a model';
    $('save-provider-btn').textContent = modelId ? 'Save model changes' : 'Add model';
    $('provider-editor-context').textContent = provider
      ? `Using ${provider.name || provider.provider_id}. Connection settings are shared by its models.`
      : '';
    $('provider-continue-btn').textContent = modelId ? 'Continue to model settings' : 'Find models';
    $('provider-model-advanced').open = false;
    $('provider-manual-model').open = Boolean(modelId);
    $('provider-manual-heading').textContent = modelId ? 'Model identity and name' : 'Can’t find your model?';
    $('provider-discovery-tools').hidden = Boolean(modelId);
    $('provider-validation-report').hidden = true;
    $('provider-settings-status').textContent = '';
    renderSelectedProviderPreset();
    showModelEditorStep(provider ? 'model' : 'connection');
    if (provider && !modelId) void discoverSelectedProviderModels();
  }
  /** @param {string} step */
  function showModelEditorStep(step) {
    state.modelEditor.step = step;
    $('provider-connection-step').hidden = step !== 'connection';
    $('provider-model-step').hidden = step !== 'model';
    (step === 'connection'
      ? $('provider-display-name')
      : state.modelEditor.modelId
        ? $('provider-model-name')
        : $('provider-model-search')
    ).focus();
  }
  async function continueModelConnection() {
    if (state.modelEditor.modelId) {
      showModelEditorStep('model');
    } else if (await discoverSelectedProviderModels()) {
      showModelEditorStep('model');
    }
  }
  function useExistingModelConnection() {
    const provider = state.providerSettings?.configured?.find(
      (/** @type {JsonRecord} */ item) => item.provider_id === $('model-existing-provider').value,
    );
    if (provider) beginModelConnection(provider.mode === 'local' ? 'local' : 'api', provider.provider_id);
  }
  // Model rows use their own identities, including when a connection has several saved models.
  // Ollama's models: Sylvia asks Ollama for the context window, sized for each campaign up to the model's
  // maximum, or the one set in Advanced model settings (D33).
  /** @param {JsonRecord} provider @param {JsonRecord} model @param {ProviderCapacity} capacity */
  function ollamaWindowDetail(provider, model, capacity) {
    if (provider.preset_id !== 'ollama' || (model.transport || 'chat_completions') !== 'chat_completions') return '';
    if (capacity.configured !== null) return `${formatTokenCapacity(capacity.configured)} context, asked of Ollama`;
    return capacity.declared !== null
      ? `Context sized by Sylvia for each campaign, up to ${formatTokenCapacity(capacity.declared)}`
      : 'Context sized by Sylvia for each campaign';
  }

  // A saved connection that can't answer until the player signs in or gives a new key: its service
  // refused the last request (the owner keeps that), or its account says nobody is signed in.
  /** @param {JsonRecord} provider @returns {{ says: string, button: string } | null} */
  function signInNeeded(provider) {
    /** @type {Record<string, string>} */
    const accounts = { chatgpt_subscription: 'ChatGPT', [CLAUDE_RUNTIME_PRESET]: 'Claude' };
    const account = accounts[provider.preset_id];
    if (account && state.signedOutAccounts.has(provider.provider_id))
      return { says: provider.signed_out_mark, button: `Sign in to ${account}` };
    if (!provider.sign_in_refused) return null;
    const key = provider.credential_configured ? 'Enter a new key' : 'Enter a key';
    return { says: provider.sign_in_refused.mark, button: account ? 'Sign in again' : key };
  }
  /** @param {string} providerId @returns {JsonRecord | undefined} */
  function savedConnection(providerId) {
    return state.providerSettings?.configured?.find(
      (/** @type {JsonRecord} */ item) => item.provider_id === providerId,
    );
  }
  // What an account just said about being signed in, for its saved connection's mark in Models. The
  // owner drops a refusal once the account is signed out, so the saved marks are read again then.
  /** @param {string} providerId @param {JsonRecord} status */
  async function noteAccountStatus(providerId, status) {
    if (typeof status.signed_in !== 'boolean') return;
    if (status.signed_in) state.signedOutAccounts.delete(providerId);
    else state.signedOutAccounts.add(providerId);
    const saved = savedConnection(providerId);
    if (saved?.sign_in_refused && !status.signed_in) await refreshProviderSettings();
    else if (saved) renderConfiguredProviders();
  }
  // Whether an account that says it is signed in had that sign-in refused.
  /** @param {string} providerId @param {JsonRecord | null} status */
  function accountRefused(providerId, status) {
    return Boolean(status?.signed_in && savedConnection(providerId)?.sign_in_refused);
  }
  // Opening Models reads the marks again and asks each saved subscription whether anyone is signed
  // in. The question goes to the account's own program on this computer; it never calls a model.
  async function refreshSignInMarks() {
    await refreshProviderSettings();
    const saved = new Set((state.providerSettings?.configured || []).map((/** @type {JsonRecord} */ p) => p.preset_id));
    const ask = async (
      /** @type {string} */ id,
      /** @type {((action: string) => Promise<JsonRecord>) | undefined} */ read,
    ) => {
      if (!saved.has(id) || !read) return;
      try {
        const status = await read('status');
        // The Claude page shows the last answer, so the way there from the mark leads to its sign-in.
        if (id === CLAUDE_RUNTIME_PRESET && !claudeRequestBusy) claudeAccountStatus = status;
        await noteAccountStatus(id, status);
      } catch {
        /* An account that can't be asked keeps the mark it has; its own page says what is wrong. */
      }
    };
    await Promise.all([
      ask('chatgpt_subscription', state.bridge?.chatgpt_connection),
      ask(CLAUDE_RUNTIME_PRESET, state.bridge?.claude_connection),
    ]);
  }

  function renderConfiguredProviders() {
    const list = $('configured-provider-list');
    const configured = (state.providerSettings && state.providerSettings.configured) || [];
    if (!configured.length) {
      list.textContent = 'No models saved. Add a model to get started.';
      return;
    }
    list.innerHTML = configured
      .map((/** @type {JsonRecord} */ provider) => {
        const needsSignIn = signInNeeded(provider);
        const models = (provider.models || [])
          .map((/** @type {JsonRecord} */ model) => {
            const name = model.name || model.id;
            const capacity = normalizeProviderCapacity(model);
            const isDefault =
              state.providerSettings.default_model?.provider_id === provider.provider_id &&
              state.providerSettings.default_model?.model_id === model.canonical_id;
            const detail =
              ollamaWindowDetail(provider, model, capacity) ||
              (capacity.effective === null
                ? 'Context limit not set'
                : `${formatTokenCapacity(capacity.effective)} context${capacity.effectiveSource === 'legacy_unverified' ? ' · unverified limit' : ''}`);
            return (
              `<div class="saved-model-row"><div><strong>${escapeHtml(name)}</strong>` +
              `${isDefault ? '<span class="model-default-label">Default for new chats</span>' : ''}` +
              `<div class="configured-provider-meta">${needsSignIn ? 'Can’t be used yet' : 'Saved'} · ${escapeHtml(detail)}</div></div>` +
              `<button class="btn btn-secondary btn-sm" type="button" data-edit-model="${escapeHtml(model.id)}" ` +
              `data-model-provider="${escapeHtml(provider.provider_id)}" aria-label="Settings for ${escapeHtml(name)}">Model settings</button></div>`
            );
          })
          .join('');
        return (
          `<section class="saved-model-connection"><div class="models-section-heading">` +
          `<h4>${escapeHtml(provider.name || provider.provider_id)}</h4>` +
          `<details class="connection-actions"><summary>Connection</summary>` +
          `<div class="provider-actions"><button class="btn btn-secondary btn-sm" type="button" ` +
          `data-add-provider="${escapeHtml(provider.provider_id)}">Add another model</button>` +
          `<button class="btn btn-secondary btn-sm" type="button" data-edit-provider="${escapeHtml(provider.provider_id)}">Connection settings</button>` +
          `<button class="btn btn-danger btn-sm" type="button" data-remove-provider="${escapeHtml(provider.provider_id)}">Remove connection and its models</button>` +
          `</div></details></div>` +
          (needsSignIn
            ? `<p class="settings-note settings-note-warn" role="status">${escapeHtml(needsSignIn.says)}</p>` +
              `<div class="provider-actions connection-sign-in"><button class="btn btn-primary btn-sm" type="button" ` +
              `data-edit-provider="${escapeHtml(provider.provider_id)}">${escapeHtml(needsSignIn.button)}</button></div>`
            : '') +
          (provider.credential_error
            ? `<p class="settings-note settings-note-warn" role="status">${escapeHtml(provider.credential_error)}</p>`
            : '') +
          (provider.unreadable_models || [])
            .map(
              (/** @type {JsonRecord} */ model) =>
                `<p class="settings-note settings-note-warn" role="status">${escapeHtml(model.message)}</p>`,
            )
            .join('') +
          `${models || (provider.unreadable_models?.length ? '' : '<p>No saved models on this connection.</p>')}</section>`
        );
      })
      .join('');
  }
  /** @param {unknown} value */
  function positiveIntegerOrNull(value) {
    const parsed = Number(value);
    return Number.isInteger(parsed) && parsed > 0 ? parsed : null;
  }
  /** @param {unknown} value */
  function formatTokenCapacity(value) {
    const number = positiveIntegerOrNull(value);
    return number === null ? 'Unknown' : `${number.toLocaleString()} tokens`;
  }
  /** @param {unknown} value */
  function formatAuditTime(value) {
    const timestamp = typeof value === 'string' ? new Date(value) : null;
    if (!timestamp || Number.isNaN(timestamp.getTime())) return 'time unavailable';
    return timestamp.toLocaleString();
  }
  /** @param {string} source */
  function contextSourceLabel(source) {
    /** @type {Record<string, string>} */
    const labels = {
      runtime_reported: 'Reported by the running model server',
      user_configured: 'Configured by you',
      provider_metadata: 'Reported by the model service',
      model_catalog: 'Maximum listed in the model catalog',
      legacy_unverified: 'Saved limit has not been verified',
      unknown: 'Not reported',
    };
    return labels[source] || labels.unknown;
  }
  /** @param {JsonRecord | null} [model] */
  function normalizeProviderCapacity(model = null) {
    /** @type {JsonRecord} */
    const source = model || {};
    const hasDistinctFacts = [
      'declared_context_window',
      'runtime_context_window',
      'configured_context_window',
      'effective_context_window',
    ].some((key) => Object.prototype.hasOwnProperty.call(source, key));
    const projectedEffectiveSource =
      typeof source.effective_context_source === 'string'
        ? source.effective_context_source
        : source.context_window_source;
    const legacy =
      projectedEffectiveSource === 'legacy_unverified'
        ? positiveIntegerOrNull(source.effective_context_window ?? source.context_window)
        : !hasDistinctFacts
          ? positiveIntegerOrNull(source.context_window)
          : null;
    const declared = positiveIntegerOrNull(source.declared_context_window);
    const runtime = positiveIntegerOrNull(source.runtime_context_window);
    const configured = positiveIntegerOrNull(source.configured_context_window);
    const candidates = [];
    if (runtime !== null) candidates.push([runtime, source.runtime_context_source || 'unknown']);
    if (configured !== null) candidates.push([configured, 'user_configured']);
    if (candidates.length === 0 && legacy !== null) {
      candidates.push([legacy, 'legacy_unverified']);
    }
    let effective = null;
    let effectiveSource = 'unknown';
    if (candidates.length) {
      [effective, effectiveSource] = candidates.reduce((smallest, item) => (item[0] < smallest[0] ? item : smallest));
      if (declared !== null && declared < effective) {
        effective = declared;
        effectiveSource = source.declared_context_source || 'model_catalog';
      }
    }
    return {
      declared,
      declaredSource: declared === null ? 'unknown' : source.declared_context_source || 'unknown',
      runtime,
      runtimeSource: runtime === null ? 'unknown' : source.runtime_context_source || 'unknown',
      configured,
      effective,
      effectiveSource,
      observedAt: typeof source.context_observed_at === 'string' ? source.context_observed_at : null,
      declaredObservedAt:
        typeof source.declared_context_observed_at === 'string'
          ? source.declared_context_observed_at
          : typeof source.context_observed_at === 'string'
            ? source.context_observed_at
            : null,
      runtimeObservedAt:
        typeof source.runtime_context_observed_at === 'string'
          ? source.runtime_context_observed_at
          : typeof source.context_observed_at === 'string'
            ? source.context_observed_at
            : null,
      configuredObservedAt:
        typeof source.configured_context_observed_at === 'string' ? source.configured_context_observed_at : null,
      legacy,
      configuredRuntimeMismatch: configured !== null && runtime !== null && configured > runtime,
      configuredDeclaredMismatch: configured !== null && declared !== null && configured > declared,
    };
  }
  /** @param {JsonRecord | null} [model] */
  function renderProviderCapacity(model = undefined) {
    if (model !== undefined) state.providerCapacity = normalizeProviderCapacity(model);
    if (!state.providerCapacity) state.providerCapacity = normalizeProviderCapacity();
    const capacity = state.providerCapacity;
    $('provider-context-summary').textContent =
      capacity.effective !== null
        ? `Context available to Sylvia: ${formatTokenCapacity(capacity.effective)}${capacity.effectiveSource === 'legacy_unverified' ? ' (unverified saved limit)' : ''}.`
        : 'No context limit is known for this model, so a campaign’s first turn may be refused. ' +
          'Enter one in Advanced model settings, Optional Sylvia cap.';
    // A server that reports only a model maximum: offer that number as the cap, for the person to confirm by
    // saving. Sylvia still does not take a reported maximum as the loaded limit by itself.
    const offer =
      capacity.effective === null &&
      capacity.declared !== null &&
      capacity.runtime === null &&
      capacity.configured === null;
    $('provider-declared-offer').hidden = !offer;
    if (offer) {
      $('provider-declared-offer-text').textContent =
        `The server reports a maximum of ${formatTokenCapacity(capacity.declared)}. ` +
        'If it runs the model at that size, use it as Sylvia’s cap, then save.';
      $('provider-use-declared-context').textContent = `Use ${formatTokenCapacity(capacity.declared)} as the cap`;
    }
    $('provider-declared-context').textContent = formatTokenCapacity(capacity.declared);
    $('provider-declared-context-source').textContent =
      contextSourceLabel(capacity.declaredSource) +
      (capacity.declaredObservedAt ? ` · observed ${formatAuditTime(capacity.declaredObservedAt)}` : '');
    $('provider-runtime-context').textContent = formatTokenCapacity(capacity.runtime);
    $('provider-runtime-context-source').textContent =
      contextSourceLabel(capacity.runtimeSource) +
      (capacity.runtimeObservedAt ? ` · observed ${formatAuditTime(capacity.runtimeObservedAt)}` : '');
    $('provider-configured-context-source').textContent =
      capacity.configured === null
        ? 'Optional. Set a lower limit for Sylvia; increasing this value cannot raise the server’s limit.'
        : `Configured by you${
            capacity.configuredObservedAt ? ` · ${formatAuditTime(capacity.configuredObservedAt)}` : ' · unsaved change'
          }. ` + 'Increasing this value cannot raise the server’s limit.';
    $('provider-effective-context').textContent = formatTokenCapacity(capacity.effective);
    $('provider-effective-context-source').textContent = contextSourceLabel(capacity.effectiveSource);

    const badge = $('provider-capacity-state');
    /** @type {Record<string, string>} */
    const states = {
      runtime_reported: 'Detected',
      provider_metadata: 'Metadata',
      user_configured: 'Configured',
      model_catalog: 'Catalog-limited',
      legacy_unverified: 'Unverified',
      unknown: 'Unknown',
    };
    badge.textContent = states[capacity.effectiveSource] || 'Unknown';
    badge.dataset.source = capacity.effectiveSource;

    const warnings = [];
    if (capacity.configuredRuntimeMismatch) {
      warnings.push(
        `Your ${formatTokenCapacity(capacity.configured)} Sylvia cap exceeds the ` +
          `${formatTokenCapacity(capacity.runtime)} loaded runtime. Sylvia uses the smaller runtime ` +
          'capacity. Increase context in the local server, then refresh models and context.',
      );
    } else if (capacity.configuredDeclaredMismatch) {
      warnings.push(
        `Your ${formatTokenCapacity(capacity.configured)} Sylvia cap exceeds the model maximum ` +
          `reported as ${formatTokenCapacity(capacity.declared)}. Sylvia uses the smaller maximum.`,
      );
    } else if (capacity.legacy !== null) {
      warnings.push(
        'This saved limit has not been verified. Refresh models and context, or enter a ' +
          'limit that your server supports.',
      );
    } else if (capacity.runtime === null && capacity.configured !== null) {
      warnings.push(
        'The provider did not report its loaded runtime. Sylvia can use your explicit cap, but this ' +
          'setting does not enlarge the context allocated by the local server.',
      );
    } else if (capacity.runtime === null && capacity.declared !== null) {
      warnings.push(
        'A model maximum is not proof of the context currently allocated by the server. Refresh ' +
          'runtime metadata or enter a deliberate lower operating cap.',
      );
    } else if (capacity.effective === null) {
      warnings.push('The context limit was not reported. The provider will check request capacity.');
    }
    const output = providerEffectiveOutput();
    const metadata = state.providerModelMetadata;
    $('provider-output-limit').placeholder = metadata?.declared_max_output_tokens
      ? `Automatic: ${formatTokenCapacity(metadata.declared_max_output_tokens)}`
      : 'Automatic';
    $('provider-output-summary').textContent = output
      ? `Reply limit: ${formatTokenCapacity(output)}. ` +
        (metadata?.declared_max_output_tokens
          ? `Model maximum: ${formatTokenCapacity(metadata.declared_max_output_tokens)}.`
          : 'Model maximum not reported.')
      : 'Model maximum not reported. Sylvia uses an automatic reply allowance.';
    $('provider-defaults-source').textContent = metadata?.documented_source
      ? `Documented defaults checked ${metadata.documented_at}. Account access is verified separately.`
      : '';
    const requestedOutput = positiveIntegerOrNull($('provider-output-limit').value);
    if (
      requestedOutput &&
      metadata?.declared_max_output_tokens &&
      requestedOutput > metadata.declared_max_output_tokens
    ) {
      warnings.push('Your reply cap exceeds the model maximum. Sylvia uses the smaller model maximum.');
    }
    if (output !== null && capacity.effective !== null && output > capacity.effective) {
      warnings.push('Output token limit cannot exceed the effective context capacity.');
    }
    const warning = $('provider-capacity-warning');
    warning.textContent = warnings.join(' ');
    warning.hidden = warnings.length === 0;
  }
  // A blank override uses this exact model's known maximum, never another model's allowance.
  function providerEffectiveOutput() {
    const configured = positiveIntegerOrNull($('provider-output-limit').value);
    const declared = positiveIntegerOrNull(state.providerModelMetadata?.declared_max_output_tokens);
    return configured && declared ? Math.min(configured, declared) : configured || declared;
  }
  function updateConfiguredProviderCapacity() {
    const configured = positiveIntegerOrNull($('provider-context-window').value);
    state.providerCapacity = normalizeProviderCapacity({
      declared_context_window: state.providerCapacity && state.providerCapacity.declared,
      declared_context_source: state.providerCapacity && state.providerCapacity.declaredSource,
      runtime_context_window: state.providerCapacity && state.providerCapacity.runtime,
      runtime_context_source: state.providerCapacity && state.providerCapacity.runtimeSource,
      configured_context_window: configured,
      context_observed_at: state.providerCapacity && state.providerCapacity.observedAt,
      declared_context_observed_at: state.providerCapacity && state.providerCapacity.declaredObservedAt,
      runtime_context_observed_at: state.providerCapacity && state.providerCapacity.runtimeObservedAt,
      configured_context_observed_at: null,
    });
    renderProviderCapacity();
  }
  function clearStaleDiscoveredProviderCapacity() {
    const modelId = $('provider-model-id').value.trim();
    if (state.providerModelMetadata?.id === modelId) return;
    if ($('provider-model-name').value === state.providerModelMetadata?.name) $('provider-model-name').value = '';
    $('provider-context-window').value = '';
    $('provider-output-limit').value = '';
    $('provider-builder-output-limit').value = '';
    state.providerModelMetadata = null;
    renderProviderCapacity(null);
    const defaults = state.providerSettings?.model_defaults?.find(
      (/** @type {JsonRecord} */ model) => model.preset_id === $('provider-preset').value && model.id === modelId,
    );
    if (defaults) applyDiscoveredProviderModel(defaults, null, null);
  }
  function renderSelectedProviderPreset() {
    const settings = state.providerSettings;
    if (!settings) return;
    const providerId = $('provider-preset').value;
    const preset = (settings.presets || []).find((/** @type {JsonRecord} */ item) => item.provider_id === providerId);
    const configured = (settings.configured || []).find(
      (/** @type {JsonRecord} */ item) =>
        item.provider_id === (state.modelEditor.providerId || (providerId !== 'custom' ? providerId : null)),
    );
    if (!preset) return;
    $('provider-setup-hint').textContent = preset.setup_hint || preset.launch_hint || '';
    $('provider-setup-btn').hidden = !preset.setup_url;
    $('provider-setup-btn').textContent = preset.mode === 'local' ? 'Server setup guide' : 'API key and setup';
    if (configured) {
      state.modelEditor.providerId = configured.provider_id;
      $('provider-editor-context').textContent =
        `Using ${configured.name || configured.provider_id}. Connection settings are shared by its models. Leave the API key blank to keep it.`;
    } else {
      $('provider-editor-context').textContent = '';
    }
    $('provider-display-name').value = (configured && configured.name) || preset.name || '';
    $('provider-endpoint').value = (configured && configured.base_url) || preset.base_url || '';
    $('provider-endpoint').readOnly = !preset.endpoint_editable;
    renderProviderDataDisclosure(preset);
    $('provider-credential').value = '';
    $('provider-credential-optional').textContent = preset.credential_required ? '' : '(optional)';
    const model = configured?.models?.find((/** @type {JsonRecord} */ item) => item.id === state.modelEditor.modelId);
    state.providerModelMetadata = model || null;
    $('provider-model-id').value = (model && model.id) || '';
    $('provider-model-id').readOnly = Boolean(state.modelEditor.modelId);
    $('provider-model-name').value = (model && model.name) || '';
    $('provider-context-window').value = (model && model.configured_context_window) || '';
    $('provider-output-limit').value = model
      ? (Object.hasOwn(model, 'configured_output_tokens') ? model.configured_output_tokens : model.max_output_tokens) ||
        ''
      : '';
    $('provider-builder-output-limit').value = (model && model.builder_output_tokens) || '';
    $('provider-transport').value = (model && model.transport) || preset.default_transport || 'chat_completions';
    $('provider-headers').value = '';
    state.providerDiscovery = { offset: 0, total: 0, hasMore: false, models: [] };
    renderDiscoveredProviderModels();
    renderProviderCapacity(model || null);
  }
  /** @param {JsonRecord} preset */
  function renderProviderDataDisclosure(preset) {
    const disclosure = $('provider-data-disclosure');
    if (preset.mode === 'local') {
      disclosure.textContent =
        'Messages and relevant campaign or Builder content go to the server address above. ' +
        'An address on another computer sends that content off this computer. Check your server settings: ' +
        'a local server may also use a cloud service.';
      return;
    }
    const policy =
      preset.provider_id === 'gemini'
        ? " Google's data terms differ between unpaid and paid Gemini API use. Check the terms for your project."
        : preset.provider_id === 'openrouter'
          ? ' OpenRouter and the model providers it routes to have their own data policies. Check your routing and privacy settings.'
          : " Check the service's data use and retention terms for your plan and settings.";
    disclosure.textContent =
      `This ${preset.name || 'model service'} connection sends messages and relevant campaign or Builder content to its configured server address.` +
      policy;
  }
  // The owner chooses a fixed official page; no URL from model content is opened.
  async function openProviderSetup() {
    if (!state.bridge?.open_provider_setup) return;
    const editor = state.modelEditor;
    try {
      const result = await state.bridge.open_provider_setup($('provider-preset').value);
      if (editor !== state.modelEditor) return;
      $('provider-settings-status').textContent = result.opened
        ? 'Service setup opened in your browser. Return here when ready.'
        : `Could not open your browser. Visit ${result.url}`;
    } catch {
      if (editor === state.modelEditor)
        $('provider-settings-status').textContent = 'Could not open the service setup page.';
    }
  }
  let chatgptRequestBusy = false;
  let chatgptPageVisible = false;
  /** @type {any} */
  let chatgptStatusTimer = null;
  /** @type {JsonRecord} */
  let chatgptAccountStatus = {};
  function chatgptAccountSnapshot() {
    return chatgptAccountStatus;
  }
  // The exact advertised model supplies automatic facts; saved explicit overrides remain separate.
  function selectedChatGPTFacts() {
    const id = $('chatgpt-model-choice').value;
    const saved = state.providerSettings?.configured
      ?.find((/** @type {JsonRecord} */ item) => item.preset_id === 'chatgpt_subscription')
      ?.models?.find((/** @type {JsonRecord} */ item) => item.id === id);
    const discovered = chatgptAccountStatus.models?.find((/** @type {JsonRecord} */ item) => item.id === id);
    return {
      saved,
      context: discovered?.runtime_context_window || saved?.runtime_context_window,
      output: discovered?.output_reference_tokens || saved?.declared_max_output_tokens,
    };
  }
  function renderChatGPTCapacity() {
    const facts = selectedChatGPTFacts();
    const context = positiveIntegerOrNull($('chatgpt-model-context').value);
    const output = positiveIntegerOrNull($('chatgpt-model-output').value);
    $('chatgpt-model-context').placeholder = facts.context
      ? `Automatic: ${formatTokenCapacity(facts.context)}`
      : 'Managed by ChatGPT';
    $('chatgpt-model-output').placeholder = facts.output
      ? `Automatic: ${formatTokenCapacity(facts.output)}`
      : 'Managed by ChatGPT';
    $('chatgpt-automatic-limits-btn').hidden = !facts.context && !facts.output;
    $('chatgpt-model-summary').textContent = !$('chatgpt-model-choice').value
      ? ''
      : `Context allowance: ${context ? formatTokenCapacity(context) : facts.context ? `automatic (${formatTokenCapacity(facts.context)})` : 'unknown'}. ` +
        `Model output reference: ${formatTokenCapacity(output || facts.output)}. ChatGPT manages the reply budget.`;
  }
  function selectChatGPTModel() {
    const { saved } = selectedChatGPTFacts();
    $('chatgpt-model-heading').textContent = saved ? '2. Model settings' : '2. Add a model';
    /** @type {Element} */ (document.querySelector('[data-chatgpt-action="add_model"]')).textContent = saved
      ? 'Save model changes'
      : 'Add model';
    $('chatgpt-model-context').value = saved?.configured_context_window || '';
    $('chatgpt-model-output').value = saved
      ? (Object.hasOwn(saved, 'configured_output_tokens') ? saved.configured_output_tokens : saved.max_output_tokens) ||
        ''
      : '';
    renderChatGPTCapacity();
    $('chatgpt-model-status').textContent = '';
  }
  // Sign-in polling is confined to this page and stops when consent finishes or the page closes.
  /** @param {string} action */
  async function updateChatGPTConnection(action) {
    const status = $(action === 'add_model' ? 'chatgpt-model-status' : 'chatgpt-connection-status');
    if (action === 'add_model') {
      if (!$('chatgpt-model-choice').value) {
        status.textContent = 'Choose a model first.';
        $('chatgpt-model-choice').focus();
        return;
      }
      const fields = ['chatgpt-model-context', 'chatgpt-model-output'];
      const invalid = fields.find((id) => $(id).value.trim() && !positiveIntegerOrNull($(id).value));
      if (invalid) {
        status.textContent = 'Enter a positive whole number or leave the field empty for automatic limits.';
        $('chatgpt-model-advanced').open = true;
        $(invalid).focus();
        return;
      }
    }
    const buttons = [...document.querySelectorAll('[data-chatgpt-action]')];
    if (chatgptRequestBusy) return;
    chatgptRequestBusy = true;
    let refreshPendingLogin = false;
    clearTimeout(chatgptStatusTimer);
    // A status read while sign-in waits keeps the waiting instruction and the buttons as they
    // are, so the 1.5-second poll doesn't flash "Connecting…" over it.
    const waitingRead = action === 'status' && chatgptAccountStatus.login_pending === true;
    if (!waitingRead) {
      buttons.forEach((button) => {
        button.disabled = true;
      });
      status.textContent = 'Connecting…';
    }
    try {
      const model =
        action === 'add_model'
          ? {
              id: $('chatgpt-model-choice').value,
              context_window: positiveIntegerOrNull($('chatgpt-model-context').value),
              max_output_tokens: positiveIntegerOrNull($('chatgpt-model-output').value),
            }
          : null;
      let result = await state.bridge.chatgpt_connection(action, model);
      refreshPendingLogin = Boolean(result.login_pending);
      if (result.signed_in && !result.models) {
        result = { ...result, ...(await state.bridge.chatgpt_connection('models')) };
      }
      if (result.saved_models_refreshed) {
        // Saved models just learned new effort or speed options from the runtime's list.
        await refreshProviderSettings();
        await refreshModelChoices();
      }
      chatgptAccountStatus = result;
      await noteAccountStatus('chatgpt_subscription', result);
      const refused = accountRefused('chatgpt_subscription', result);
      $('chatgpt-model-card').hidden = !result.signed_in;
      $('chatgpt-signin-step').textContent = refused
        ? '1. Sign in to ChatGPT again'
        : result.signed_in
          ? '1. ChatGPT connected'
          : result.login_pending
            ? '1. Finish sign-in in your browser'
            : '1. Connect ChatGPT';
      if (Array.isArray(result.models)) {
        const pendingModel = state.pendingChatGPTModelId;
        const previous = pendingModel !== null ? pendingModel : $('chatgpt-model-choice').value;
        $('chatgpt-model-choice').innerHTML =
          '<option value="">Choose a model</option>' +
          result.models
            .map(
              (/** @type {JsonRecord} */ item) =>
                `<option value="${escapeHtml(item.id)}"` +
                `${item.unavailable_reason ? ' disabled' : ''}>` +
                `${escapeHtml(item.name || item.id)}` +
                `${item.unavailable_reason ? ` · ${escapeHtml(item.unavailable_reason)}` : ''}</option>`,
            )
            .join('');
        $('chatgpt-model-choice').value = previous;
        if (pendingModel !== null) {
          state.pendingChatGPTModelId = null;
          selectChatGPTModel();
          $('chatgpt-model-advanced').open = false;
        }
        renderChatGPTCapacity();
      }
      if (result.saved_model) {
        await refreshProviderSettings();
        await refreshModelChoices();
        const saved = state.modelChoices.find(
          (/** @type {SavedChoice} */ choice) => choice.model_id === result.saved_model,
        );
        showModelsOverview({
          provider_id: saved?.provider_id,
          canonical_model_id: result.saved_model,
          name: saved?.model_name || 'Model',
        });
        status.textContent = 'Model saved.';
      } else if (result.login_pending) {
        status.textContent = 'Finish sign-in in your browser. This page will update automatically.';
      } else if (refused) {
        const { says } = savedConnection('chatgpt_subscription')?.sign_in_refused || {};
        status.textContent = `${says} Sign in again.${result.email ? ` You were signed in as ${result.email}.` : ''}`;
      } else if (result.signed_in) {
        status.textContent = `Signed in${result.email ? ` as ${result.email}` : ''}.`;
      } else {
        status.textContent = result.login_failed ? 'Sign-in did not complete. Try again.' : 'Signed out.';
      }
    } catch (error) {
      refreshPendingLogin = false;
      status.textContent = ownerErrorText(error) || 'ChatGPT connection unavailable.';
    } finally {
      buttons.forEach((button) => {
        button.disabled = false;
      });
      buttons.forEach((button) => {
        const kind = button.dataset.chatgptAction;
        if (kind === 'cancel') button.hidden = !chatgptAccountStatus.login_pending;
        if (kind === 'logout') button.hidden = !chatgptAccountStatus.signed_in;
        if (kind === 'login') {
          const refused = accountRefused('chatgpt_subscription', chatgptAccountStatus);
          button.hidden = Boolean(chatgptAccountStatus.login_pending || (chatgptAccountStatus.signed_in && !refused));
          button.textContent = refused ? 'Sign in again with ChatGPT' : 'Sign in with ChatGPT';
        }
      });
      chatgptRequestBusy = false;
      if (chatgptPageVisible && refreshPendingLogin) {
        chatgptStatusTimer = setTimeout(() => void updateChatGPTConnection('status'), 1500);
      }
    }
  }
  const CLAUDE_RUNTIME_PRESET = 'claude_runtime';
  let claudeRequestBusy = false;
  let claudePageVisible = false;
  /** @type {any} */
  let claudeStatusTimer = null;
  /** @type {JsonRecord | null} */
  let claudeAccountStatus = null;
  let claudeInstallOutcome = false;
  function claudeAccountSnapshot() {
    return claudeAccountStatus || {};
  }
  // The Accounts page shows one subscription flow at a time. Opening the Claude view never starts
  // Claude Code; only its buttons do, plus the read-only poll while a download or sign-in is unfinished.
  /** @param {string} view */
  function showAccountView(view) {
    if (view !== 'chatgpt' && view !== 'claude') return;
    state.accountView = view;
    if (!$('settings-panel-accounts').hidden) showSettingsTab('accounts');
  }
  function renderAccountView() {
    document
      .querySelectorAll('[data-account-view]')
      .forEach((button) =>
        button.setAttribute('aria-pressed', button.dataset.accountView === state.accountView ? 'true' : 'false'),
      );
    document.querySelectorAll('[data-account-panel]').forEach((panel) => {
      panel.hidden = panel.dataset.accountPanel !== state.accountView;
    });
    if (state.accountView === 'claude' && state.pendingClaudeModel) {
      $('claude-model-id').value = state.pendingClaudeModel.id || '';
      $('claude-model-context').value = state.pendingClaudeModel.context_window || '';
      $('claude-model-advanced').open = false;
      state.pendingClaudeModel = null;
      selectClaudeModel();
    }
  }
  function resumeClaudeConnection() {
    renderClaudeStatus(claudeAccountStatus);
    if (claudeAccountStatus?.login_pending || claudeInstalling(claudeAccountStatus))
      void updateClaudeConnection('status');
  }
  /** @param {string} id */
  function savedClaudeModel(id) {
    return state.providerSettings?.configured
      ?.find((/** @type {JsonRecord} */ item) => item.preset_id === CLAUDE_RUNTIME_PRESET)
      ?.models?.find((/** @type {JsonRecord} */ item) => item.id === id);
  }
  function selectClaudeModel() {
    const id = $('claude-model-id').value.trim();
    const saved = savedClaudeModel(id);
    $('claude-model-heading').textContent = saved ? '2. Model settings' : '2. Add a model';
    /** @type {Element} */ (document.querySelector('[data-claude-action="add_model"]')).textContent = saved
      ? 'Save model changes'
      : 'Add model';
    document
      .querySelectorAll('[data-claude-alias]')
      .forEach((button) => button.setAttribute('aria-pressed', button.dataset.claudeAlias === id ? 'true' : 'false'));
    $('claude-model-status').textContent = '';
  }
  /** @param {string | null | undefined} method */
  function claudeAuthLabel(method) {
    /** @type {Record<string, string>} */
    const labels = {
      'claude.ai': 'Claude account',
      claude_ai: 'Claude account',
      subscription: 'Claude account',
      console: 'Anthropic Console',
      api_key: 'API key',
      oauth_token: 'Long-lived token',
    };
    return method ? labels[method] || String(method) : 'Not reported';
  }
  // Billing is stated exactly as Claude Code reports it; Sylvia never chooses or changes it.
  /** @param {unknown} billing @returns {[string, boolean]} */
  function claudeBillingNote(billing) {
    if (billing === 'subscription')
      return [
        'Uses your Claude subscription. Your plan’s usage limits apply, ' +
          'and Sylvia never moves this account to API billing.',
        false,
      ];
    if (billing === 'api')
      return [
        'Sylvia’s copy of Claude Code is signed in with an Anthropic Console account, so usage is ' +
          'billed to that Console account, not a subscription. To use your subscription instead, sign in again here.',
        true,
      ];
    return ['Claude Code didn’t report how this sign-in is billed. Sign in again before relying on it.', true];
  }
  // True while Sylvia's own download of Claude Code is still running in the owner.
  /** @param {JsonRecord | null | undefined} result */
  function claudeInstalling(result) {
    return ['checking', 'downloading', 'verifying'].includes(result?.install?.state);
  }
  /** @param {JsonRecord} install */
  function claudeInstallLine(install) {
    const megabytes = (/** @type {unknown} */ value) => Math.round((Number(value) || 0) / 1048576);
    if (install.state === 'downloading') {
      return (
        `Downloading Claude Code${install.version ? ` ${install.version}` : ''} from Anthropic: ` +
        `${megabytes(install.received)} of ${megabytes(install.total)} MB. This page will update automatically.`
      );
    }
    return install.state === 'verifying'
      ? 'Checking that the download is Anthropic’s signed release…'
      : 'Asking Anthropic which version to install…';
  }
  // Renders the last explicit check; null means Claude Code has not been contacted yet.
  /** @param {any} result The last status, or null before Claude Code is first checked. */
  function renderClaudeStatus(result) {
    const checked = Boolean(result);
    const install = (checked && result.install) || {};
    const installing = claudeInstalling(result);
    const installed = checked && result.installed === true;
    const supported = installed && result.supported === true;
    const pending = supported && result.login_pending === true;
    const signedIn = supported && result.signed_in === true && !pending;
    const refused = signedIn && accountRefused(CLAUDE_RUNTIME_PRESET, result);
    $('claude-signin-step').textContent = !checked
      ? '1. Set up Claude Code'
      : installing
        ? '1. Installing Claude Code'
        : !installed
          ? '1. Install Claude Code'
          : !supported
            ? '1. Update Claude Code'
            : refused
              ? '1. Sign in to Claude again'
              : signedIn
                ? '1. Claude connected'
                : pending
                  ? '1. Finish sign-in in your browser'
                  : '1. Sign in to Claude';
    if (checked) {
      $('claude-connection-status').textContent = installing
        ? claudeInstallLine(install)
        : !installed
          ? 'Sylvia doesn’t have its copy of Claude Code yet.'
          : !supported
            ? `Sylvia’s copy of Claude Code${result.version ? ` (${result.version})` : ''} needs updating.`
            : refused
              ? `${savedConnection(CLAUDE_RUNTIME_PRESET)?.sign_in_refused.says} Sign in again.`
              : signedIn
                ? 'Claude Code is signed in.'
                : pending
                  ? 'Finish sign-in in your browser. This page will update automatically.'
                  : 'Claude Code is ready. Sign in to use your account.';
    }
    const progress = $('claude-install-progress');
    progress.hidden = !installing;
    if (install.state === 'downloading' && install.total > 0) {
      progress.max = install.total;
      progress.value = Math.min(install.received || 0, install.total);
    } else {
      progress.removeAttribute('value');
    }
    // A finished setup's result is shown until the next button press, then normal status returns.
    const outcome = claudeInstallOutcome && !installing && install.message;
    // While sign-in waits, the status line is the one instruction; the owner's own detail
    // would repeat it in other words.
    const detail = String(
      outcome || (checked && !pending && !refused && typeof result.message === 'string' ? result.message : ''),
    ).trim();
    $('claude-connection-detail').textContent = installing ? '' : detail;
    $('claude-connection-detail').hidden =
      installing || !detail || detail === $('claude-connection-status').textContent;
    $('claude-runtime-facts').hidden = !installed;
    if (installed) {
      $('claude-fact-version').textContent =
        (result.version || 'Version not reported') + (supported ? '' : ' · unsupported');
      $('claude-fact-version').title = result.executable || '';
      $('claude-fact-auth').textContent = signedIn
        ? claudeAuthLabel(result.auth_method)
        : pending
          ? 'Signing in…'
          : 'Not signed in';
      $('claude-fact-billing').textContent = !signedIn
        ? '—'
        : result.billing === 'subscription'
          ? 'Claude subscription'
          : result.billing === 'api'
            ? 'Anthropic Console API'
            : 'Not reported';
    }
    const [billingText, billingWarn] = claudeBillingNote(result?.billing);
    $('claude-billing-note').hidden = !signedIn;
    $('claude-billing-note').textContent = signedIn ? billingText : '';
    $('claude-billing-note').classList.toggle('settings-note-warn', signedIn && billingWarn);
    const statusButton = /** @type {Element} */ (document.querySelector('[data-claude-action="status"]'));
    statusButton.textContent = checked ? 'Check again' : 'Check Claude Code';
    statusButton.hidden = installing;
    statusButton.classList.toggle('btn-primary', !checked);
    statusButton.classList.toggle('btn-secondary', checked);
    // One button installs, updates an unsupported copy, or looks for a newer release.
    const installButton = /** @type {Element} */ (document.querySelector('[data-claude-action="install"]'));
    installButton.hidden = !checked || installing || pending;
    installButton.textContent = !installed
      ? 'Install Claude Code for Sylvia'
      : !supported
        ? 'Update Claude Code'
        : 'Check for a newer version';
    installButton.classList.toggle('btn-primary', !supported);
    installButton.classList.toggle('btn-secondary', supported);
    const [loginButton, consoleButton] = document.querySelectorAll('[data-claude-action="login"]');
    loginButton.hidden = !supported || pending || installing;
    loginButton.textContent = signedIn ? 'Sign in again with Claude Code' : 'Sign in with Claude Code';
    consoleButton.hidden = loginButton.hidden || signedIn;
    const cancelButton = /** @type {Element} */ (document.querySelector('[data-claude-action="cancel"]'));
    cancelButton.hidden = !pending && !['checking', 'downloading'].includes(install.state);
    cancelButton.textContent = pending ? 'Cancel sign-in' : 'Cancel download';
    /** @type {Element} */ (document.querySelector('[data-claude-action="logout"]')).hidden = !signedIn || installing;
    $('claude-terms-btn').hidden = !checked || supported;
    $('claude-install-help').hidden = !checked || supported;
    $('claude-login-help').hidden = !supported || signedIn || installing;
    $('claude-cancel-help').hidden = cancelButton.hidden;
    $('claude-signout-help').hidden = !signedIn;
    $('claude-model-card').hidden = !signedIn;
  }
  // Each call follows a button press on this page, or polls read-only status while a download or
  // sign-in is unfinished.
  /** @param {string} action @param {string | null} [account] */
  async function updateClaudeConnection(action, account = null) {
    const status = $(action === 'add_model' ? 'claude-model-status' : 'claude-connection-status');
    /** @type {JsonRecord} */
    const options = {};
    if (action === 'login' && account) options.account_type = account;
    if (action === 'add_model') {
      const id = $('claude-model-id').value.trim();
      if (!id) {
        status.textContent = 'Enter a Claude Code alias such as sonnet, or an exact model ID.';
        $('claude-model-id').focus();
        return;
      }
      if (!/^[A-Za-z0-9][A-Za-z0-9._:@/[\]-]*$/.test(id)) {
        status.textContent = 'A model ID has no spaces. Use an alias such as sonnet or the exact ID from Anthropic.';
        $('claude-model-id').focus();
        return;
      }
      const context = $('claude-model-context').value.trim();
      if (context && !positiveIntegerOrNull(context)) {
        status.textContent = 'Enter a positive whole number or leave the field empty.';
        $('claude-model-advanced').open = true;
        $('claude-model-context').focus();
        return;
      }
      options.model = { id, context_window: positiveIntegerOrNull(context), max_output_tokens: null };
    }
    if (claudeRequestBusy) return;
    claudeRequestBusy = true;
    clearTimeout(claudeStatusTimer);
    const buttons = [...document.querySelectorAll('[data-claude-action], #claude-terms-btn')];
    buttons.forEach((button) => {
      button.disabled = true;
    });
    const quietPoll =
      action === 'status' && (claudeAccountStatus?.login_pending || claudeInstalling(claudeAccountStatus));
    if (action === 'install') claudeInstallOutcome = true;
    else if (!quietPoll && action !== 'cancel') claudeInstallOutcome = false;
    if (!quietPoll) {
      status.textContent =
        action === 'status'
          ? 'Checking Claude Code…'
          : action === 'login'
            ? 'Starting sign-in…'
            : action === 'install'
              ? 'Starting setup…'
              : action === 'logout'
                ? 'Signing out…'
                : action === 'cancel'
                  ? 'Cancelling…'
                  : 'Saving…';
    }
    let pollAgain = false;
    try {
      if (!state.bridge?.claude_connection)
        throw new Error('Claude Code connection isn’t available in this copy of Sylvia.');
      const result = await state.bridge.claude_connection(action, Object.keys(options).length ? options : null);
      claudeAccountStatus = result;
      await noteAccountStatus(CLAUDE_RUNTIME_PRESET, result);
      pollAgain = Boolean(result.login_pending) || claudeInstalling(result);
      renderClaudeStatus(result);
      if (result.saved_model) {
        await refreshProviderSettings();
        await refreshModelChoices();
        const saved = state.modelChoices.find(
          (/** @type {SavedChoice} */ choice) => choice.model_id === result.saved_model,
        );
        showModelsOverview({
          provider_id: saved?.provider_id,
          canonical_model_id: result.saved_model,
          name: saved?.model_name || options.model?.id || 'Model',
        });
        status.textContent = 'Model saved.';
      } else if (action === 'add_model') {
        status.textContent = result.message || 'The model wasn’t saved.';
      } else if (action === 'cancel' && !result.login_pending && !result.signed_in && result.supported) {
        status.textContent = 'Sign-in cancelled.';
      }
    } catch (error) {
      pollAgain = false;
      status.textContent = ownerErrorText(error) || 'Claude Code connection unavailable.';
    } finally {
      buttons.forEach((button) => {
        button.disabled = false;
      });
      claudeRequestBusy = false;
      if (claudePageVisible && pollAgain) {
        claudeStatusTimer = setTimeout(() => void updateClaudeConnection('status'), 1500);
      }
    }
  }
  async function openClaudeTerms() {
    const status = $('claude-connection-detail');
    status.hidden = false;
    try {
      const result = await state.bridge.open_provider_setup(CLAUDE_RUNTIME_PRESET);
      status.textContent = result.opened
        ? 'Anthropic’s terms for Claude Code opened in your browser.'
        : `Could not open your browser. Visit ${result.url}`;
    } catch {
      status.textContent = 'Could not open your browser. Visit https://code.claude.com/docs/en/legal-and-compliance';
    }
  }
  async function refreshProviderSettings() {
    if (!state.bridge || !state.bridge.provider_settings) return;
    const status = $('models-action-status');
    try {
      state.providerSettings = await state.bridge.provider_settings();
      renderConfiguredProviders();
    } catch {
      state.providerSettings = null;
      status.textContent = 'Provider settings are unavailable.';
    }
  }
  /** @param {string} providerId */
  function editConfiguredProvider(providerId) {
    const configured = (state.providerSettings && state.providerSettings.configured) || [];
    const provider = configured.find((/** @type {JsonRecord} */ item) => item.provider_id === providerId);
    if (!provider) return;
    beginModelConnection(provider.mode === 'local' ? 'local' : 'api', provider.provider_id, provider.models?.[0]?.id);
    if (provider.preset_id === 'chatgpt_subscription' || provider.preset_id === CLAUDE_RUNTIME_PRESET) return;
    showModelEditorStep('connection');
    $('provider-settings-status').textContent =
      provider.credential_error ||
      (provider.header_count
        ? `${provider.header_count} private headers saved. Leave them blank to keep them.`
        : 'Editing this saved connection.');
  }
  function privateProviderHeaders() {
    /** @type {Record<string, string>} */
    const headers = {};
    $('provider-headers')
      .value.split(/\r?\n/)
      .forEach((/** @type {string} */ rawLine) => {
        const line = rawLine.trim();
        if (!line) return;
        const separator = line.indexOf(':');
        if (separator <= 0 || !line.slice(separator + 1).trim()) {
          throw new Error('Each advanced header must use Name: value');
        }
        headers[line.slice(0, separator).trim()] = line.slice(separator + 1).trim();
      });
    return headers;
  }
  /** @param {string} value @param {string} label @param {number} maximum */
  function requireTextLength(value, label, maximum) {
    const count = [...value].length;
    if (count > maximum) throw new Error(label + ' allows ' + maximum + ' characters; you entered ' + count + '.');
    return value;
  }
  /** @returns {JsonRecord} */
  function providerEditorCommand() {
    const presetId = $('provider-preset').value;
    const capacity = state.providerCapacity || normalizeProviderCapacity();
    const configuredContext = positiveIntegerOrNull($('provider-context-window').value);
    const outputLimit = positiveIntegerOrNull($('provider-output-limit').value);
    for (const id of ['provider-context-window', 'provider-output-limit', 'provider-builder-output-limit']) {
      if ($(id).value.trim() && !positiveIntegerOrNull($(id).value)) {
        throw new Error('Enter a positive whole number or leave the field empty for automatic limits.');
      }
    }
    return {
      provider_id: state.modelEditor.providerId || presetId,
      preset_id: presetId,
      display_name: requireTextLength($('provider-display-name').value.trim(), 'Connection name', 120),
      base_url: $('provider-endpoint').value.trim(),
      credential: $('provider-credential').value,
      model_id: $('provider-model-id').value.trim(),
      model_name: $('provider-model-name').value.trim() || $('provider-model-id').value.trim(),
      context_window: capacity.legacy,
      declared_context_window: capacity.declared,
      declared_context_source: capacity.declaredSource,
      runtime_context_window: capacity.runtime,
      runtime_context_source: capacity.runtimeSource,
      configured_context_window: configuredContext,
      context_observed_at: capacity.observedAt,
      declared_context_observed_at: capacity.declaredObservedAt,
      runtime_context_observed_at: capacity.runtimeObservedAt,
      configured_context_observed_at: capacity.configuredObservedAt,
      max_output_tokens: outputLimit,
      declared_max_output_tokens: state.providerModelMetadata?.declared_max_output_tokens || null,
      builder_output_tokens: positiveIntegerOrNull($('provider-builder-output-limit').value),
      transport: $('provider-transport').value,
      headers: privateProviderHeaders(),
      supports_streaming: state.providerModelMetadata?.supports_streaming ?? null,
      supports_tools: state.providerModelMetadata?.supports_tools ?? null,
    };
  }
  function renderDiscoveredProviderModels() {
    const select = $('provider-discovered-models');
    select.innerHTML = state.providerDiscovery.models
      .map((/** @type {JsonRecord} */ model, /** @type {number} */ index) => {
        const capacity = normalizeProviderCapacity(model);
        const detail =
          capacity.runtime !== null
            ? ` · loaded ${formatTokenCapacity(capacity.runtime)}`
            : capacity.declared !== null
              ? ` · maximum ${formatTokenCapacity(capacity.declared)}`
              : ' · context unknown';
        return (
          `<option value="${index}">${escapeHtml(model.name || model.id)} - ` +
          `${escapeHtml(model.id)}${escapeHtml(detail)}</option>`
        );
      })
      .join('');
    select.hidden = state.providerDiscovery.models.length === 0;
    $('load-more-provider-models-btn').hidden = !state.providerDiscovery.hasMore;
  }
  async function discoverSelectedProviderModels(append = false) {
    if (!state.bridge || !state.bridge.discover_provider_models) return;
    const status = $('provider-settings-status');
    const editor = state.modelEditor;
    let command;
    try {
      command = providerEditorCommand();
    } catch (/** @type {any} */ e) {
      status.textContent = e.message;
      return;
    }
    command.query = $('provider-model-search').value.trim();
    command.offset = append ? state.providerDiscovery.models.length : 0;
    command.limit = 100;
    const selectedModelId = $('provider-model-id').value.trim();
    const selectedConfiguredContext = positiveIntegerOrNull($('provider-context-window').value);
    const selectedConfiguredOutput = positiveIntegerOrNull($('provider-output-limit').value);
    const selectedBuilderOutput = positiveIntegerOrNull($('provider-builder-output-limit').value);
    status.textContent = 'Connecting and checking model limits...';
    try {
      const result = (await state.bridge.discover_provider_models(command)) || {};
      if (editor !== state.modelEditor) return false;
      const models = Array.isArray(result.models) ? result.models : [];
      state.providerDiscovery = {
        offset: Number(result.offset || 0),
        total: Number(result.total || 0),
        hasMore: Boolean(result.has_more),
        models: append ? state.providerDiscovery.models.concat(models) : models,
      };
      renderDiscoveredProviderModels();
      const refreshedIndex = state.providerDiscovery.models.findIndex(
        (/** @type {JsonRecord} */ model) => model.id === selectedModelId,
      );
      if (refreshedIndex >= 0) {
        $('provider-discovered-models').value = String(refreshedIndex);
        applyDiscoveredProviderModel(
          state.providerDiscovery.models[refreshedIndex],
          selectedConfiguredContext,
          state.providerCapacity && state.providerCapacity.configuredObservedAt,
          selectedConfiguredOutput,
          selectedBuilderOutput,
        );
      }
      status.textContent =
        `Found ${state.providerDiscovery.total} matching models. ` +
        (state.providerDiscovery.models.length
          ? 'Choose one from the list.'
          : 'You can also enter its model identifier manually.') +
        (result.notice ? ` ${result.notice}` : '');
      return true;
    } catch (e) {
      if (editor !== state.modelEditor) return false;
      status.textContent = providerSetupError(e, 'load models');
      return false;
    }
  }
  // Show an actionable category without echoing raw network responses or private headers.
  /** @param {any} error @param {string} action */
  function providerSetupError(error, action) {
    const detail = String(error?.message || error || '');
    // A lost response cannot establish whether the owner committed a save. Never replay it.
    if (error?.code === 'outcome_unknown') {
      return action === 'save the model'
        ? 'Sylvia lost the response before confirming the save. Restart Sylvia if its owner stopped. Reload / reconnect, then check Your models to see whether it was saved. Check before saving again.'
        : `Sylvia lost the response and could not confirm ${action}. Reload / reconnect, then inspect the current state before trying again.`;
    }
    if (
      /authority (process exited|process is closed|response channel closed|request pipe closed|reply pipe closed|response could not be read|response was invalid|response identity did not match|response exceeded its bounded protocol|worker could not complete)/.test(
        detail,
      )
    ) {
      return action === 'save the model'
        ? 'Sylvia lost its owner connection before confirming the save. Restart Sylvia, then check Your models to see whether it was saved. Check before saving again.'
        : `Sylvia lost its owner connection and could not confirm ${action}. Restart Sylvia, then inspect the current state before trying again.`;
    }
    if (/previous file is unchanged|settings file could not be read|settings-file access/.test(detail)) {
      return (
        'Could not write Sylvia’s settings file. Your saved models are unchanged. ' +
        'Check that Sylvia’s data folder can be written to, then try again.'
      );
    }
    if (/rejected the API credential|requires an API key/.test(detail)) {
      return 'Check or replace this service’s API key, then try again. Your saved models are unchanged.';
    }
    if (/HTTP 429/.test(detail)) return 'The service is rate-limiting requests. Wait briefly, then refresh models.';
    if (/HTTP 404|invalid model catalog/.test(detail)) {
      return 'This address did not provide a model list. Check the API base URL, or enter a model manually.';
    }
    if (/output.*(unknown|exceeds)|output limit|context capacity/.test(detail)) {
      return 'Check the model’s context allowance and reply cap under Advanced, then save again.';
    }
    const preset = state.providerSettings?.presets?.find(
      (/** @type {JsonRecord} */ item) => item.provider_id === $('provider-preset').value,
    );
    if (preset?.mode === 'local') {
      return 'Could not reach the model server. Start it, check its address and key, then try again.';
    }
    return `Could not ${action}. Check the service address and connection, then try again. Your saved models are unchanged.`;
  }
  function selectDiscoveredProviderModel() {
    const index = Number($('provider-discovered-models').value);
    const model = state.providerDiscovery.models[index];
    if (!model) return;
    applyDiscoveredProviderModel(model, null, null);
  }
  /**
   * @param {JsonRecord} model @param {number | null} configuredContext @param {string | null} configuredObservedAt
   * @param {number | null} [configuredOutput] @param {number | null} [builderOutput]
   */
  function applyDiscoveredProviderModel(
    model,
    configuredContext,
    configuredObservedAt,
    configuredOutput = null,
    builderOutput = null,
  ) {
    state.providerModelMetadata = {
      ...model,
      declared_max_output_tokens: model.declared_max_output_tokens ?? model.max_output_tokens ?? null,
    };
    $('provider-model-id').value = model.id || '';
    $('provider-model-name').value = model.name || model.id || '';
    // Custom servers use the connection's chosen protocol; discovery may supply a fallback.
    if ($('provider-preset').value !== 'custom') {
      $('provider-transport').value = model.transport || 'chat_completions';
    }
    const configured = configuredContext ?? positiveIntegerOrNull(model.configured_context_window);
    $('provider-context-window').value = configured || '';
    $('provider-output-limit').value = configuredOutput || '';
    $('provider-builder-output-limit').value = builderOutput || '';
    renderProviderCapacity({
      ...model,
      configured_context_window: configured,
      configured_context_observed_at: configuredObservedAt,
    });
  }
  async function saveSelectedProvider() {
    if (!state.bridge || !state.bridge.save_provider_settings) return;
    const status = $('provider-settings-status');
    const outputLimit = $('provider-output-limit');
    const limitFields = [
      ['provider-context-window', 'context token limit'],
      ['provider-output-limit', 'output token limit'],
      ['provider-builder-output-limit', 'Builder output token limit'],
    ];
    for (const [id] of limitFields) {
      $(id).removeAttribute('aria-invalid');
      $(id).setCustomValidity('');
    }
    for (const [id, label] of limitFields) {
      const input = $(id);
      if (input.value.trim() && !positiveIntegerOrNull(input.value)) {
        const message = `Enter a positive whole number for the ${label}, or leave it empty for automatic limits.`;
        status.textContent = message;
        $('provider-model-advanced').open = true;
        input.setAttribute('aria-invalid', 'true');
        input.setCustomValidity(message);
        input.focus();
        input.reportValidity();
        return;
      }
    }
    if (!$('provider-model-id').value.trim()) {
      status.textContent = 'Choose a model from the list, or enter its identifier.';
      $('provider-manual-model').open = true;
      $('provider-model-id').focus();
      return;
    }
    if (
      providerEffectiveOutput() !== null &&
      state.providerCapacity?.effective !== null &&
      /** @type {number} */ (providerEffectiveOutput()) > state.providerCapacity?.effective
    ) {
      status.textContent = 'The output limit must fit within the available context limit.';
      $('provider-model-advanced').open = true;
      outputLimit.setAttribute('aria-invalid', 'true');
      outputLimit.focus();
      return;
    }
    const editor = state.modelEditor;
    let command;
    status.textContent = 'Saving model.';
    // The editor is taller than the Settings pane; keep the save outcome on screen.
    status.scrollIntoView?.({ block: 'nearest' });
    try {
      command = providerEditorCommand();
      const saved = await state.bridge.save_provider_settings(command);
      // The owner has saved it even if setup ended meanwhile (Close, Escape, Cancel), so lists always refresh.
      await refreshProviderSettings();
      await refreshModelChoices();
      if (editor !== state.modelEditor) {
        noteSavedModel({ ...saved, name: command.model_name });
        return;
      }
      $('provider-credential').value = '';
      showModelsOverview({ ...saved, name: command.model_name });
    } catch (e) {
      const message = providerSetupError(e, 'save the model');
      if (editor !== state.modelEditor) {
        // The failure replaces any earlier saved notice, so its default offer goes with it.
        state.savedModelNotice = null;
        $('set-added-model-default-btn').hidden = true;
        $('models-action-status').textContent = message;
        return;
      }
      status.textContent = message;
      status.scrollIntoView?.({ block: 'nearest' });
    }
  }
  async function detectLocalProviders() {
    if (!state.bridge || !state.bridge.detect_local_providers) return;
    const status = $('local-provider-detection-status');
    const editor = state.modelEditor;
    status.textContent = 'Checking the usual local server addresses...';
    try {
      const results = (await state.bridge.detect_local_providers()) || [];
      if (editor !== state.modelEditor) return;
      const detected = results.filter((/** @type {JsonRecord} */ item) => item.reachable);
      status.textContent = detected.length
        ? `Detected: ${detected.map((/** @type {JsonRecord} */ item) => item.name).join(', ')}.`
        : 'No local model service was found. Start one, or enter its address manually.';
      if (detected.length === 1) {
        state.modelEditor = { ...state.modelEditor, providerId: null, modelId: null };
        $('provider-preset').value = detected[0].provider_id;
        renderSelectedProviderPreset();
      }
    } catch {
      if (editor !== state.modelEditor) return;
      status.textContent = 'Local detection was unavailable. Enter the server address manually.';
    }
  }
  /** @param {string} key @param {string} value */
  function providerCheckText(key, value) {
    /** @type {Record<string, Record<string, string>>} */
    const descriptions = {
      reachability: {
        passed: 'Server connected',
        failed: 'Server not found',
        unverified: 'Server not tested',
      },
      authentication: {
        passed: 'API key accepted',
        failed: 'API key rejected',
        needed: 'API key needed',
        not_required: 'No API key needed',
        unverified: 'API key not tested',
      },
      model_discovery: {
        passed: 'Models found',
        model_not_listed: 'Selected model was not listed',
        invalid_response: 'Model list was not understood',
        unverified: 'Models not checked',
      },
      transport: {
        passed: 'Reply format works',
        failed: 'Reply format was rejected',
        unverified: 'Reply format not checked',
      },
      streaming: {
        passed: 'Streaming replies work',
        failed: 'Streaming replies did not work',
        unverified: 'Streaming not checked',
      },
      tool_calling: {
        passed: 'Agent tools work',
        failed: 'Agent tools did not work',
        unverified: 'Agent tools not checked',
      },
    };
    return (descriptions[key] && descriptions[key][value]) || 'Not checked';
  }
  /** @param {JsonRecord} report */
  function renderProviderValidation(report) {
    const panel = $('provider-validation-report');
    const checks = [
      ['reachability', report.reachability],
      ['authentication', report.authentication],
      ['model_discovery', report.model_discovery],
      ['transport', report.transport],
      ['streaming', report.streaming],
      ['tool_calling', report.tool_calling],
    ];
    const connected = report.reachability === 'passed' && report.authentication !== 'failed';
    // The service never let the model answer: its words say why, and nothing is said of the model.
    const untested = report.untested;
    const title = report.agent_ready
      ? 'Ready for Sylvia'
      : untested
        ? untested.title
        : connected
          ? 'Limited compatibility'
          : 'Connection problem';
    const summary = untested
      ? untested.says
      : report.agent_ready
        ? 'Ready for Builder and Game Master. This model can stream replies and use agent tools.'
        : connected
          ? 'Limited compatibility. This model can chat, but it could not use agent tools or ' +
            'stream replies as Sylvia requires. Builder and Game Master tasks may not work correctly.'
          : 'Could not connect. Check that the service is running, then check its server address ' + 'and API key.';
    panel.innerHTML =
      `<h4>${escapeHtml(title)}</h4>` +
      checks
        .map(
          ([key, value]) =>
            `<div class="provider-validation-check" data-result="${escapeHtml(value || 'unverified')}">` +
            `${escapeHtml(providerCheckText(key, value || 'unverified'))}</div>`,
        )
        .join('') +
      `<p>${escapeHtml(summary)}</p>`;
    panel.dataset.ready = report.agent_ready ? 'true' : 'false';
    panel.hidden = false;
  }
  async function validateSelectedProvider() {
    if (!state.bridge || !state.bridge.validate_provider_model) return;
    const status = $('provider-settings-status');
    const editor = state.modelEditor;
    if (!$('provider-model-id').value.trim()) {
      status.textContent = 'Choose a model or enter its identifier before testing.';
      $('provider-manual-model').open = true;
      $('provider-model-id').focus();
      return;
    }
    let command;
    try {
      command = providerEditorCommand();
    } catch (/** @type {any} */ e) {
      status.textContent = e.message;
      return;
    }
    status.textContent = 'Testing the connection, streaming replies, and agent tools...';
    try {
      const report = await state.bridge.validate_provider_model(command);
      if (editor !== state.modelEditor) return;
      renderProviderValidation(report || {});
      status.textContent =
        report && report.agent_ready
          ? 'Model test complete.'
          : report && report.untested
            ? 'The model wasn’t tested. The reason is above.'
            : 'Model test complete. Review the warning above before using it for a chat.';
    } catch {
      if (editor !== state.modelEditor) return;
      status.textContent = 'The model test could not run. Check that the service is available.';
    }
  }
  /** @param {string} providerId */
  async function removeConfiguredProvider(providerId) {
    if (!state.bridge || !state.bridge.remove_provider_settings) return;
    if (
      !(await askInApp({
        title: 'Remove connection and its models',
        message: 'Remove this connection and its saved API key? Existing chats may need it configured again.',
        confirmLabel: 'Remove',
        danger: true,
      }))
    )
      return;
    const status = $('models-action-status');
    try {
      await state.bridge.remove_provider_settings(providerId);
      await refreshProviderSettings();
      await refreshModelChoices();
      status.textContent = 'Connection removed.';
    } catch {
      status.textContent = 'Connection could not be removed.';
    }
  }
  let adminAuditRefreshing = false;
  async function refreshAdminAudit() {
    if (adminAuditRefreshing) return;
    if (!state.bridge || !state.bridge.admin_full_audit_status || !state.bridge.admin_full_audit_record) return;
    adminAuditRefreshing = true;
    const status = $('admin-audit-status');
    status.textContent = 'Loading latest audit records…';
    try {
      const projection = (await state.bridge.admin_full_audit_status()) || {};
      state.adminAuditEnabled = projection.enabled === true;
      $('toggle-admin-audit-btn').textContent = state.adminAuditEnabled
        ? 'Disable and clear Full Audit'
        : 'Enable Full Audit';
      $('open-admin-audit-btn').disabled = !state.adminAuditEnabled;
      const safeDiagnostics = Array.isArray(projection.safe_mechanics_diagnostics)
        ? projection.safe_mechanics_diagnostics
        : [];
      const traceCount =
        Number.isSafeInteger(projection.trace_count) && projection.trace_count >= 0 ? projection.trace_count : 0;
      state.adminAuditRawTraceCount = traceCount;
      $('admin-audit-output').hidden = !traceCount && !safeDiagnostics.length;
      const traces = [];
      let exportOnlyCount = 0;
      for (let index = Math.max(0, traceCount - 50); index < traceCount; index += 1) {
        try {
          const record = (await state.bridge.admin_full_audit_record(index)) || {};
          if (record.trace != null) {
            traces.push(record.trace);
          } else {
            exportOnlyCount += 1;
            traces.push({
              kind: 'audit_record_export_only',
              index,
              reason: String(record.unavailable_reason || 'live_view_unavailable'),
              bytes: Number(record.bytes) || null,
            });
          }
        } catch {
          exportOnlyCount += 1;
          traces.push({ kind: 'audit_record_export_only', index, reason: 'live_view_unavailable' });
        }
      }
      status.textContent = state.adminAuditEnabled
        ? `Enabled · ${traceCount} audit records · showing latest ${traces.length} · ` +
          `${safeDiagnostics.length} safe operation diagnostics · memory-only` +
          (exportOnlyCount ? ` · ${exportOnlyCount} export-only` : '') +
          ' · Export includes all records.'
        : `Full Audit disabled · ${safeDiagnostics.length} safe operation diagnostics`;
      state.adminAuditTraces = [...safeDiagnostics.slice(-50), ...traces];
      $('admin-audit-output').hidden = state.adminAuditTraces.length === 0;
      renderAdminAuditTraces();
    } catch {
      status.textContent = 'Full Audit status is unavailable.';
    } finally {
      adminAuditRefreshing = false;
    }
  }
  async function openAdminAuditWindow() {
    if (!state.adminAuditEnabled || !state.bridge || !state.bridge.open_admin_audit_window) return;
    try {
      await state.bridge.open_admin_audit_window();
    } catch (error) {
      $('admin-audit-status').textContent = friendlyCommandError(
        'The live Full Audit inspector could not be opened',
        error,
      );
    }
  }
  function visibleAdminAuditTraces() {
    const query = $('admin-audit-search').value.trim().toLowerCase();
    if (!query) return state.adminAuditTraces;
    return state.adminAuditTraces.filter((/** @type {unknown} */ trace) =>
      JSON.stringify(trace).toLowerCase().includes(query),
    );
  }
  function renderAdminAuditTraces() {
    const container = $('admin-audit-traces');
    const traces = visibleAdminAuditTraces();
    if (!traces.length) {
      container.innerHTML = '<p class="admin-audit-empty">No matching diagnostic records.</p>';
      return;
    }
    container.innerHTML = traces
      .map((/** @type {any} */ trace, /** @type {number} */ index) => {
        const provider = (trace && trace.provider) || {};
        const wireRequest = (trace && trace.request) || {};
        const kind = String((trace && trace.kind) || 'audit_record');
        const stage = String((trace && trace.input_stage) || kind);
        const exchange = String((trace && trace.exchange_id) || `record-${index + 1}`);
        const model = String(provider.model_id || wireRequest.model || 'model unavailable');
        const role = String((trace && trace.role) || 'response');
        return (
          `<details class="admin-audit-entry" open>` +
          `<summary><span>${escapeHtml(readableToolName(kind))}</span>` +
          `<small>${escapeHtml(readableToolName(stage))} · ${escapeHtml(model)} · ` +
          `${escapeHtml(role)} · ${escapeHtml(exchange)}</small>` +
          `</summary><pre>${escapeHtml(JSON.stringify(trace, null, 2))}</pre></details>`
        );
      })
      .join('');
  }
  async function copyVisibleAdminAudit() {
    const traces = visibleAdminAuditTraces();
    if (!traces.length) {
      $('admin-audit-status').textContent = 'There are no visible audit entries to copy.';
      return;
    }
    try {
      await navigator.clipboard.writeText(JSON.stringify(traces, null, 2));
      $('admin-audit-status').textContent = `Copied ${traces.length} visible audit record(s).`;
    } catch {
      $('admin-audit-status').textContent = 'Audit entries could not be copied.';
    }
  }
  async function exportAdminAudit() {
    if (!state.bridge || !state.bridge.export_admin_audit_file || !state.adminAuditRawTraceCount) {
      $('admin-audit-status').textContent = 'There are no model logs to export.';
      return;
    }
    try {
      const result = await state.bridge.export_admin_audit_file();
      $('admin-audit-status').textContent =
        result.status === 'cancelled'
          ? 'Model log export cancelled.'
          : `Model logs exported as ${result.file_name || 'JSON'}.`;
    } catch (error) {
      $('admin-audit-status').textContent = friendlyCommandError('Model log export failed', error);
    }
  }
  async function toggleAdminAudit() {
    if (!state.bridge || !state.bridge.set_admin_full_audit) return;
    if (anySessionIsWorking()) {
      $('admin-audit-status').textContent = 'Finish or stop the active model turn first.';
      return;
    }
    try {
      await state.bridge.set_admin_full_audit(!state.adminAuditEnabled);
      if (state.adminAuditEnabled) state.adminAuditTraces = [];
      await refreshAdminAudit();
    } catch {
      $('admin-audit-status').textContent = 'Full Audit could not be changed.';
    }
  }

  // ---- Public API ----
  window.SylviaSettingsProviders = {
    beginModelConnection,
    chatgptAccountSnapshot,
    claudeAccountSnapshot,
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
    openConnectionSettings,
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
    requireTextLength,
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
  };
})();
