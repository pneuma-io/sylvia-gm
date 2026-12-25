// @ts-check
/* Sylvia GM — the configured models, chat defaults, and a session's model, effort and speed (window.SylviaSettingsModels). */
(() => {
  'use strict';
  // ---- Imports ----
  const { controllers, lateBound, state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError, problem, say } = window.SylviaDom;
  const { selectedActivity, selectedActivityMatches, selectedSessionIsWorking, setInlineStatus } =
    window.SylviaSessionActivity;
  const { refreshProviderSettings } = window.SylviaSettingsProviders;
  // Defined in scripts that load after this one: looked up when called.
  const { refreshBuilderChats } = lateBound('SylviaCampaignIndex', ['refreshBuilderChats']);
  const { panelActionAvailable } = lateBound('SylviaGamePanels', ['panelActionAvailable']);
  const { renderBuilderSession, renderPlayerProjection } = lateBound('SylviaSessionRender', [
    'renderBuilderSession',
    'renderPlayerProjection',
  ]);
  // ---- End of imports ----

  /**
   * A configured model, as the owner lists it in model_choices.
   * @typedef {object} ModelChoice
   * @property {string} provider_id
   * @property {string} model_id
   * @property {string} [provider_name]
   * @property {string} [model_name]
   * @property {string[]} [supported_reasoning_efforts]
   * @property {Record<string, string>} [reasoning_mode_defaults]
   */
  /** A select option: [value, label]. @typedef {[string, string]} OptionPair */

  // ---- Safe owner-projected configured models ----
  async function refreshModelChoices() {
    const select = $('model-choice');
    const chatSelect = $('chat-model-choice');
    const chatSelection =
      state.sessionReasoning?.modelState?.current ||
      (chatSelect.value === '' ? null : state.modelChoices[Number(chatSelect.value)]);
    const status = $('model-status');
    // New Campaign needs no model; Home's Build Something opens provider-setup guidance when none is configured.
    const deterministicCampaignButtons = [$('home-new-campaign-btn'), $('home-build-btn')];
    const modelRequiredCreationButtons = [$('new-builder-chat-btn')];
    select.disabled = true;
    chatSelect.disabled = true;
    $('set-default-model-btn').disabled = true;
    [...deterministicCampaignButtons, ...modelRequiredCreationButtons].forEach((button) => {
      button.disabled = true;
    });
    state.modelChoices = [];
    if (!state.bridge || !state.bridge.model_choices) {
      select.innerHTML = '<option value="">No configured models</option>';
      chatSelect.innerHTML = select.innerHTML;
      status.textContent = 'Configured models unavailable';
      return;
    }
    try {
      const choices = (await state.bridge.model_choices()) || [];
      state.modelChoices = choices.filter(
        (/** @type {Partial<ModelChoice> | null} */ choice) =>
          choice &&
          typeof choice.provider_id === 'string' &&
          choice.provider_id &&
          typeof choice.model_id === 'string' &&
          choice.model_id,
      );
    } catch {
      state.modelChoices = [];
    }
    deterministicCampaignButtons.forEach((button) => {
      button.disabled = false;
    });
    if (!state.modelChoices.length) {
      select.innerHTML = '<option value="">No configured models</option>';
      chatSelect.innerHTML = select.innerHTML;
      status.textContent = 'Add a model, then choose your default for new chats.';
      renderChatModelPicker();
      return;
    }
    const options = state.modelChoices
      .map((/** @type {ModelChoice} */ choice, /** @type {number} */ index) => {
        const label = `${choice.provider_name || choice.provider_id} · ${choice.model_name || choice.model_id}`;
        return `<option value="${index}">${escapeHtml(label)}</option>`;
      })
      .join('');
    select.innerHTML = '<option value="">Choose a default model</option>' + options;
    chatSelect.innerHTML = '<option value="">Choose a model</option>' + options;
    const configuredDefault = state.providerSettings && state.providerSettings.default_model;
    const defaultIndex = state.modelChoices.findIndex(
      (/** @type {ModelChoice} */ choice) =>
        configuredDefault &&
        choice.provider_id === configuredDefault.provider_id &&
        choice.model_id === configuredDefault.model_id,
    );
    select.value = defaultIndex >= 0 ? String(defaultIndex) : '';
    const chatIndex = state.modelChoices.findIndex(
      (/** @type {ModelChoice} */ choice) =>
        choice.provider_id === chatSelection?.provider_id && choice.model_id === chatSelection?.model_id,
    );
    chatSelect.value = chatIndex >= 0 ? String(chatIndex) : '';
    select.disabled = false;
    modelRequiredCreationButtons.forEach((button) => {
      button.disabled = false;
    });
    renderChatDefaultChoices(true);
    updateModelSwitchButtons();
    renderChatModelPicker();
    status.textContent =
      defaultIndex >= 0
        ? `New chats use ${chatDefaultsSummary(state.modelChoices[defaultIndex])}.`
        : 'Choose a default for new Builder and Game Master chats.';
  }
  // What new chats start with, in the words the Settings card uses.
  /** @param {ModelChoice} choice */
  function chatDefaultsSummary(choice) {
    const start = window.SylviaChatStart;
    if (!start) return choice.model_name || choice.model_id;
    return start.summary(choice, start.inherited(choice, state.providerSettings?.chat_defaults || {}), null);
  }
  // Default effort and speed follow the model picked above; options come only from that
  // model's capabilities. `reset` shows the saved defaults again.
  function renderChatDefaultChoices(reset = false) {
    const start = window.SylviaChatStart;
    const effortSelect = $('default-effort-choice');
    const speedSelect = $('default-speed-choice');
    if (!effortSelect || !speedSelect) return;
    const choice = selectedModelChoice('default');
    if (!choice || !start) {
      effortSelect.innerHTML = '';
      speedSelect.innerHTML = '';
      effortSelect.disabled = true;
      speedSelect.disabled = true;
      speedSelect.title = '';
      $('default-speed-note').textContent = '';
      return;
    }
    const saved = state.providerSettings?.chat_defaults || {};
    /** @type {OptionPair[]} */
    const efforts = start.effortOptions(choice, null);
    /** @type {OptionPair[]} */
    const speeds = start.speedOptions(choice);
    let effort = reset ? saved.reasoning_effort || start.MODE_DEFAULT : effortSelect.value || start.MODE_DEFAULT;
    let speed = reset ? saved.speed || start.STANDARD : speedSelect.value || start.STANDARD;
    if (!efforts.some(([value]) => value === effort)) {
      // A saved default this model lacks stays visible with what new chats do instead.
      if (reset) efforts.push([effort, `${start.effortLabel(effort)} (not on this model: new chats use Mode default)`]);
      else effort = start.MODE_DEFAULT;
    }
    if (!speeds.some(([value]) => value === speed)) {
      if (reset) speeds.push([speed, `${speed} (not on this model: new chats use Standard)`]);
      else speed = start.STANDARD;
    }
    const optionHtml = (/** @type {OptionPair} */ [value, label]) =>
      `<option value="${escapeHtml(value)}">${escapeHtml(label)}</option>`;
    effortSelect.innerHTML = efforts.map(optionHtml).join('');
    effortSelect.value = effort;
    speedSelect.innerHTML = speeds.map(optionHtml).join('');
    speedSelect.value = speed;
    effortSelect.disabled = false;
    speedSelect.disabled = speeds.length < 2;
    // The explanation is always on the control; a chosen tier also shows it in the card,
    // because that is the choice that changes what a reply costs.
    const note = start.speedNote(choice, speed);
    speedSelect.title = note;
    $('default-speed-note').textContent = speed === start.STANDARD ? '' : note;
  }
  // Models saved before speed tiers were recorded gain them from one model-list read, the
  // first time Models settings opens. This asks the signed-in ChatGPT runtime which tiers
  // it offers; it never calls a model and is kept out of application startup.
  async function refreshSavedSubscriptionCapabilities() {
    if (state.subscriptionCapabilitiesChecked || !state.bridge?.chatgpt_connection) return;
    const provider = state.providerSettings?.configured?.find(
      (/** @type {{ provider_id: string }} */ item) => item.provider_id === 'chatgpt_subscription',
    );
    if (
      !provider?.models?.some(
        (/** @type {{ transport?: string, service_tiers?: unknown }} */ model) =>
          model.transport === 'codex_app_server' && model.service_tiers == null,
      )
    )
      return;
    state.subscriptionCapabilitiesChecked = true;
    try {
      const status = await state.bridge.chatgpt_connection('status');
      if (!status.signed_in) return;
      const listed = await state.bridge.chatgpt_connection('models');
      if (listed.saved_models_refreshed) {
        await refreshProviderSettings();
        await refreshModelChoices();
      }
    } catch {
      /* Speed stays unavailable until the ChatGPT account page is opened. */
    }
  }
  // Offer a new chat's model, effort and speed before a first model call that would
  // otherwise start by itself. Returns null only when the person cancels; nothing has
  // been sent. With no configured model there is nothing to choose, so the start goes
  // ahead unchanged and the usual missing-provider handling applies.
  /** @param {{ role: string, title: string, action: string, model?: ModelChoice | null }} request */
  async function chooseChatStart(request) {
    const model = request.model || defaultModelChoice() || state.modelChoices[0] || null;
    if (!model) return {};
    // Without the chooser the chat still starts from the saved Settings defaults.
    if (!controllers.chatStart) return { provider_id: model.provider_id, model_id: model.model_id };
    return controllers.chatStart.choose({ ...request, model });
  }
  function chatModelModeLabel() {
    if (state.chatModelMode === 'global') return 'Use here and make it the default for new chats.';
    return 'Switch this chat while preserving its history.';
  }
  function closeChatModelPicker() {
    $('chat-model-popover').hidden = true;
    $('chat-model-picker-btn').setAttribute('aria-expanded', 'false');
  }
  function renderChatModelPicker() {
    const selectedIndex = $('chat-model-choice').value === '' ? -1 : Number($('chat-model-choice').value);
    const current = Number.isInteger(selectedIndex) ? state.modelChoices[selectedIndex] : null;
    const modelState =
      state.sessionReasoning?.sessionId === state.activeSessionId ? state.sessionReasoning.modelState : null;
    const once = modelState?.once;
    const saved = once || modelState?.current;
    const configured = saved
      ? state.modelChoices.find(
          (/** @type {ModelChoice} */ choice) =>
            choice.provider_id === saved.provider_id && choice.model_id === saved.model_id,
        )
      : null;
    const unavailable = Boolean(saved && !configured);
    const selected = saved ? configured || saved : current;
    const emptySelectionLabel = state.modelChoices.length ? 'Choose a model' : 'No configured models';
    // A saved model that isn't configured here is named only by its display name; its IDs are internal.
    const missingName = unavailable && selected.model_name ? selected.model_name : '';
    $('chat-model-picker-btn').textContent = unavailable
      ? `${missingName ? `Unavailable: ${missingName}` : 'Model not set up here'}${once ? ' · next reply' : ''}`
      : selected
        ? `${selected.model_name || selected.model_id}${once ? ' · next reply' : ''}`
        : emptySelectionLabel;
    const label = unavailable
      ? `${missingName ? `${missingName} is` : 'The model this chat used is'} not set up on this computer. Choose a configured model.`
      : selected
        ? `Model: ${selected.provider_name || selected.provider_id} · ${selected.model_name || selected.model_id}${once ? ' · next reply only' : ' · this chat'}`
        : emptySelectionLabel;
    $('chat-model-picker-btn').title = label;
    $('chat-model-picker-btn').setAttribute('aria-label', label);
    $('chat-model-hint').textContent = unavailable
      ? 'The saved model is unavailable. Choose a configured model before continuing.'
      : chatModelModeLabel();
    document.querySelectorAll('[data-chat-model-mode]').forEach((button) => {
      button.classList.toggle('active', button.dataset.chatModelMode === state.chatModelMode);
    });
    const query = $('chat-model-search').value.trim().toLowerCase();
    const matches = state.modelChoices
      .map((/** @type {ModelChoice} */ choice, /** @type {number} */ index) => ({ choice, index }))
      .filter((/** @type {{ choice: ModelChoice, index: number }} */ item) => {
        const choice = item.choice;
        const searchable =
          `${choice.provider_name || choice.provider_id} ` +
          `${choice.model_name || choice.model_id} ${choice.model_id}`;
        return !query || searchable.toLowerCase().includes(query);
      });
    $('chat-model-results').innerHTML = matches.length
      ? matches
          .map(
            (/** @type {{ choice: ModelChoice, index: number }} */ { choice, index }) =>
              `<button type="button" class="chat-model-result" data-chat-model-index="${index}" ` +
              `role="option" aria-selected="${index === selectedIndex ? 'true' : 'false'}">` +
              `<span>${escapeHtml(choice.model_name || choice.model_id)}</span>` +
              `<small>${escapeHtml(choice.provider_name || choice.provider_id)} · ` +
              `${escapeHtml(choice.model_id)}</small></button>`,
          )
          .join('')
      : '<p class="chat-model-hint">No configured models match this search.</p>';
  }
  function selectedModelChoice(scope = 'chat') {
    const value = $(scope === 'default' ? 'model-choice' : 'chat-model-choice').value;
    if (value === '') return null;
    const index = Number(value);
    if (!Number.isInteger(index)) return null;
    return state.modelChoices[index] || null;
  }
  function defaultModelChoice() {
    const configuredDefault = state.providerSettings && state.providerSettings.default_model;
    if (!configuredDefault) return null;
    return (
      state.modelChoices.find(
        (/** @type {ModelChoice} */ choice) =>
          choice.provider_id === configuredDefault.provider_id && choice.model_id === configuredDefault.model_id,
      ) || null
    );
  }
  // The model a new chat starts with: Settings' default, or else the first configured model, so
  // saved models with no default still start a chat. Null only when none is configured.
  function newChatModelChoice() {
    return defaultModelChoice() || state.modelChoices[0] || null;
  }
  // Why a step that needs this chat's model can't go ahead, and where the player chooses one.
  function missingModelMessage() {
    return state.modelChoices.length
      ? 'Choose a model for this chat with the model button beside Send, or set a default in Settings › Models.'
      : 'No models are set up yet. Add one in Settings › Models, then try again.';
  }
  // Refuse a step that needs this chat's model. When a configured model can be chosen, focus
  // moves to the chat's model button, so the next key press opens the picker.
  function refuseWithoutModel(target = 'chat') {
    setInlineStatus(missingModelMessage(), target);
    const picker = $('chat-model-picker-btn');
    if (state.modelChoices.length && picker && !picker.disabled) picker.focus();
  }
  // Refresh chat controls without overriding the Ruleset's current action gates.
  function updateModelSwitchButtons() {
    const chosenDefault = selectedModelChoice('default');
    const hasIdleSession = Boolean(state.activeSessionId) && !selectedSessionIsWorking() && !state.reasoningPending;
    const savedDefault = state.providerSettings?.default_model;
    const savedStart = state.providerSettings?.chat_defaults || {};
    $('set-default-model-btn').disabled =
      !chosenDefault ||
      (chosenDefault.provider_id === savedDefault?.provider_id &&
        chosenDefault.model_id === savedDefault?.model_id &&
        ($('default-effort-choice')?.value || 'mode_default') === (savedStart.reasoning_effort || 'mode_default') &&
        ($('default-speed-choice')?.value || 'standard') === (savedStart.speed || 'standard'));
    $('chat-model-choice').disabled = !state.modelChoices.length || !hasIdleSession;
    $('chat-model-picker-btn').disabled = !state.modelChoices.length || !hasIdleSession;
    if ($('chat-model-picker-btn').disabled) closeChatModelPicker();
    renderReasoningPicker();
    document.querySelectorAll('[data-panel-action-id]').forEach((button) => {
      const surface = state.panelProjection?.surfaces.find(
        (/** @type {{ id: string }} */ item) => item.id === button.closest('[data-panel-id]')?.dataset.panelId,
      );
      const action = surface?.actions?.find(
        (/** @type {{ id: string }} */ item) => item.id === button.dataset.panelActionId,
      );
      button.disabled =
        !hasIdleSession ||
        !state.activeCampaignId ||
        !state.activeSnapshot ||
        !surface ||
        !action ||
        !panelActionAvailable(surface, action, button.dataset.panelActorId, button.dataset.panelPieceId);
    });
  }
  function closeReasoningPicker() {
    $('chat-reasoning-popover').hidden = true;
    $('chat-reasoning-btn').setAttribute('aria-expanded', 'false');
  }
  /** @param {string | null | undefined} value */
  function reasoningLabel(value) {
    if (!value || value === 'provider_default') return 'Provider default';
    if (value === 'xhigh') return 'X-High';
    return value.replace(/_/g, ' ').replace(/\b\w/g, (letter) => letter.toUpperCase());
  }
  // Options and defaults come from the owner catalog; model names never imply capabilities.
  function renderReasoningPicker() {
    const saved = state.sessionReasoning;
    const reasoning = saved && saved.sessionId === state.activeSessionId ? saved.value : null;
    const disabled =
      !reasoning || !state.activeSessionId || selectedSessionIsWorking() || Boolean(state.reasoningPending);
    $('chat-reasoning-btn').disabled = disabled;
    $('chat-reasoning-current').disabled = disabled;
    if (disabled) closeReasoningPicker();
    const speedName = renderSpeedPicker(reasoning ? saved : null, disabled);
    if (!reasoning) {
      $('chat-reasoning-btn').textContent = 'Reasoning unavailable';
      $('chat-reasoning-btn').title = 'Reasoning unavailable';
      $('chat-reasoning-btn').setAttribute('aria-label', 'Reasoning unavailable');
      $('chat-reasoning-hint').textContent = '';
      return;
    }
    /** @returns {ModelChoice | undefined} */
    const choiceFor = (/** @type {{ provider_id: string, model_id: string } | null | undefined} */ selection) =>
      state.modelChoices.find(
        (/** @type {ModelChoice} */ choice) =>
          choice.provider_id === selection?.provider_id && choice.model_id === selection?.model_id,
      );
    const currentChoice = choiceFor(saved.modelState?.current);
    const options = (
      /** @type {ModelChoice | undefined} */ choice,
      /** @type {string | null | undefined} */ selected,
    ) => {
      const native = Array.isArray(choice?.supported_reasoning_efforts) ? choice.supported_reasoning_efforts : [];
      const mapped = reasoningLabel(choice?.reasoning_mode_defaults?.[state.activeSessionRole]);
      /** @type {OptionPair[]} */
      const values = [
        ['mode_default', `Mode default (${mapped})`],
        ['provider_default', 'Provider default'],
        ...native.map((/** @type {string} */ value) => /** @type {OptionPair} */ ([value, reasoningLabel(value)])),
      ];
      if (selected && !values.some(([value]) => value === selected))
        values.push([selected, `${reasoningLabel(selected)} (unavailable — choose another)`]);
      return values
        .map(([value, label]) => `<option value="${escapeHtml(value)}">${escapeHtml(label)}</option>`)
        .join('');
    };
    $('chat-reasoning-current').innerHTML = options(currentChoice, reasoning.current);
    $('chat-reasoning-current').value = reasoning.current || 'mode_default';
    const scope =
      reasoning.scope === 'once' ? 'next reply' : reasoning.scope === 'session' ? 'this chat' : 'mode default';
    const actual = reasoningLabel(reasoning.effective_request);
    $('chat-reasoning-btn').textContent = reasoning.valid
      ? `${actual}${reasoning.scope === 'once' ? ' · next reply' : ''}${speedName ? ` · ${speedName}` : ''}`
      : 'Choose a supported level';
    const nextModel = saved.modelState?.once ? ` Next reply model: ${reasoning.model_id}.` : '';
    $('chat-reasoning-hint').textContent = reasoning.valid
      ? `Next reply requests ${actual} (${scope}).${nextModel}` +
        (reasoning.supported === null
          ? ' Supported levels are unknown; the provider manages reasoning.'
          : reasoning.scope === 'once'
            ? ' A next-reply level saved by an earlier version clears after that reply.'
            : '')
      : 'The saved level is unavailable for this model. Choose an available level or Mode default.';
    $('chat-reasoning-btn').title = $('chat-reasoning-hint').textContent + (speedName ? ` Speed: ${speedName}.` : '');
    $('chat-reasoning-btn').setAttribute(
      'aria-label',
      `Reasoning: ${$('chat-reasoning-hint').textContent}${speedName ? ` Speed: ${speedName}.` : ''}`,
    );
  }
  /**
   * This chat's speed sits with its effort. Tiers come from the answering model's
   * capabilities; returns the requested tier's name, or '' for standard speed.
   * @param {{ speed?: { supported?: string[], current?: string, effective_request?: string } } | null} saved
   * @param {boolean} disabled
   */
  function renderSpeedPicker(saved, disabled) {
    const select = $('chat-speed-current');
    const hint = $('chat-speed-hint');
    if (!select || !hint) return '';
    const start = window.SylviaChatStart;
    const speed = saved?.speed || null;
    const choice = { speed_options: Array.isArray(speed?.supported) ? speed.supported : [] };
    /** @type {OptionPair[]} */
    const options = start ? start.speedOptions(choice) : [['standard', 'Standard']];
    const current = speed?.current || 'standard';
    if (!options.some(([value]) => value === current)) {
      options.push([current, `${current} (not offered by this reply's model)`]);
    }
    select.innerHTML = options
      .map(([value, label]) => `<option value="${escapeHtml(value)}">${escapeHtml(label)}</option>`)
      .join('');
    select.value = current;
    select.disabled = disabled || !speed || options.length < 2;
    if (!speed || !start) {
      hint.textContent = '';
      return '';
    }
    hint.textContent =
      speed.current && !speed.effective_request
        ? "The next reply's model does not offer this chat's speed, so that reply uses standard speed."
        : start.speedNote(choice, speed.effective_request || 'standard');
    return speed.effective_request ? start.speedLabel(choice, speed.effective_request) : '';
  }
  /** @param {string} speed */
  async function switchSessionSpeed(speed) {
    const sessionId = state.activeSessionId;
    const saved = state.sessionReasoning;
    if (
      !sessionId ||
      saved?.sessionId !== sessionId ||
      selectedSessionIsWorking() ||
      state.reasoningPending ||
      !state.bridge?.switch_session_speed
    )
      return;
    state.reasoningPending = sessionId;
    updateModelSwitchButtons();
    /** @type {unknown} */
    let failure = null;
    try {
      const result = await state.bridge.switch_session_speed({ session_id: sessionId, speed });
      if (state.sessionReasoning?.sessionId === sessionId && state.activeSessionId === sessionId)
        state.sessionReasoning.speed = result.speed_state;
    } catch (error) {
      failure = error || 'failed';
    } finally {
      state.reasoningPending = null;
      updateModelSwitchButtons();
    }
    if (state.sessionReasoning !== saved || state.activeSessionId !== sessionId) return;
    if (failure) {
      say(
        $('chat-speed-hint'),
        problem('Speed could not be changed. Wait for the reply to finish, then choose an available speed.', failure),
      );
    }
    $('chat-reasoning-popover').hidden = false;
    $('chat-reasoning-btn').setAttribute('aria-expanded', 'true');
  }
  /**
   * @param {string} mode
   * @param {string | null} effort  null for Mode default
   */
  async function switchSessionReasoning(mode, effort) {
    const sessionId = state.activeSessionId;
    const saved = state.sessionReasoning;
    if (
      !sessionId ||
      saved?.sessionId !== sessionId ||
      selectedSessionIsWorking() ||
      state.reasoningPending ||
      !state.bridge?.switch_session_reasoning
    )
      return;
    state.reasoningPending = sessionId;
    updateModelSwitchButtons();
    /** @type {unknown} */
    let failure = null;
    try {
      const result = await state.bridge.switch_session_reasoning({ session_id: sessionId, mode, effort });
      if (state.sessionReasoning?.sessionId === sessionId && state.activeSessionId === sessionId)
        state.sessionReasoning.value = result.reasoning_state;
    } catch (error) {
      failure = error || 'failed';
    } finally {
      state.reasoningPending = null;
      updateModelSwitchButtons();
    }
    if (state.sessionReasoning !== saved || state.activeSessionId !== sessionId) return;
    if (failure) {
      say(
        $('chat-reasoning-hint'),
        problem(
          'Reasoning could not be changed. Wait for the reply to finish, then choose an available level or Mode default.',
          failure,
        ),
      );
    }
    $('chat-reasoning-popover').hidden = false;
    $('chat-reasoning-btn').setAttribute('aria-expanded', 'true');
  }
  async function setSelectedDefaultModel() {
    const selected = selectedModelChoice('default');
    if (!selected || !state.bridge || !(state.bridge.set_chat_defaults || state.bridge.set_default_model)) return;
    const status = $('model-status');
    try {
      if (state.bridge.set_chat_defaults) {
        await state.bridge.set_chat_defaults({
          provider_id: selected.provider_id,
          model_id: selected.model_id,
          reasoning_effort: $('default-effort-choice').value || 'mode_default',
          speed: $('default-speed-choice').value || 'standard',
        });
      } else {
        await state.bridge.set_default_model(selected.provider_id, selected.model_id);
      }
      await refreshProviderSettings();
      await refreshModelChoices();
      status.textContent =
        `New Builder and Game Master chats will use ${chatDefaultsSummary(selected)}. ` +
        'Chats you already have keep their own settings.';
      $('set-added-model-default-btn').hidden = true;
    } catch (e) {
      say(status, friendlyCommandError('The defaults for new chats could not be changed', e));
    }
  }
  /** @param {string} mode  'current' for this chat, 'global' to make it the default too */
  async function switchSelectedSessionModel(mode) {
    const selected = selectedModelChoice();
    if (
      !selected ||
      !state.activeSessionId ||
      selectedSessionIsWorking() ||
      state.reasoningPending ||
      !state.bridge ||
      !state.bridge.switch_session_model
    )
      return;
    const status = $('chat-model-hint');
    const activity = selectedActivity();
    const sessionId = state.activeSessionId;
    try {
      const result = await state.bridge.switch_session_model({
        session_id: sessionId,
        provider_id: selected.provider_id,
        model_id: selected.model_id,
        mode,
      });
      if (!selectedActivityMatches(activity)) return result;
      state.pendingModelMode = null;
      if (mode === 'global') {
        await refreshProviderSettings();
        await refreshModelChoices();
      }
      if (!selectedActivityMatches(activity)) return result;
      if (state.activeSessionRole === 'builder') {
        await refreshBuilderChats();
        if (!selectedActivityMatches(activity)) return result;
        await renderBuilderSession(sessionId);
      } else {
        await renderPlayerProjection(activity.campaignId, sessionId);
      }
      if (!selectedActivityMatches(activity)) return result;
      status.textContent =
        `This chat now uses ${selected.model_name || selected.model_id}.` +
        (result?.speed_cleared ? ' Speed is back to Standard: this model does not offer the previous speed.' : '');
      closeChatModelPicker();
      renderChatModelPicker();
      return result;
    } catch (error) {
      if (!selectedActivityMatches(activity)) return null;
      const current = state.sessionReasoning?.modelState?.current;
      const index = state.modelChoices.findIndex(
        (/** @type {ModelChoice} */ choice) =>
          choice.provider_id === current?.provider_id && choice.model_id === current?.model_id,
      );
      if (index >= 0) {
        $('chat-model-choice').value = String(index);
        renderChatModelPicker();
      }
      const refused = problem(
        'The model could not be changed. Wait for the reply to finish. If its reasoning levels differ, select Mode default before switching.',
        error,
      );
      say(status, refused);
      say($('chat-model-hint'), refused);
      return null;
    }
  }

  // ---- Public API ----
  window.SylviaSettingsModels = {
    chooseChatStart,
    closeChatModelPicker,
    closeReasoningPicker,
    defaultModelChoice,
    missingModelMessage,
    newChatModelChoice,
    refreshModelChoices,
    refreshSavedSubscriptionCapabilities,
    refuseWithoutModel,
    renderChatDefaultChoices,
    renderChatModelPicker,
    renderReasoningPicker,
    selectedModelChoice,
    setSelectedDefaultModel,
    switchSelectedSessionModel,
    switchSessionReasoning,
    switchSessionSpeed,
    updateModelSwitchButtons,
  };
})();
