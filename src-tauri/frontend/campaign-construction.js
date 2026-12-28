// @ts-check
/* Sylvia GM — campaign construction: plans, party, the guided interview and its answers (window.SylviaCampaignConstruction). */
(() => {
  'use strict';
  // ---- Imports ----
  const { PENDING_PARTY_SELECTION_KEY, lateBound, state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError } = window.SylviaDom;
  const { selectedSessionIsWorking, setInlineStatus } = window.SylviaSessionActivity;
  const { requireTextLength } = window.SylviaSettingsProviders;
  const { chooseChatStart, newChatModelChoice, selectedModelChoice } = window.SylviaSettingsModels;
  const { rulesetPackageName } = window.SylviaRulesetBrowser;
  const { campaignLorebookAnswer, campaignLorebookNames, renderCampaignLorebooks, restoreCampaignLorebooks } =
    window.SylviaLorebooks;
  const { openBuilderChat, refreshBuilderChats, refreshCampaignIndex, showHome } = window.SylviaCampaignIndex;
  const { askInApp, characterFace, characterSummary, offerFinder } = window.SylviaGamePanels;
  const { carriedItemText, inventoryItemLabel } = window.SylviaPanelCards;
  const { openCampaign } = window.SylviaSessionView;
  // Defined in scripts that load after this one: looked up when called.
  const { selectedIndexEntry, startBuilderChat } = lateBound('SylviaCampaignActions', [
    'selectedIndexEntry',
    'startBuilderChat',
  ]);
  const { submitInput } = lateBound('SylviaPlayLoop', ['submitInput']);
  const { renderSidebarState } = lateBound('SylviaShell', ['renderSidebarState']);
  const { hideOnePrompt, resumeOnePrompt, updateOnePromptStart } = lateBound('SylviaOnePrompt', [
    'hideOnePrompt',
    'resumeOnePrompt',
    'updateOnePromptStart',
  ]);
  // ---- End of imports ----
  // ---- Campaign construction: confirm stable identity, then bind Builder lane ----
  function selectedCampaignPlan() {
    const planId = $('construction-template').value;
    return (
      state.campaignCreationCatalog.find(
        (/** @type {JsonRecord} */ item) => item.kind === 'campaign_plan' && item.id === planId,
      ) || null
    );
  }
  function updateConstructionNameSuggestion(plan = selectedCampaignPlan()) {
    if (!state.constructionNameSuggested || !plan?.title) return;
    $('construction-name').value = plan.title;
  }
  function updateReusableLibraryDeleteControls() {
    const plan = selectedCampaignPlan();
    $('delete-reusable-plan-btn').hidden = !(plan?.reusable && plan.content_sha256);
    // A Plan file carries the Plan's packages; a No Ruleset Plan has none, so it isn't exported yet.
    $('export-campaign-plan-btn').hidden =
      !plan?.content_sha256 || (plan.ruleset == null && plan.campaign_setting == null);
    // Saved-Plan tools sit behind More, out of a new player's way.
    $('construction-plan-more').hidden = $('delete-reusable-plan-btn').hidden && $('export-campaign-plan-btn').hidden;
    const player = (state.campaignPartyOptions?.player_archetypes || []).find(
      (/** @type {JsonRecord} */ item) => item.id === $('rift-archetype').value,
    );
    $('delete-reusable-player-btn').hidden = !(player?.reusable && player.content_sha256 && !player.builtin_starter);
  }
  /** @param {JsonRecord} item */
  async function deleteReusableLibraryEntry(item) {
    if (!item?.reusable || !item.id || !item.content_sha256 || !state.bridge?.delete_reusable_library_entry) return;
    const typeLabel =
      item.kind === 'campaign_plan' ? 'Campaign Plan' : item.kind === 'companion' ? 'Companion' : 'Character';
    const name = item.title || item.name || item.label || item.id;
    if (
      !(await askInApp({
        title: `Delete Saved ${typeLabel}`,
        message:
          `Permanently delete the saved ${typeLabel} “${name}”? ` +
          'Its Builder chat and existing campaigns will remain.',
        confirmLabel: 'Delete',
        danger: true,
      }))
    )
      return;
    const constructionGeneration = state.constructionPanelGeneration;
    const campaignId = state.activeCampaignId;
    const sessionId = state.activeSessionId;
    const stillViewingSetup = () =>
      constructionGeneration === state.constructionPanelGeneration &&
      campaignId === state.activeCampaignId &&
      sessionId === state.activeSessionId &&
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
      setInlineStatus(friendlyCommandError(`Could not delete saved ${typeLabel}`, e), 'construction');
      return;
    }
    if (stillViewingSetup()) {
      setInlineStatus(
        result?.deleted ? `Deleted saved ${typeLabel} “${name}”` : `Saved ${typeLabel} “${name}” was already absent`,
        'construction',
      );
    }
    try {
      const catalog = (await state.bridge.campaign_creation_catalog()) || [];
      state.campaignCreationCatalog = catalog;
      state.reusableCampaignPlans = catalog.filter(
        (/** @type {JsonRecord} */ entry) => entry.kind === 'campaign_plan' && entry.reusable === true,
      );
      if (!stillViewingSetup()) return;
      updateConstructionPlans();
    } catch {
      if (!stillViewingSetup()) return;
      setInlineStatus(
        result?.deleted
          ? `Deleted saved ${typeLabel} “${name}”; refresh the library to update this list`
          : `Saved ${typeLabel} “${name}” was already absent; library refresh failed`,
        'construction',
      );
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
    const stillSelected = () => sessionId === state.activeSessionId && selectedCampaignPlan()?.id === plan.id;
    $('export-campaign-plan-btn').disabled = true;
    try {
      const result = await state.bridge.export_campaign_plan_file(
        `export-plan-${crypto.randomUUID()}`,
        plan.id,
        plan.content_sha256,
      );
      if (stillSelected()) {
        setInlineStatus(
          result.status === 'cancelled'
            ? 'Campaign Plan export cancelled'
            : `Exported ${result.file_name || plan.title} with its Setting and Ruleset`,
          'construction',
        );
      }
    } catch {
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
    const binding = (/** @type {JsonRecord | null | undefined} */ source) =>
      source && source.id && source.version && source.content_sha256
        ? { id: source.id, version: source.version, content_sha256: source.content_sha256 }
        : null;
    return {
      plan_id: plan.id,
      plan_sha256: plan.content_sha256,
      ruleset: binding(plan.ruleset),
      setting: binding(plan.campaign_setting),
    };
  }
  /** @param {string} campaignId @param {string} sessionId */
  function pendingPartyStorageId(campaignId, sessionId) {
    return JSON.stringify([campaignId, sessionId]);
  }
  // Persistence may reorder JSON keys; compare the exact identity values, not serialization order.
  /** @param {JsonRecord | null | undefined} left @param {JsonRecord | null | undefined} right */
  function partySourceIdentityMatches(left, right) {
    if (!left || !right) return false;
    const bindingMatches = (
      /** @type {JsonRecord | null | undefined} */ a,
      /** @type {JsonRecord | null | undefined} */ b,
    ) => (!a || !b ? a === b : a.id === b.id && a.version === b.version && a.content_sha256 === b.content_sha256);
    return (
      left.plan_id === right.plan_id &&
      left.plan_sha256 === right.plan_sha256 &&
      bindingMatches(left.ruleset, right.ruleset) &&
      bindingMatches(left.setting, right.setting)
    );
  }
  /** @param {Storage} storage */
  function pendingPartySelections(storage) {
    try {
      const saved = JSON.parse(storage.getItem(PENDING_PARTY_SELECTION_KEY) || '{}');
      return saved && saved.version === 1 && saved.interviews && typeof saved.interviews === 'object'
        ? saved.interviews
        : {};
    } catch {
      return {};
    }
  }
  /**
   * @param {Storage} storage
   * @param {string} campaignId
   * @param {string} sessionId
   * @param {JsonRecord | null | undefined} source
   * @param {JsonRecord | null | undefined} selection
   */
  function savePendingPartySelection(storage, campaignId, sessionId, source, selection) {
    if (!storage || !campaignId || !sessionId || !source || !selection) return;
    const interviews = pendingPartySelections(storage);
    interviews[pendingPartyStorageId(campaignId, sessionId)] = {
      source,
      selection: {
        archetype_id: String(selection.archetype_id || ''),
        companion_ids: Array.isArray(selection.companion_ids) ? selection.companion_ids.map(String) : [],
      },
    };
    try {
      storage.setItem(PENDING_PARTY_SELECTION_KEY, JSON.stringify({ version: 1, interviews }));
    } catch {
      /* best-effort UI draft persistence */
    }
  }
  /**
   * @param {Storage} storage
   * @param {string} campaignId
   * @param {string} sessionId
   * @param {JsonRecord | null | undefined} source
   */
  function loadPendingPartySelection(storage, campaignId, sessionId, source) {
    if (!storage || !campaignId || !sessionId || !source) return null;
    const saved = pendingPartySelections(storage)[pendingPartyStorageId(campaignId, sessionId)];
    return saved && partySourceIdentityMatches(saved.source, source) ? saved.selection : null;
  }
  /** @param {Storage} storage @param {string} campaignId @param {string} sessionId */
  function clearPendingPartySelection(storage, campaignId, sessionId) {
    if (!storage || !campaignId || !sessionId) return;
    const interviews = pendingPartySelections(storage);
    delete interviews[pendingPartyStorageId(campaignId, sessionId)];
    try {
      storage.setItem(PENDING_PARTY_SELECTION_KEY, JSON.stringify({ version: 1, interviews }));
    } catch {
      /* best-effort UI draft persistence */
    }
  }
  function persistSelectedPendingParty() {
    const source = selectedPartySourceIdentity();
    if (!source || !state.constructionDraftId || !state.activeSessionId) return;
    savePendingPartySelection(
      localStorage,
      state.constructionDraftId,
      state.activeSessionId,
      source,
      selectedCampaignParty(),
    );
  }
  function selectedCampaignParty() {
    return {
      archetype_id: $('rift-archetype').value,
      companion_ids: [...$('rift-companions').querySelectorAll('input[type="checkbox"]:checked')].map(
        (input) => input.value,
      ),
    };
  }
  function campaignPartyOptionsReady() {
    return state.campaignPartyOptionsStatus === 'ready' && state.campaignPartyOptionsKey === campaignPartyRequestKey();
  }
  function selectedPlanRequiresPartyOptions() {
    // A No Ruleset party comes from character cards, not a Ruleset's party options, even when the
    // selected Plan is a saved No Ruleset Plan from the catalogue.
    return !isNoRuleset() && Boolean(selectedCampaignPlan());
  }
  function campaignPartySelectionProblem() {
    if (!selectedPlanRequiresPartyOptions()) return null;
    if (currentCampaignPartyRepair()) return currentCampaignPartyRepair().message;
    if (!campaignPartyOptionsReady()) {
      return state.campaignPartyOptionsStatus === 'loading'
        ? 'The characters are still loading…'
        : 'The characters for this adventure couldn’t be loaded. Go back and choose it again.';
    }
    const options = state.campaignPartyOptions || {};
    const policy = selectedStartingPartyPolicy();
    const minimum = Number(policy.custom_companions?.minimum ?? 0);
    const maximum = Number(policy.custom_companions?.maximum ?? 0);
    const count = selectedCustomCompanionInputs().length;
    const companionsWanted = minimum === 1 ? 'one companion' : `${minimum} companions`;
    const player = (options.player_archetypes || []).find(
      (/** @type {JsonRecord} */ item) => item.id === $('rift-archetype').value,
    );
    if (!player || player.campaign_ready === false) {
      return count < minimum
        ? `Choose a Player Character and at least ${companionsWanted} to continue.`
        : 'Choose a Player Character to continue.';
    }
    const required = Array.isArray(policy.required_companions) ? policy.required_companions : [];
    const missingRequired = required.some((/** @type {JsonRecord} */ reference) => {
      const item = (options.companions || []).find((/** @type {JsonRecord} */ candidate) =>
        referenceMatches(candidate.source_ref, reference),
      );
      return !item || item.campaign_ready === false;
    });
    if (missingRequired) {
      // The party step offers Builder for a companion that only needs finishing.
      const finish = $('complete-required-characters-btn');
      return finish.hidden
        ? 'A companion who comes with this adventure couldn’t be found. Go back and choose another adventure.'
        : 'A companion who comes with this adventure isn’t ready to play. ' +
            `Press “${finish.textContent.trim()}”, or go back and choose another adventure.`;
    }
    if (count < minimum) return `Choose at least ${companionsWanted} to continue.`;
    return count > maximum ? `Choose no more than ${maximum} companion${maximum === 1 ? '' : 's'} to continue.` : null;
  }
  function updateCampaignPartyActionAvailability() {
    const repair = currentCampaignPartyRepair();
    $('construction-party-repair').hidden = !repair;
    $('construction-party-repair-message').textContent = repair?.message || '';
    updateCharacterProfileControls();
    const step = currentConstructionStepId();
    const problem = campaignPartySelectionProblem();
    const ready = !problem;
    // A grey button says why beside it; the repair notice above already carries its own reason.
    $('construction-party-needed').textContent =
      problem && !repair && (step === 'participants' || step === 'review') ? problem : '';
    if (step === 'participants') {
      $('construction-next-btn').disabled = !ready;
    }
    if (step === 'review') {
      $('begin-construction-btn').disabled = !ready || state.campaignConfirmationPending;
    }
  }
  // Keep repair scoped to the selected Interview and content, never another open session.
  function currentCampaignPartyRepair() {
    const repair = state.campaignPartyRepair;
    return repair &&
      repair.campaignId === state.activeCampaignId &&
      repair.sessionId === state.activeSessionId &&
      repair.key === campaignPartyRequestKey()
      ? repair
      : null;
  }
  // Reselection changes only the visible draft; the ordinary Continue action saves the answer.
  function reselectCampaignParty() {
    if (!currentCampaignPartyRepair() || !campaignPartyOptionsReady()) return;
    state.campaignPartyRepair = null;
    renderCampaignPartyOptions(state.campaignPartyOptions, null);
    if (constructionStepIds.indexOf(currentConstructionStepId()) > constructionStepIds.indexOf('participants')) {
      void navigateConstructionInterview('participants');
    }
    updateCampaignPartyActionAvailability();
  }
  /** @param {{ preserveSelection?: JsonRecord | null, savedTarget?: JsonRecord | null }} [options] */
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
    const stillCurrent = () =>
      generation === state.campaignPartyOptionsGeneration &&
      key === campaignPartyRequestKey() &&
      campaignId === state.activeCampaignId &&
      sessionId === state.activeSessionId;
    state.campaignPartyOptionsKey = key;
    state.campaignPartyOptionsStatus = 'loading';
    renderCampaignPartyOptions(null, selection, 'Loading campaign party choices…');
    updateCampaignPartyActionAvailability();
    if (!state.bridge?.campaign_party_options || !rulesetSelection || !settingId || !planId || planId === 'custom') {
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
      const missingCompanions = (selection?.companion_ids || []).filter(
        (/** @type {string} */ id) =>
          !(options.companions || []).some(
            (/** @type {JsonRecord} */ item) => item.id === id && item.campaign_ready !== false,
          ),
      );
      const missingPlayer =
        selection?.archetype_id &&
        !(options.player_archetypes || []).some(
          (/** @type {JsonRecord} */ item) => item.id === selection.archetype_id && item.campaign_ready !== false,
        );
      const targetChanged = savedTarget && !partySourceIdentityMatches(savedTarget, selectedPartySourceIdentity());
      // Only a party this Interview saved can have gone missing. One that merely stood in the form, such as
      // the last Plan's own Player Character, is left behind with that Plan.
      const partySaved = savedTarget || state.constructionAnswers.participants;
      if (targetChanged || (partySaved && (missingCompanions.length || missingPlayer))) {
        state.campaignPartyRepair = {
          campaignId,
          sessionId,
          key,
          message:
            (targetChanged
              ? 'The selected campaign content has changed since this Interview was saved. '
              : 'A saved Player Character or companion is unavailable for the current content. ' +
                'The selected content may have changed. ') +
            'Your saved answers and character files are kept. ' +
            'Choose Reselect party to select compatible characters or bring in a character card.',
        };
      }
      renderCampaignPartyOptions(options, selection);
      updateCampaignPartyActionAvailability();
      return options;
    } catch (e) {
      if (!stillCurrent()) return null;
      state.campaignPartyOptionsStatus = 'error';
      renderCampaignPartyOptions(null, null, friendlyCommandError('Campaign party choices are unavailable', e));
      updateCampaignPartyActionAvailability();
      return null;
    }
  }
  // General sources are selectable only for adaptation, never as ready party members.
  function renderCharacterProfiles() {
    const select = $('character-profile-select');
    if (!select) return;
    const previous = select.value;
    const profiles = (state.campaignCreationCatalog || []).filter(
      (/** @type {JsonRecord} */ item) => item.kind === 'character_profile',
    );
    select.innerHTML =
      '<option value="">Choose a character card</option>' +
      profiles
        .map(
          (/** @type {JsonRecord} */ item) =>
            `<option value="${escapeHtml(item.id)}">` +
            `${escapeHtml(item.name)} · ${escapeHtml(item.id.slice(-8))} — needs game stats</option>`,
        )
        .join('');
    select.value = profiles.some((/** @type {JsonRecord} */ item) => item.id === previous) ? previous : '';
    updateCharacterProfileControls();
    // A card made or imported while the No Ruleset party step is open appears in its lists.
    if (isNoRuleset()) renderNoRulesetPartyOptions();
  }
  // Match the Companion allowance and keep new-chat launch activity scoped to its Interview.
  function updateCharacterProfileControls() {
    const group = $('character-profile-picker'),
      select = $('character-profile-select');
    const button = $('adapt-character-profile-btn'),
      summary = $('character-profile-summary'),
      face = $('character-profile-face');
    if (!group || !select || !button || !summary) return;
    const profiles = (state.campaignCreationCatalog || []).filter(
      (/** @type {JsonRecord} */ item) => item.kind === 'character_profile',
    );
    const profile = profiles.find((/** @type {JsonRecord} */ item) => item.id === select.value);
    const maximum = Number(selectedStartingPartyPolicy().custom_companions?.maximum ?? 0);
    const allowed = campaignPartyOptionsReady() && maximum > selectedCustomCompanionInputs().length;
    const busy = state.builderLaunchPending.has(state.activeSessionId) || selectedSessionIsWorking();
    group.hidden = !allowed;
    select.disabled = busy || !profiles.length;
    button.disabled = !allowed || busy || !profile;
    $('rift-create-companion').disabled = busy;
    if (face) face.innerHTML = profile ? characterFace(profile.name, profile.portrait) : '';
    summary.textContent = profile
      ? `${characterSummary(profile)} Builder gives them game stats for this adventure; the card stays as it is.`.trim()
      : profiles.length
        ? 'Choose a card to bring in as a companion; the card stays as it is.'
        : 'Import a character card in Settings, or save one in a Builder chat, to bring them in here.';
  }
  async function adaptSelectedCharacterProfile() {
    updateCharacterProfileControls();
    if ($('adapt-character-profile-btn').disabled) return;
    const profile = (state.campaignCreationCatalog || []).find(
      (/** @type {JsonRecord} */ item) =>
        item.kind === 'character_profile' && item.id === $('character-profile-select').value,
    );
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
      setInlineStatus(
        'Create New opens a saved Builder chat. Return to this interview whenever you are ready.',
        'construction',
      );
    }
    void refreshCampaignPartyOptions({ preserveSelection: selection });
  }
  function selectedStartingPartyPolicy() {
    return (
      state.campaignPartyOptions?.starting_party ||
      selectedCampaignPlan()?.starting_party || {
        player_character: { mode: 'compatible' },
        required_companions: [],
        custom_companions: { minimum: 0, maximum: 5 },
      }
    );
  }
  /** @param {JsonRecord | null | undefined} left @param {JsonRecord | null | undefined} right */
  function referenceMatches(left, right) {
    return Boolean(left && right && left.id === right.id && left.path === right.path);
  }
  function selectedCustomCompanionInputs() {
    return [...$('rift-companions').querySelectorAll('input[type="checkbox"]')].filter(
      (input) => input.checked && input.dataset.required !== 'true',
    );
  }
  function enforceCompanionMaximum() {
    const policy = selectedStartingPartyPolicy();
    const maximum = Number(policy.custom_companions?.maximum ?? 0);
    const inputs = [...$('rift-companions').querySelectorAll('input[type="checkbox"]')];
    const selectedCustom = inputs.filter((input) => input.checked && input.dataset.required !== 'true');
    inputs.forEach((input) => {
      if (input.dataset.profileRequired === 'true') {
        input.checked = false;
        input.disabled = true;
      } else if (input.dataset.required === 'true') {
        input.checked = true;
        input.disabled = true;
      } else if (input.dataset.starterTwin === 'true') {
        input.checked = false;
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
      const fixed = archetypes.find((/** @type {JsonRecord} */ item) =>
        referenceMatches(item.source_ref, playerPolicy.character),
      );
      [...$('rift-archetype').options].forEach((option) => {
        option.hidden = option.value !== fixed?.id;
      });
      $('rift-archetype').value = fixed?.campaign_ready === false ? '' : fixed?.id || '';
      $('rift-archetype').disabled = true;
      $('rift-create-player').hidden = true;
    } else {
      [...$('rift-archetype').options].forEach((option) => {
        option.hidden = false;
      });
      $('rift-archetype').disabled = false;
      $('rift-create-player').hidden = false;
      const current = archetypes.find((/** @type {JsonRecord} */ item) => item.id === $('rift-archetype').value);
      if (!current || current.campaign_ready === false) {
        $('rift-archetype').value = '';
      }
    }

    const required = Array.isArray(policy.required_companions) ? policy.required_companions : [];
    const minimum = Number(policy.custom_companions?.minimum ?? 0);
    const maximum = Number(policy.custom_companions?.maximum ?? 0);
    const inputs = [...$('rift-companions').querySelectorAll('input[type="checkbox"]')];
    inputs.forEach((input) => {
      const item = (state.campaignPartyOptions.companions || []).find(
        (/** @type {JsonRecord} */ candidate) => candidate.id === input.value,
      );
      const isRequired = required.some((/** @type {JsonRecord} */ reference) =>
        referenceMatches(item?.source_ref, reference),
      );
      input.dataset.required = isRequired ? 'true' : 'false';
      // A built-in starter is offered in both roles: hide the companion form of the chosen Player Character.
      const starterTwin =
        Boolean(input.dataset.starterPlayer) && input.dataset.starterPlayer === $('rift-archetype').value;
      input.dataset.starterTwin = starterTwin ? 'true' : 'false';
      const profileRequired = input.dataset.profileRequired === 'true';
      input.disabled = isRequired || profileRequired || starterTwin;
      if (profileRequired || starterTwin) input.checked = false;
      else if (isRequired) input.checked = true;
      const label = input.closest('label');
      if (label) {
        label.hidden = starterTwin || (!isRequired && maximum === 0 && input.dataset.reusable !== 'true');
      }
    });
    const custom = selectedCustomCompanionInputs();
    custom.slice(maximum).forEach((input) => {
      input.checked = false;
    });
    $('rift-companion-policy').textContent = required.length
      ? `(${required.length} required; choose ${minimum}–${maximum} additional)`
      : maximum === 0
        ? '(none allowed by this Campaign Plan)'
        : `(choose ${minimum}–${maximum})`;
    // With nothing to choose, say where companions come from instead of leaving an empty box.
    const choosable = inputs.filter(
      (input) =>
        input.dataset.required !== 'true' &&
        input.dataset.profileRequired !== 'true' &&
        input.dataset.starterTwin !== 'true',
    );
    const empty = $('rift-companions-empty');
    if (empty) {
      empty.hidden = maximum === 0 || choosable.length > 0;
      empty.textContent = empty.hidden
        ? ''
        : minimum > 0
          ? `This Campaign Plan needs at least ${minimum} companion${minimum === 1 ? '' : 's'}, and none is ` +
            'ready to choose yet. Use Create New Companion below: Builder makes one with you, and it then appears here.'
          : 'No companions are ready to choose yet. They are optional here; Create New Companion below makes one ' +
            'with Builder.';
    }
    offerFinder($('rift-companions'));
    enforceCompanionMaximum();
    updateCampaignPartyActionAvailability();
  }
  /** @param {JsonRecord} entry @param {JsonRecord} binding */
  function exactBindingMatches(entry, binding) {
    return Boolean(
      entry &&
      binding &&
      entry.package_id === binding.id &&
      entry.version === binding.version &&
      entry.sha256 === binding.content_sha256,
    );
  }
  /** @param {JsonRecord[]} catalog @param {string} rulesetSelection */
  function resolveCampaignCreationOptions(catalog, rulesetSelection, settingId = '') {
    const rulesetChoice =
      catalog.find(
        (item) =>
          item.kind === 'ruleset' &&
          (item.selection_id === rulesetSelection || item.selection_aliases?.includes(rulesetSelection)),
      ) || null;
    const sourceRuleset = rulesetChoice
      ? {
          id: rulesetChoice.id,
          version: rulesetChoice.version,
          content_sha256: rulesetChoice.content_sha256,
        }
      : null;
    const settings = rulesetChoice?.compatible_settings || [];
    const setting = settings.find((/** @type {JsonRecord} */ item) => item.id === settingId) || settings[0] || null;
    const ruleset = setting?.ruleset || sourceRuleset;
    const plans = catalog.filter(
      (item) =>
        item.kind === 'campaign_plan' &&
        (setting?.ruleset
          ? item.ruleset?.id === ruleset?.id && item.campaign_setting?.id === setting.id
          : exactBindingMatches(
              {
                package_id: ruleset?.id,
                version: ruleset?.version,
                sha256: ruleset?.content_sha256,
              },
              item.ruleset,
            ) &&
            exactBindingMatches(
              {
                package_id: setting?.id,
                version: setting?.version,
                sha256: setting?.content_sha256,
              },
              item.campaign_setting,
            )),
    );
    return { rulesetChoice, ruleset, settings, setting, plans };
  }
  function selectedCandidateSettingBindings() {
    return resolveCampaignCreationOptions(
      state.campaignCreationCatalog,
      $('construction-package').value,
      $('construction-setting').value,
    ).settings;
  }
  /**
   * A saved Plan's label beside its title: "Saved", or "Saved copy N" when other saved Plans in
   * `plans` (the list it is shown in; the creation catalogue by default) share its title, numbered
   * in the list's order. Players never see a content hash.
   * @param {any} plan @param {any[]} [plans]
   */
  function savedPlanCopyLabel(plan, plans = state.campaignCreationCatalog || []) {
    if (!plan?.reusable) return '';
    const sameTitle = plans.filter(
      (item) => item?.kind === 'campaign_plan' && item.reusable && item.title === plan.title,
    );
    const index = sameTitle.findIndex((item) => item.id === plan.id);
    return sameTitle.length > 1 && index > 0 ? `Saved copy ${index + 1}` : 'Saved';
  }
  // Browsing filters never write an Interview answer; only the existing Continue action does.
  /**
   * The Plan browser (campaign-plan-browser.js), created the first time it is shown.
   * @type {any}
   */
  let campaignPlanBrowser = null;
  function renderCampaignPlanBrowser() {
    const container = $('campaign-plan-browser');
    if (!container || !window.SylviaPlanBrowser) return;
    if (isNoRuleset()) {
      container.hidden = true;
      $('construction-template').hidden = false;
      return;
    }
    if (!campaignPlanBrowser) {
      campaignPlanBrowser = window.SylviaPlanBrowser.create(container, (/** @type {string} */ planId) => {
        $('construction-template').value = planId;
        updateConstructionMode();
      });
    }
    $('construction-template').hidden = true;
    container.hidden = false;
    campaignPlanBrowser.update({
      plans: resolveCampaignCreationOptions(
        state.campaignCreationCatalog,
        $('construction-package').value,
        $('construction-setting').value,
      ).plans,
      selectedId: $('construction-template').value,
      contextKey: [state.activeSessionId, $('construction-package').value, $('construction-setting').value].join('|'),
    });
  }
  function updateConstructionPlans() {
    if (isNoRuleset()) {
      renderNoRulesetPlanChoices();
      updateConstructionMode();
      return;
    }
    const previous = $('construction-template').value;
    const compatiblePlans = resolveCampaignCreationOptions(
      state.campaignCreationCatalog,
      $('construction-package').value,
      $('construction-setting').value,
    ).plans;
    $('construction-template').innerHTML =
      '<option value="">Choose a Campaign Plan…</option>' +
      compatiblePlans
        .map(
          (item) =>
            `<option value="${escapeHtml(item.id)}">${escapeHtml(item.title)}` +
            `${item.reusable ? ` · ${escapeHtml(savedPlanCopyLabel(item, compatiblePlans))}` : ''}</option>`,
        )
        .join('') +
      '<option value="custom">Create a new Campaign Plan…</option>';
    if (compatiblePlans.some((item) => item.id === previous)) {
      $('construction-template').value = previous;
    }
    updateConstructionMode();
  }
  function updateConstructionCompatibility() {
    const catalogSettings = new Map(
      state.campaignCreationCatalog
        .filter((/** @type {JsonRecord} */ item) => item.kind === 'campaign_setting')
        .map((/** @type {JsonRecord} */ item) => [`${item.id}|${item.version}`, item]),
    );
    const settings = selectedCandidateSettingBindings();
    $('construction-setting').innerHTML = settings.length
      ? settings
          .map((/** @type {JsonRecord} */ binding) => {
            const item = catalogSettings.get(`${binding.id}|${binding.version}`);
            const label = item?.title || `${binding.id} ${binding.version}`;
            return `<option value="${escapeHtml(binding.id)}">${escapeHtml(label)}</option>`;
          })
          .join('')
      : '<option value="">No compatible installed Setting</option>';
    updateConstructionPlans();
  }
  function constructionSections() {
    return [...$('construction-panel').querySelectorAll('[data-construction-step]')].filter(
      (section) =>
        ($('construction-package').value ||
          [
            'ruleset',
            'plan',
            'plan_contribution',
            'name',
            'participants',
            'boundaries_preferences',
            'specific_requests',
            'review',
          ].includes(section.dataset.stepId)) &&
        (!section.hasAttribute('data-contribution-step') ||
          Boolean(state.constructionContributions[section.dataset.stepId])),
    );
  }
  // Steps a player confirms together share a page. Each is still its own saved answer, in order.
  /** @type {Record<string, string>} */
  const CONSTRUCTION_PAGE_KEYS = {
    ruleset: 'rules',
    setting: 'rules',
    plan: 'adventure',
    name: 'adventure',
    boundaries_preferences: 'preferences',
    specific_requests: 'preferences',
  };
  /** The active steps' sections, grouped into pages of neighbouring steps with the same page key. */
  function constructionPages() {
    /** @type {HTMLElement[][]} */
    const pages = [];
    let previousKey = '';
    for (const section of constructionSections()) {
      const stepId = section.dataset.stepId || '';
      const key = CONSTRUCTION_PAGE_KEYS[stepId] || stepId;
      if (pages.length && key === previousKey) pages[pages.length - 1].push(section);
      else pages.push([section]);
      previousKey = key;
    }
    return pages;
  }
  /** @param {number} [page] */
  function constructionPageStepIds(page = state.constructionStep) {
    return (constructionPages()[page] || []).map((section) => section.dataset.stepId || '');
  }
  function currentConstructionStepId() {
    return constructionPageStepIds()[0] || 'ruleset';
  }
  /** The chosen companions by name, in the order the party step lists them. */
  function chosenCompanionNames() {
    const noRuleset = isNoRuleset();
    const { companion_ids: chosen } = noRuleset ? noRulesetPartySelection() : selectedCampaignParty();
    /** @type {JsonRecord[]} */
    const records = noRuleset ? characterCards() : state.campaignPartyOptions?.companions || [];
    return chosen
      .map((/** @type {string} */ id) => records.find((record) => record.id === id)?.name || '')
      .filter(Boolean)
      .join(', ');
  }
  function constructionReviewText() {
    const ruleset = $('construction-package').selectedOptions[0]?.textContent || 'No Ruleset';
    const requests = $('construction-no-requests').checked
      ? 'No additional requests'
      : $('construction-premise').value.trim();
    const [from, to] = window.SylviaPlanBrowser?.writtenForLevels(selectedCampaignPlan()) || [];
    return [
      `Ruleset: ${ruleset}`,
      ...($('construction-package').value
        ? [
            `Setting: ${$('construction-setting').selectedOptions[0]?.textContent || ''}`,
            `Plan: ${$('construction-template').selectedOptions[0]?.textContent || ''}`,
          ]
        : []),
      ...(isNoRuleset() ? [`Plan: ${$('construction-template').selectedOptions[0]?.textContent || ''}`] : []),
      ...(from ? [`Written for: ${to ? `levels ${from} to ${to}` : `level ${from}`}`] : []),
      `Campaign: ${$('construction-name').value.trim()}`,
      ...(isNoRuleset()
        ? [`Player Character: ${noRulesetPartyName()}`, `Companions: ${chosenCompanionNames() || 'None'}`]
        : []),
      ...($('construction-package').value
        ? [`Player Character: ${selectedRiftPlayerName()}`, `Companions: ${chosenCompanionNames() || 'None'}`]
        : []),
      ...(campaignLorebookNames().length ? [`Lorebooks: ${campaignLorebookNames().join(', ')}`] : []),
      `Boundaries: ${$('construction-boundaries').value.trim() || 'None specified'}`,
      `Preferences: ${$('construction-preferences').value.trim() || 'None specified'}`,
      `Specific requests: ${requests || 'None'}`,
    ]
      .map((line) => `<div>${escapeHtml(line)}</div>`)
      .join('');
  }
  /** The party step says the level the chosen Plan is written for, before a character is chosen. */
  function renderWrittenFor() {
    const [from, to] = window.SylviaPlanBrowser?.writtenForLevels(selectedCampaignPlan()) || [];
    $('construction-written-for').hidden = !from;
    $('construction-written-for').textContent = !from
      ? ''
      : to
        ? `This adventure takes characters from level ${from} to level ${to}.`
        : `This adventure is written for level ${from} characters.`;
  }
  /** @param {number} page */
  function showConstructionStep(page) {
    applyNoRulesetPartyMode();
    renderWrittenFor();
    const pages = constructionPages();
    $('construction-panel')
      .querySelectorAll('[data-construction-step]')
      .forEach((/** @type {HTMLElement} */ section) => {
        section.hidden = true;
      });
    state.constructionStep = Math.max(0, Math.min(page, pages.length - 1));
    const shown = pages[state.constructionStep];
    shown.forEach((section) => {
      section.hidden = false;
    });
    const last = state.constructionStep === pages.length - 1;
    $('construction-progress').textContent = `Step ${state.constructionStep + 1} of ${pages.length}`;
    $('construction-back-btn').hidden = state.constructionStep === 0;
    $('construction-back-btn').disabled = false;
    $('construction-next-btn').hidden = last;
    // A party restriction belongs to that step, not to the earlier choices that repair it.
    $('construction-next-btn').disabled = false;
    $('begin-construction-btn').hidden = !last;
    if (last) {
      $('construction-review').innerHTML = constructionReviewText();
      $('save-reusable-plan-btn').hidden = !canSaveReusablePlan();
    }
    updateCampaignPartyActionAvailability();
    // The one-prompt box shows on a new No Ruleset Interview's first step.
    updateOnePromptStart();
    // Each page opens at its heading, wherever the one before was scrolled to, even when its first field is
    // below the window.
    $('chronology').scrollTop = 0;
    const focusable = shown[0].querySelector('select:not([hidden]), input:not([hidden]), textarea:not([hidden])');
    if (focusable) focusable.focus({ preventScroll: true });
  }
  /** Show the page that holds `stepId`. @param {string} stepId */
  function showConstructionStepId(stepId) {
    const index = constructionPages().findIndex((page) => page.some((section) => section.dataset.stepId === stepId));
    showConstructionStep(index >= 0 ? index : 0);
  }
  /** @param {string} [stepId] */
  function constructionStepIsValid(stepId = currentConstructionStepId()) {
    if (stepId === 'plan' && !$('construction-template').value) {
      setInlineStatus('Choose a Campaign Plan before continuing.', 'construction');
      return false;
    }
    if (stepId === 'plan' && $('construction-template').value === 'custom') {
      void startCreationSubflow('plan', 'Create a new Campaign Plan');
      return false;
    }
    if (stepId === 'setting' && !$('construction-setting').value) {
      setInlineStatus(
        selectedCandidateSettingBindings().length
          ? 'Choose a Campaign Setting before continuing.'
          : 'No compatible Setting is installed. Create one or go Back.',
        'construction',
      );
      return false;
    }
    if (stepId === 'name' && !$('construction-name').value.trim()) {
      setInlineStatus('Campaign name required', 'construction');
      return false;
    }
    if (stepId === 'name') {
      try {
        requireTextLength($('construction-name').value.trim(), 'Campaign name', 120);
      } catch (/** @type {any} */ error) {
        setInlineStatus(error.message, 'construction');
        return false;
      }
    }
    if (stepId === 'participants' && isNoRuleset()) {
      const partyProblem = noRulesetPartyProblem();
      if (partyProblem) setInlineStatus(partyProblem, 'construction');
      return !partyProblem;
    }
    if (stepId === 'participants') {
      const partyProblem = campaignPartySelectionProblem();
      if (partyProblem) {
        setInlineStatus(partyProblem, 'construction');
        return false;
      }
    }
    if (
      stepId === 'specific_requests' &&
      !$('construction-no-requests').checked &&
      !$('construction-premise').value.trim()
    ) {
      setInlineStatus('Enter a request or choose No additional requests', 'construction');
      return false;
    }
    if (stepId.endsWith('_contribution')) {
      const contribution = state.constructionContributions[stepId];
      if (!contribution) return false;
      const answers = contributionAnswer(stepId).value.answers;
      const missing = contribution.questions.some((/** @type {JsonRecord} */ question) => {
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
    'ruleset',
    'setting',
    'plan',
    'ruleset_contribution',
    'setting_contribution',
    'plan_contribution',
    'name',
    'participants',
    'boundaries_preferences',
    'specific_requests',
    'review',
  ];
  /** @param {string} stepId */
  function contributionAnswer(stepId) {
    const contribution = state.constructionContributions[stepId];
    /** @type {Record<string, string>} */
    const answers = {};
    /** @type {string[]} */
    const visible = [];
    if (!contribution) return { visible: '', value: { contribution_id: '', answers } };
    contribution.questions.forEach((/** @type {JsonRecord} */ question) => {
      const input = document.querySelector(
        `[data-contribution-step-id="${CSS.escape(stepId)}"]` +
          `[data-contribution-question-id="${CSS.escape(question.id)}"]`,
      );
      // Every contribution input sits in its question's label.
      if (!input || /** @type {Element} */ (input.closest('[data-contribution-question]')).hidden) return;
      const value = input.value.trim();
      if (!value) return;
      answers[question.id] = value;
      const label =
        question.type === 'choice'
          ? question.options.find((/** @type {JsonRecord} */ option) => option.id === value)?.label || value
          : value;
      visible.push(`${question.prompt} ${label}`);
    });
    return {
      visible: visible.join('; ') || 'No additional answers',
      value: { contribution_id: contribution.id, answers },
    };
  }
  /** @param {string} stepId @param {{ visible: string, value: any }} captured */
  function contributionNeedsAdaptive(stepId, captured) {
    const contribution = state.constructionContributions[stepId];
    if (!contribution) return false;
    const answers = captured.value.answers;
    return contribution.questions.some((/** @type {JsonRecord} */ question) => {
      const condition = question.condition;
      const active = !condition || answers[condition.question_id] === condition.equals;
      return active && question.adaptive && Object.hasOwn(answers, question.id);
    });
  }
  /** @param {string} stepId */
  function updateContributionConditions(stepId) {
    const contribution = state.constructionContributions[stepId];
    if (!contribution) return;
    const answers = contributionAnswer(stepId).value.answers;
    // A contribution step's section and its question labels are in the page once it has a contribution.
    const section = /** @type {Element} */ (document.querySelector(`[data-step-id="${stepId}"]`));
    contribution.questions.forEach((/** @type {JsonRecord} */ question) => {
      const wrapper = /** @type {Element} */ (section.querySelector(`[data-contribution-question="${question.id}"]`));
      const condition = question.condition;
      wrapper.hidden = Boolean(condition) && answers[condition.question_id] !== condition.equals;
    });
  }
  /** @param {string} stepId @param {JsonRecord} contribution */
  function renderContribution(stepId, contribution) {
    state.constructionContributions[stepId] = contribution;
    // Each contribution step's section, with its title and question list, is in the page.
    const section = /** @type {Element} */ (document.querySelector(`[data-step-id="${stepId}"]`));
    /** @type {Element} */ (section.querySelector('[data-contribution-title]')).textContent = contribution.title;
    const container = /** @type {Element} */ (section.querySelector('[data-contribution-questions]'));
    container.innerHTML = contribution.questions
      .map((/** @type {JsonRecord} */ question) => {
        const required = question.required ? ' required' : '';
        const control =
          question.type === 'choice'
            ? `<select data-contribution-step-id="${escapeHtml(stepId)}" ` +
              `data-contribution-question-id="${escapeHtml(question.id)}"${required}>` +
              `<option value="">Choose…</option>` +
              question.options
                .map(
                  (/** @type {JsonRecord} */ option) =>
                    `<option value="${escapeHtml(option.id)}">${escapeHtml(option.label)}</option>`,
                )
                .join('') +
              '</select>'
            : `<textarea rows="3" maxlength="2000" autocomplete="off" ` +
              `data-contribution-step-id="${escapeHtml(stepId)}" ` +
              `data-contribution-question-id="${escapeHtml(question.id)}"${required}></textarea>`;
        return (
          `<label data-contribution-question="${escapeHtml(question.id)}">` +
          `${escapeHtml(question.prompt)}${control}</label>`
        );
      })
      .join('');
    container.querySelectorAll('select, textarea').forEach((input) => {
      input.addEventListener('change', () => updateContributionConditions(stepId));
      input.addEventListener('input', () => updateContributionConditions(stepId));
    });
    updateContributionConditions(stepId);
  }
  /** @param {string} stepId */
  async function loadContribution(stepId) {
    if (!stepId.endsWith('_contribution') || !state.bridge?.guided_campaign_contribution || !state.activeSessionId)
      return null;
    const sessionId = state.activeSessionId;
    const revision = state.constructionRevision;
    const generation = state.constructionPanelGeneration;
    const contribution = await state.bridge.guided_campaign_contribution(sessionId, stepId);
    if (
      state.activeSessionId !== sessionId ||
      state.constructionRevision !== revision ||
      state.constructionPanelGeneration !== generation
    )
      return null;
    if (contribution) renderContribution(stepId, contribution);
    return contribution;
  }
  /** "; 2 lorebooks" for the party answer's text, or nothing. */
  function lorebookCount() {
    const count = campaignLorebookNames().length;
    return count ? `; ${count} lorebook${count === 1 ? '' : 's'}` : '';
  }
  /** Offer the lorebooks for the party as it is chosen now, in either kind of campaign. */
  function updateCampaignLorebooks() {
    /** @type {string[]} */
    let ids;
    if (isNoRuleset()) {
      const party = noRulesetPartySelection();
      ids = [party.player_character_id, ...party.companion_ids].filter(Boolean);
    } else {
      // A character made for a ruleset names the character card it came from.
      const options = state.campaignPartyOptions;
      const chosen = [
        ...(options?.player_archetypes || []).filter(
          (/** @type {JsonRecord} */ item) => item.id === $('rift-archetype').value,
        ),
        ...(options?.companions || []).filter((/** @type {JsonRecord} */ item) =>
          [...$('rift-companions').querySelectorAll('input[type="checkbox"]:checked')].some(
            (input) => input.value === item.id,
          ),
        ),
      ];
      ids = chosen.map((item) => item.source_profile?.artifact_id).filter(Boolean);
    }
    renderCampaignLorebooks(characterCards().filter((/** @type {JsonRecord} */ card) => ids.includes(card.id)));
  }
  /** @param {string} [stepId] @returns {{ visible: string, value: any }} */
  function constructionStepAnswer(stepId = currentConstructionStepId()) {
    if (stepId === 'ruleset') {
      const selected = $('construction-package').selectedOptions[0];
      return {
        visible: selected?.textContent || 'No Ruleset — narrative play',
        // A No Ruleset answer asks for the structured Interview: a Plan and a party.
        value: $('construction-package').value
          ? { candidate_id: $('construction-package').value }
          : { candidate_id: null, setup: 'structured' },
      };
    }
    if (stepId === 'setting') {
      const selected = $('construction-setting').selectedOptions[0];
      return {
        visible: selected?.textContent || 'No Campaign Setting',
        value: {
          setting_id: $('construction-setting').value || null,
          candidate_id:
            selectedCandidateSettingBindings().find(
              (/** @type {JsonRecord} */ item) => item.id === $('construction-setting').value,
            )?.candidate_id || null,
        },
      };
    }
    if (stepId === 'plan' && isNoRuleset()) {
      const choice = $('construction-template').value;
      const visible = $('construction-template').selectedOptions[0]?.textContent || choice;
      // A saved No Ruleset Plan is named by `saved_plan_id`: `plan_id` names a Ruleset's Plan.
      if (savedNoRulesetPlans().some((/** @type {JsonRecord} */ plan) => plan.id === choice)) {
        return { visible, value: { plan_id: null, plan_mode: 'saved', saved_plan_id: choice } };
      }
      return { visible, value: { plan_id: null, plan_mode: NO_RULESET_PLAN_CHOICES[choice] || choice } };
    }
    if (stepId === 'plan') {
      const selected = $('construction-template').selectedOptions[0];
      return {
        visible: selected?.textContent || $('construction-template').value,
        value: {
          plan_id: $('construction-template').value,
          ...(selectedPartySourceIdentity() ? { target_identity: selectedPartySourceIdentity() } : {}),
        },
      };
    }
    if (stepId.endsWith('_contribution')) return contributionAnswer(stepId);
    if (stepId === 'name') {
      const name = $('construction-name').value.trim();
      return { visible: name, value: { display_name: name } };
    }
    if (stepId === 'participants' && isNoRuleset()) {
      const party = noRulesetPartySelection();
      const count = party.companion_ids.length;
      return {
        visible: `${noRulesetPartyName(party)}; ${count} companion${count === 1 ? '' : 's'}${lorebookCount()}`,
        value: { ...party, ...campaignLorebookAnswer() },
      };
    }
    if (stepId === 'participants') {
      const companionIds = [...$('rift-companions').querySelectorAll('input[type="checkbox"]:checked')].map(
        (input) => input.value,
      );
      const playerName = selectedRiftPlayerName();
      return {
        visible: `${playerName}; ${companionIds.length} companion${companionIds.length === 1 ? '' : 's'}${lorebookCount()}`,
        value: {
          archetype_id: $('rift-archetype').value,
          companion_ids: companionIds,
          ...(selectedPartySourceIdentity() ? { target_identity: selectedPartySourceIdentity() } : {}),
          ...campaignLorebookAnswer(),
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
  /** @type {Record<string, string>} */
  const CONSTRUCTION_STEP_NAMES = {
    ruleset: 'Ruleset',
    setting: 'Setting',
    plan: 'Adventure',
    ruleset_contribution: 'Ruleset questions',
    setting_contribution: 'Setting questions',
    plan_contribution: 'Adventure questions',
    name: 'Name',
    participants: 'Party',
    boundaries_preferences: 'Boundaries and preferences',
    specific_requests: 'Requests',
  };
  // ---- What was typed and not saved ----
  // Continue saves a page to the campaign. Leaving the form any other way keeps what the player typed or chose
  // here, for the next time this draft is opened. Anything the campaign saves after that takes its place.
  const UNSAVED_ANSWERS_KEY = 'sylvia-gm-unsaved-construction-v1';
  /** @returns {Record<string, { revision: number, answers: JsonRecord, prompt: string }>} */
  function unsavedConstructions() {
    try {
      const saved = JSON.parse(localStorage.getItem(UNSAVED_ANSWERS_KEY) || '{}');
      return saved && typeof saved === 'object' && !Array.isArray(saved) ? saved : {};
    } catch {
      return {};
    }
  }
  /** The steps that choose the rules and the adventure. A change in one gives the later ones another meaning. */
  const SOURCE_STEPS = ['ruleset', 'setting', 'plan'];
  /**
   * Whether the player chose something else than what is saved. Changed content of the same choice isn't that.
   * @param {string} stepId @param {JsonRecord} value
   */
  function answerDiffers(stepId, value) {
    const saved = state.constructionAnswers[stepId]?.value;
    if (!saved) return true;
    if (stepId === 'ruleset') {
      const { rulesetChoice } = resolveCampaignCreationOptions(state.campaignCreationCatalog, saved.candidate_id);
      return (rulesetChoice?.selection_id || saved.candidate_id || null) !== value.candidate_id;
    }
    if (stepId === 'setting') return (saved.setting_id || null) !== value.setting_id;
    /** @param {JsonRecord} answer */
    const plain = (answer) =>
      JSON.stringify(answer, (key, item) => {
        if (key === 'target_identity') return undefined;
        if (!item || typeof item !== 'object' || Array.isArray(item)) return item;
        const names = Object.keys(item).sort();
        return Object.fromEntries(names.map((name) => [name, item[name]]));
      });
    return plain(saved) !== plain(value);
  }
  /**
   * Whether the step holds a choice of the player's, not what the form shows before one.
   * @param {string} stepId @param {JsonRecord} value
   */
  function answerIsChosen(stepId, value) {
    if (stepId === 'plan') return Boolean($('construction-template').value);
    if (stepId === 'name') return !state.constructionNameSuggested;
    if (stepId.endsWith('_contribution')) return Object.keys(value.answers).length > 0;
    if (stepId !== 'participants') return true;
    return Object.entries(value).some(
      ([key, item]) => key !== 'target_identity' && (Array.isArray(item) ? item.length > 0 : Boolean(item)),
    );
  }
  /** The form's answers on every step that differ from the campaign's saved ones, by step. */
  function unsavedAnswers() {
    const steps = constructionPages().flatMap((_, page) => constructionPageStepIds(page));
    /** @type {JsonRecord} */
    const answers = {};
    let moved = false;
    // A list that has nothing selected, not even its empty entry, couldn't show the saved Ruleset or Setting: it is no
    // longer installed. What the form then has for the adventure and its party isn't the player's choice either.
    const selected = (/** @type {string} */ id) => $(id).selectedOptions.length > 0;
    const unshown = !selected('construction-package') || (!isNoRuleset() && !selected('construction-setting'));
    for (const stepId of steps.filter((id) => id !== 'review')) {
      if (unshown && (SOURCE_STEPS.includes(stepId) || stepId === 'participants')) continue;
      // Another adventure asks its own questions.
      if (moved && stepId.endsWith('_contribution')) continue;
      // Characters still loading, or in need of repair, aren't the player's choice of a party.
      const partyUnready = !campaignPartyOptionsReady() || currentCampaignPartyRepair();
      if (stepId === 'participants' && !isNoRuleset() && partyUnready) continue;
      const { value } = constructionStepAnswer(stepId);
      // An answer that was saved can also be taken back. A list with no adventure chosen is only not filled in.
      const emptied = state.constructionAnswers[stepId] && stepId !== 'plan';
      if (!emptied && !answerIsChosen(stepId, value)) continue;
      const source = SOURCE_STEPS.includes(stepId);
      if (!(moved && source) && !answerDiffers(stepId, value)) continue;
      answers[stepId] = value;
      if (source) moved = true;
    }
    return answers;
  }
  /** Keep them. Returns whether they are kept, or there was nothing to keep. */
  function keepUnsavedConstruction() {
    const campaignId = state.constructionDraftId;
    const open = $('construction-panel').parentElement === $('chronology') && !$('construction-panel').hidden;
    // A form still being filled in from the saved draft, or a one-prompt build's own screen, has nothing typed here.
    if (!open || !campaignId || state.constructionRestoreInProgress || !$('one-prompt-panel').hidden) return true;
    const kept = unsavedConstructions();
    kept[campaignId] = {
      revision: state.constructionRevision,
      answers: unsavedAnswers(),
      prompt: $('one-prompt-text').value,
    };
    try {
      localStorage.setItem(UNSAVED_ANSWERS_KEY, JSON.stringify(kept));
      return true;
    } catch {
      return false;
    }
  }
  /** Remove what is kept for these campaigns. @param {string[]} campaignIds */
  function forgetUnsavedConstructions(campaignIds) {
    if (!campaignIds.length) return;
    const kept = unsavedConstructions();
    for (const campaignId of campaignIds) delete kept[campaignId];
    try {
      if (Object.keys(kept).length) localStorage.setItem(UNSAVED_ANSWERS_KEY, JSON.stringify(kept));
      else localStorage.removeItem(UNSAVED_ANSWERS_KEY);
    } catch {
      // Storage that can't be written is tried again when the campaigns are next read.
    }
  }
  /** Put them back in the form over the saved ones. They stay unsaved until Continue. @param {JsonRecord} answers */
  function restoreUnsavedAnswers(answers) {
    const ruleset = answers.ruleset?.candidate_id;
    // A Ruleset removed since it was chosen takes what was chosen for it along. The player's own words stay.
    if (ruleset && !resolveCampaignCreationOptions(state.campaignCreationCatalog, ruleset).rulesetChoice)
      for (const stepId of [...SOURCE_STEPS, 'participants']) delete answers[stepId];
    for (const stepId of constructionStepIds.filter((id) => answers[id])) {
      const value = answers[stepId];
      // The characters of a Ruleset's adventure aren't listed yet; its party is chosen when they are.
      if (stepId === 'participants' && !isNoRuleset()) {
        restoreCampaignLorebooks(value);
        continue;
      }
      const saved = state.constructionAnswers[stepId];
      restoreConstructionAnswer(stepId, { interview_value: value });
      if (saved) state.constructionAnswers[stepId] = saved;
      else delete state.constructionAnswers[stepId];
    }
  }
  // Continue saves the page's answers in step order. An unchanged answer is saved again only when
  // an earlier answer on the page changed, because the owner detaches the answers after a change.
  async function advanceConstructionInterview() {
    if ($('construction-next-btn').disabled) return;
    const pageSteps = constructionPageStepIds().filter((stepId) => stepId !== 'review');
    if (!pageSteps.length || !pageSteps.every((stepId) => constructionStepIsValid(stepId))) return;
    const answers = pageSteps.map((stepId) => ({ stepId, captured: constructionStepAnswer(stepId) }));
    const firstChanged = answers.findIndex(({ stepId, captured }) => {
      const previous = state.constructionAnswers[stepId];
      return !previous || JSON.stringify(previous.value) !== JSON.stringify(captured.value);
    });
    if (firstChanged < 0) {
      const nextPage = constructionPageStepIds(state.constructionStep + 1);
      await navigateConstructionInterview(nextPage[0] || 'review');
      return;
    }
    const toSave = answers.slice(firstChanged);
    const firstStep = toSave[0].stepId;
    const firstStepIndex = constructionStepIds.indexOf(firstStep);
    const affectedSteps = constructionStepIds
      .slice(firstStepIndex + 1)
      .filter((stepId) => state.constructionAnswers[stepId] && !pageSteps.includes(stepId));
    if (
      state.constructionAnswers[firstStep] &&
      affectedSteps.length &&
      !(await askInApp({
        message:
          'Changing this answer clears your later answers for: ' +
          `${affectedSteps.map((stepId) => CONSTRUCTION_STEP_NAMES[stepId] || stepId).join(', ')}. ` +
          'Builder chats and saved characters are kept. Continue?',
        confirmLabel: 'Continue',
      }))
    )
      return;
    if (
      !state.bridge ||
      !state.bridge.advance_guided_campaign_draft ||
      !state.constructionDraftId ||
      !state.activeSessionId
    )
      return;
    const campaignId = state.constructionDraftId;
    const sessionId = state.activeSessionId;
    const generation = state.constructionPanelGeneration;
    const stillSelected = () =>
      state.activeCampaignId === campaignId &&
      state.activeSessionId === sessionId &&
      state.constructionPanelGeneration === generation;
    $('construction-next-btn').disabled = true;
    setInlineStatus('Saving…', 'construction');
    $('construction-back-btn').disabled = true;
    try {
      let nextStep = '';
      for (const [index, { stepId: currentStep, captured }] of toSave.entries()) {
        if (
          currentStep === 'specific_requests' &&
          $('construction-package').value &&
          !captured.value.no_additional_requests
        ) {
          await startCreationSubflow('campaign_customization', captured.visible);
          return;
        }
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
        const currentStepIndex = constructionStepIds.indexOf(currentStep);
        constructionStepIds.slice(currentStepIndex + 1).forEach((stepId) => {
          delete state.constructionAnswers[stepId];
          if (stepId.endsWith('_contribution')) delete state.constructionContributions[stepId];
        });
        state.constructionAnswers[currentStep] = captured;
        if (currentStep === 'ruleset' || currentStep === 'setting') renderSidebarState();
        if (currentStep === 'participants') {
          clearPendingPartySelection(localStorage, campaignId, sessionId);
        }
        // A party picked for another adventure, and never saved, stays behind with it.
        if (
          currentStep === 'plan' &&
          !loadPendingPartySelection(localStorage, campaignId, sessionId, selectedPartySourceIdentity())
        ) {
          clearPendingPartySelection(localStorage, campaignId, sessionId);
        }
        await loadContribution(result.current_step);
        if (!stillSelected()) return;
        if (currentStep.endsWith('_contribution') && contributionNeedsAdaptive(currentStep, captured)) {
          await startCreationSubflow('adaptive_interpretation', captured.visible, result.answer_message_id);
          return;
        }
        nextStep = result.current_step;
        if (currentStep === 'name') {
          await refreshCampaignIndex();
          if (!stillSelected()) return;
          const renamed = selectedIndexEntry();
          if (renamed) {
            $('session-title').textContent = renamed.display_name || 'Campaign';
          }
        }
        // The owner may ask a question the page didn't show, such as a chosen Plan's own questions.
        const expected = toSave[index + 1]?.stepId;
        if (expected && nextStep !== expected) break;
      }
      showConstructionStepId(nextStep);
      setInlineStatus('Saved', 'construction');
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
  // A Builder chat opened from an Interview offers the way back to it, with the character it
  // saved already chosen.
  function updateCampaignReturnControl() {
    const button = $('back-to-campaign-setup-btn');
    if (!button) return;
    const back = state.builderCampaignReturn;
    const draft =
      back && state.campaigns.find((/** @type {JsonRecord} */ entry) => entry.campaign_id === back.campaignId);
    const available =
      Boolean(back) &&
      back.sessionId === state.activeSessionId &&
      state.activeSessionRole === 'builder' &&
      !state.activeCampaignId &&
      draft?.availability === 'draft';
    button.hidden = !available;
    if (!available) return;
    button.textContent = back.character
      ? `Back to campaign setup with ${back.character.name}`
      : 'Back to campaign setup';
  }
  async function returnToCampaignSetup() {
    const back = state.builderCampaignReturn;
    if (!back || back.sessionId !== state.activeSessionId) return;
    state.pendingPartyChoice = back.character ? { campaignId: back.campaignId, ...back.character } : null;
    await openCampaign(back.campaignId, back.parentSessionId);
  }
  /** What the last pending party choice told the player, kept so a resumed Draft says it too. */
  let partyChoiceNotice = '';
  /**
   * The character a Builder chat saved, chosen once the party step lists it. Returns whether the
   * pending choice was settled by these options.
   * @param {JsonRecord | null} template
   */
  function applyPendingPartyChoice(template) {
    partyChoiceNotice = '';
    const pending = state.pendingPartyChoice;
    if (!pending || !template || pending.campaignId !== state.activeCampaignId) return false;
    state.pendingPartyChoice = null;
    const companion = pending.kind === 'companion';
    const item = (companion ? template.companions : template.player_archetypes)?.find(
      (/** @type {JsonRecord} */ row) => row.id === pending.id && row.campaign_ready !== false,
    );
    if (!item) {
      partyChoiceNotice = `${pending.name} is saved, but doesn’t fit this adventure’s rules and world. Choose another character.`;
      setInlineStatus(partyChoiceNotice, 'construction');
      return true;
    }
    if (companion) {
      const input = /** @type {HTMLInputElement[]} */ ([
        ...$('rift-companions').querySelectorAll('input[type="checkbox"]'),
      ]).find((candidate) => candidate.value === pending.id);
      if (input) input.checked = true;
    } else {
      $('rift-archetype').value = pending.id;
    }
    partyChoiceNotice = `${pending.name} is in your party. Check it, then Continue.`;
    setInlineStatus(partyChoiceNotice, 'construction');
    return true;
  }
  /**
   * @param {string} purpose
   * @param {string} visibleAnswer
   * @param {string | null} [triggerMessageId]
   * @param {JsonRecord | null} [profile]
   * @param {JsonRecord | null} [character]
   */
  async function startCreationSubflow(
    purpose,
    visibleAnswer,
    triggerMessageId = null,
    profile = null,
    character = null,
  ) {
    if (
      !state.bridge ||
      !state.bridge.start_guided_creation_subflow ||
      !state.constructionDraftId ||
      !state.activeSessionId
    )
      return;
    const parentSessionId = state.activeSessionId;
    if (state.builderLaunchPending.has(parentSessionId)) return;
    state.builderLaunchPending.add(parentSessionId);
    updateCharacterProfileControls();
    try {
      // These purposes open an independent Builder chat whose first call starts by
      // itself, so its settings are chosen first. Other Builder chats wait for a message.
      let start = null;
      if (['ruleset', 'setting', 'plan', 'player_character', 'companion'].includes(purpose)) {
        start =
          newCampaignChatStart(state.constructionDraftId) ||
          (await chooseChatStart({
            role: 'builder',
            title: 'Start Builder chat',
            action: 'Start Builder',
            model: selectedModelChoice() || newChatModelChoice(),
          }));
        if (!start) {
          setInlineStatus('Builder chat not started. Nothing was sent to the model.', 'construction');
          return;
        }
        rememberNewCampaignChatStart(state.constructionDraftId, start);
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
        ...(start?.provider_id
          ? {
              provider_id: start.provider_id,
              model_id: start.model_id,
              reasoning_effort: start.reasoning_effort,
              speed: start.speed,
            }
          : {}),
        ...(profile ? { character_profile_id: profile.id, character_profile_sha256: profile.content_sha256 } : {}),
        ...(character
          ? { character_artifact_id: character.id, character_artifact_sha256: character.content_sha256 }
          : {}),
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
      setInlineStatus(friendlyCommandError('Creation Subflow could not open', e), 'construction');
    } finally {
      state.builderLaunchPending.delete(parentSessionId);
      updateCharacterProfileControls();
    }
  }
  // New Campaign asks for a model, effort and speed once: the first Builder chat a Draft opens
  // remembers its choice for the Draft's later Builder chats and its Game Master.
  /**
   * @param {string | null} campaignId
   * @param {JsonRecord} start
   */
  function rememberNewCampaignChatStart(campaignId, start) {
    if (campaignId && start?.provider_id) state.newCampaignChatStart = { campaignId, start };
  }
  /**
   * The Draft's remembered choice, while its model is still configured.
   * @param {string | null} campaignId
   * @returns {JsonRecord | null}
   */
  function newCampaignChatStart(campaignId) {
    const remembered = state.newCampaignChatStart;
    if (!campaignId || remembered?.campaignId !== campaignId) return null;
    const { provider_id: providerId, model_id: modelId } = remembered.start;
    const configured = state.modelChoices.some(
      (/** @type {JsonRecord} */ choice) => choice.provider_id === providerId && choice.model_id === modelId,
    );
    return configured ? remembered.start : null;
  }
  /** @param {boolean} useResult */
  async function returnCreationSubflow(useResult) {
    const subflow = state.activeCreationSubflow;
    if (!subflow || !state.bridge || !state.bridge.return_guided_creation_subflow) return;
    setInlineStatus(
      useResult ? 'Validating and using Builder result…' : 'Returning to Campaign Interview…',
      'construction',
    );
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
      setInlineStatus(
        useResult
          ? 'Builder result selected · Campaign Draft saved'
          : 'Campaign Interview resumed without using Builder work',
        'construction',
      );
    } catch (e) {
      setInlineStatus(
        friendlyCommandError(useResult ? 'Builder result is not ready to use' : 'Could not return', e),
        'construction',
      );
    }
  }
  /**
   * Whether this Interview made a Plan it can save for reuse: one a used subflow derived, or a No
   * Ruleset Plan made in this Interview's Builder chat, which the owner reads there.
   */
  function canSaveReusablePlan() {
    return (
      state.hasDerivedCampaignPlan || (isNoRuleset() && state.constructionAnswers.plan?.value?.plan_mode === 'builder')
    );
  }
  async function saveReusableCampaignPlan() {
    if (
      !canSaveReusablePlan() ||
      !state.bridge?.save_reusable_campaign_plan ||
      !state.constructionDraftId ||
      !state.activeSessionId
    )
      return;
    const suggested = `${$('construction-name').value.trim() || 'Campaign'} Plan`;
    // A No Ruleset Plan's party is never part of it: the party is the Interview's own step.
    const message = isNoRuleset()
      ? 'Save a reusable copy of this No Ruleset Campaign Plan? Its world and GM-only story ' +
        'secrets are kept; your party and your boundaries and requests are not. The current ' +
        'campaign will not be changed.'
      : 'Save a reusable sibling? Sylvia will remove the current party and known private ' +
        'Interview overlays while preserving reusable GM-only story secrets. The current ' +
        'campaign will not be changed.';
    const title = await askInApp({
      title: 'Save as New Campaign Plan',
      message,
      field: { label: 'Name the reusable Campaign Plan', value: suggested },
      confirmLabel: 'Save',
    });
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
        (/** @type {JsonRecord} */ item) => item.kind === 'campaign_plan' && item.reusable === true,
      );
      // The saved copy is offered in the No Ruleset Plan step at once; the choice stays as it was.
      if (isNoRuleset()) renderNoRulesetPlanChoices();
      setInlineStatus(`Saved ${saved.title} as a reusable Campaign Plan · current Draft unchanged`, 'construction');
    } catch (e) {
      setInlineStatus(friendlyCommandError('Reusable Campaign Plan could not be saved', e), 'construction');
    } finally {
      $('save-reusable-plan-btn').disabled = false;
    }
  }
  async function retreatConstructionInterview() {
    if (state.constructionStep > 0) {
      await navigateConstructionInterview(constructionPageStepIds(state.constructionStep - 1)[0]);
    }
  }
  // Cursor movement preserves answers; saving a changed answer owns downstream invalidation.
  /** @param {string} targetStep */
  async function navigateConstructionInterview(targetStep) {
    if (
      !state.bridge?.navigate_guided_campaign_draft ||
      !state.constructionDraftId ||
      !state.activeSessionId ||
      $('construction-back-btn').disabled
    )
      return;
    const campaignId = state.constructionDraftId;
    const sessionId = state.activeSessionId;
    const generation = state.constructionPanelGeneration;
    const stillSelected = () =>
      state.activeSessionId === sessionId &&
      state.constructionDraftId === campaignId &&
      state.constructionPanelGeneration === generation;
    $('construction-back-btn').disabled = true;
    $('construction-next-btn').disabled = true;
    setInlineStatus('Saving…', 'construction');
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
      setInlineStatus('Saved', 'construction');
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
  // A Setting by its installed title, not its package ID; a pre-release version isn't shown.
  /** @param {string} id @param {string} version */
  function settingDisplayLabel(id, version) {
    const settings = (state.campaignCreationCatalog || []).filter(
      (/** @type {JsonRecord} */ entry) => entry.kind === 'campaign_setting',
    );
    const item =
      settings.find((/** @type {JsonRecord} */ entry) => entry.id === id && entry.version === version) ||
      settings.find((/** @type {JsonRecord} */ entry) => entry.id === id);
    const name = item?.title || id;
    return version.includes('-') ? name : `${name} ${version}`;
  }
  /** @param {JsonRecord} item */
  function reusableCharacterTargetLabel(item) {
    if (item?.reusable !== true) return '';
    /**
     * @type {(label: string, value: JsonRecord | undefined,
     *   format: (id: string, version: string) => string) => string}
     */
    const binding = (label, value, format) =>
      value && typeof value.id === 'string' && typeof value.version === 'string' && value.id && value.version
        ? `${label}: ${format(value.id, value.version)}`
        : '';
    return [
      binding('Saved Ruleset', item.ruleset, (id, version) => `${rulesetPackageName(id)} ${version}`),
      binding('Setting', item.campaign_setting, settingDisplayLabel),
    ]
      .filter(Boolean)
      .join(' · ');
  }
  /**
   * @param {JsonRecord | null} template
   * @param {JsonRecord | null} [selection]
   * @param {string} [fallbackDescription]
   */
  function renderCampaignPartyOptions(template, selection = null, fallbackDescription = '') {
    state.campaignPartyOptions = template;
    $('complete-required-characters-btn').hidden = ![
      ...(template?.player_archetypes || []),
      ...(template?.companions || []),
    ].some((item) => item.campaign_ready === false && item.source_ref);
    $('rift-description').textContent = template?.description || fallbackDescription;
    // Say that characters are waiting in the list, instead of leaving a new player to open it and see.
    const readyMade = (template?.player_archetypes || []).filter(
      (/** @type {JsonRecord} */ item) => item.builtin_starter && item.campaign_ready !== false,
    ).length;
    $('ready-made-characters').hidden = !readyMade || selectedStartingPartyPolicy().player_character?.mode === 'fixed';
    $('ready-made-characters').textContent =
      `${readyMade} ready-made character${readyMade === 1 ? ' is' : 's are'} in this list, ready to play as ` +
      `${readyMade === 1 ? 'it is' : 'they are'}. Pick one, or create your own.`;
    $('rift-archetype').innerHTML =
      '<option value="">Choose a Player Character</option>' +
      ownCharactersFirst(template?.player_archetypes || [])
        .map((/** @type {JsonRecord} */ item) => {
          const profileRequired = item.campaign_ready === false;
          const status = profileRequired
            ? ` — ${escapeHtml(item.unavailable_reason || 'Complete Character File first')}`
            : '';
          return (
            `<option value="${escapeHtml(item.id)}"${profileRequired ? ' disabled' : ''}>` +
            `${escapeHtml(partyCharacterLabel(item))}${status}` +
            `${reusableCharacterTargetLabel(item) ? ` · ${escapeHtml(reusableCharacterTargetLabel(item))}` : ''}</option>`
          );
        })
        .join('');
    $('rift-companions').innerHTML = ownCharactersFirst(template?.companions || [])
      .map((/** @type {JsonRecord} */ item, /** @type {number} */ index) => {
        const profileRequired = item.campaign_ready === false;
        const status = profileRequired
          ? ` · ${escapeHtml(item.unavailable_reason || 'Complete Character File first')}`
          : '';
        const deleteButton =
          item.reusable && item.content_sha256 && !item.builtin_starter
            ? `<button type="button" class="btn btn-secondary btn-sm" ` +
              `data-delete-reusable-companion="${escapeHtml(item.id)}">Delete Saved Companion</button>`
            : '';
        return (
          `<label class="companion-choice" for="rift-companion-${index}">` +
          `<input id="rift-companion-${index}" type="checkbox" value="${escapeHtml(item.id)}" ` +
          `data-profile-required="${profileRequired ? 'true' : 'false'}"` +
          ` data-reusable="${item.reusable ? 'true' : 'false'}"` +
          ` data-starter-player="${escapeHtml(item.starter_player_character_id || '')}"` +
          `${profileRequired ? ' disabled' : ''}>` +
          `<strong>${escapeHtml(item.name)}</strong>` +
          `<small>${escapeHtml(item.summary)}${status}` +
          `${item.source_profile ? ` · Adapted from ${escapeHtml(item.source_profile.name)}` : ''}` +
          `${reusableCharacterTargetLabel(item) ? `<br><span class="saved-character-target">${escapeHtml(reusableCharacterTargetLabel(item))}</span>` : ''}` +
          `</small>${deleteButton}</label>`
        );
      })
      .join('');
    $('rift-companions')
      .querySelectorAll('input[type="checkbox"]')
      .forEach((/** @type {HTMLInputElement} */ input) => {
        input.addEventListener('change', () => {
          enforceCompanionMaximum();
          persistSelectedPendingParty();
          updateCampaignLorebooks();
        });
      });
    $('rift-archetype').value = '';
    if (
      selection?.archetype_id &&
      (template?.player_archetypes || []).some(
        (/** @type {JsonRecord} */ item) => item.id === selection.archetype_id && item.campaign_ready !== false,
      )
    ) {
      $('rift-archetype').value = selection.archetype_id;
    }
    const companionIds = new Set(Array.isArray(selection?.companion_ids) ? selection.companion_ids : []);
    $('rift-companions')
      .querySelectorAll('input[type="checkbox"]')
      .forEach((/** @type {HTMLInputElement} */ input) => {
        input.checked = companionIds.has(input.value) && input.dataset.profileRequired !== 'true';
      });
    const chosen = applyPendingPartyChoice(template);
    applyStartingPartyPolicy();
    updateReusableLibraryDeleteControls();
    renderSelectedStarterCharacter();
    updateCampaignLorebooks();
    if (chosen) persistSelectedPendingParty();
  }
  /**
   * The player's own saved characters, then the built-in and the adventure's own, each in order.
   * @param {JsonRecord[]} rows
   */
  function ownCharactersFirst(rows) {
    const own = (/** @type {JsonRecord} */ row) => row.reusable === true && !row.builtin_starter && !row.source_ref;
    return [...rows.filter(own), ...rows.filter((row) => !own(row))];
  }
  /** @param {unknown} value */
  function capitalised(value) {
    const text = String(value || '');
    return text ? text[0].toUpperCase() + text.slice(1) : '';
  }
  /**
   * Text without a leading repeat of `prefix` and the separator after it.
   * @param {unknown} text
   * @param {string} prefix
   */
  function withoutLeading(text, prefix) {
    const value = String(text || '');
    return prefix && value.startsWith(prefix) ? value.slice(prefix.length).replace(/^[\s·.,:;—–-]+/, '') : value;
  }
  /**
   * A character's class and level from its preview, such as "Ranger · Level 1".
   * @param {JsonRecord} item
   */
  function characterClassLevel(item) {
    const character = item.starter_preview?.participant;
    const className = character?.classes?.[0]?.id;
    return className ? `${capitalised(className)} · Level ${character.level}` : '';
  }
  /**
   * A character's line in the party list: the name once, then the class and level, or the summary.
   * @param {JsonRecord} item
   */
  function partyCharacterLabel(item) {
    const name = String(item.label || item.name || '');
    const detail = characterClassLevel(item) || withoutLeading(item.summary, String(item.name || ''));
    return detail ? `${name} · ${detail}` : name;
  }
  function renderSelectedStarterCharacter() {
    const panel = $('starter-character-preview');
    if (!panel) return;
    const item = (state.campaignPartyOptions?.player_archetypes || []).find(
      (/** @type {JsonRecord} */ candidate) => candidate.id === $('rift-archetype').value,
    );
    const preview = item?.starter_preview;
    const character = preview?.participant;
    const actor = preview?.entity_state;
    panel.hidden = !character || !actor;
    if (!character || !actor) return;
    const classLevel = characterClassLevel(item);
    $('starter-character-heading').textContent = [item.name, classLevel].filter(Boolean).join(' · ');
    $('starter-character-guidance').textContent = withoutLeading(
      withoutLeading(item.summary, String(item.name || '')),
      classLevel,
    );
    const madeOf = (/** @type {string} */ field) =>
      preview.made_of?.[field] ? ` (${preview.made_of[field]})` : '';
    // Each figure shows only when the saved character has it.
    $('starter-character-stats').textContent = [
      Number.isFinite(actor.max_hp) ? `HP ${actor.max_hp}${madeOf('max_hp')}` : '',
      Number.isFinite(actor.armor_class) ? `AC ${actor.armor_class}` : '',
      Number.isFinite(actor.speed) ? `Speed ${actor.speed} ft` : '',
    ]
      .filter(Boolean)
      .join(' · ');
    $('starter-character-profile').textContent = preview.authored_profile || '';
    const label = (/** @type {unknown} */ value) => String(value).replaceAll('_', ' ');
    const list = (/** @type {unknown} */ value) => (Array.isArray(value) ? value : []);
    const names = resolveCampaignCreationOptions(state.campaignCreationCatalog, $('construction-package').value)
      .rulesetChoice?.item_names;
    const equipment = list(actor.inventory).map((/** @type {string} */ item) => {
      const name = inventoryItemLabel(item, names);
      return carriedItemText(name, actor.inventory_quantities?.[item] ?? null).text;
    });
    const resources = Object.entries(actor.resource_maxima || {})
      .filter(([, maximum]) => maximum > 0)
      .map(([name, maximum]) => `${label(name)} ${maximum}`);
    $('starter-character-data').textContent = [
      `Ability scores: ${Object.entries(character.abilities || {})
        .map(([name, score]) => `${label(name)} ${score}`)
        .join(', ')}`,
      `Saving throws: ${list(character.saving_throw_proficiencies).map(label).join(', ')}`,
      `Skills: ${list(character.skill_proficiencies).map(label).join(', ')}`,
      `Equipment: ${equipment.join(', ')}`,
      `Spells: ${list(actor.prepared_spells).map(label).join(', ') || 'None'}`,
      `Resources: ${resources.join(', ')}`,
    ].join('\n\n');
    $('starter-edit-copy-group').hidden =
      !item.builtin_starter || selectedStartingPartyPolicy().player_character?.mode === 'fixed';
  }
  function initStarterCharacterControls() {
    $('rift-archetype').addEventListener('change', renderSelectedStarterCharacter);
    $('starter-edit-copy')?.addEventListener('click', () => {
      const item = (state.campaignPartyOptions?.player_archetypes || []).find(
        (/** @type {JsonRecord} */ candidate) =>
          candidate.id === $('rift-archetype').value && candidate.builtin_starter,
      );
      if (item) void startCreationSubflow('player_character', `Edit a copy of ${item.name}`, null, null, item);
    });
  }
  function selectedRiftPlayerName() {
    const archetypeId = $('rift-archetype').value;
    const selected = (state.campaignPartyOptions?.player_archetypes || []).find(
      (/** @type {JsonRecord} */ item) => item.id === archetypeId,
    );
    return selected?.name || selected?.label || '';
  }

  // ---- No Ruleset Plan and party ----
  // A No Ruleset campaign's party comes from character cards used as they are, or a typed
  // Player Character; the ruleset party controls (rift-*) stay hidden and untouched.
  const NO_RULESET_MAX_COMPANIONS = 5;
  /** @type {Record<string, string>} */
  const NO_RULESET_PLAN_CHOICES = { 'open-story': 'open_story', 'builder-plan': 'builder' };
  function isNoRuleset() {
    return !$('construction-package').value;
  }
  function characterCards() {
    return (state.campaignCreationCatalog || []).filter(
      (/** @type {JsonRecord} */ item) => item.kind === 'character_profile',
    );
  }
  /** The cards with the player's own personas first, or last. @param {boolean} first */
  function cardsByPersona(first) {
    const cards = characterCards();
    const own = cards.filter((/** @type {JsonRecord} */ card) => card.persona);
    const others = cards.filter((/** @type {JsonRecord} */ card) => !card.persona);
    return first ? [...own, ...others] : [...others, ...own];
  }
  function noRulesetCompanionInputs() {
    return /** @type {HTMLInputElement[]} */ ([
      ...$('no-ruleset-companions').querySelectorAll('input[type="checkbox"]'),
    ]);
  }
  /** The party the No Ruleset step shows: the Start's `player_character_id`, `player_character` and `companion_ids`. */
  function noRulesetPartySelection() {
    const player = $('no-ruleset-player').value;
    return {
      player_character_id: player && player !== 'typed' ? player : null,
      player_character:
        player === 'typed'
          ? {
              name: $('no-ruleset-player-name').value.trim(),
              description: $('no-ruleset-player-description').value.trim(),
            }
          : null,
      companion_ids: noRulesetCompanionInputs()
        .filter((input) => input.checked)
        .map((input) => input.value),
    };
  }
  function noRulesetPartyProblem() {
    const party = noRulesetPartySelection();
    if (!party.player_character_id && !party.player_character) return 'Choose or describe your Player Character';
    if (party.player_character && !party.player_character.name) return 'Give your Player Character a name';
    if (party.companion_ids.length > NO_RULESET_MAX_COMPANIONS) {
      return `Choose at most ${NO_RULESET_MAX_COMPANIONS} companions`;
    }
    return null;
  }
  function noRulesetPartyName(party = noRulesetPartySelection()) {
    if (party.player_character) return party.player_character.name;
    return characterCards().find((/** @type {JsonRecord} */ card) => card.id === party.player_character_id)?.name || '';
  }
  /** Keep the typed fields, the Player Character's own card and the companion limit in step. */
  function updateNoRulesetParty() {
    const player = $('no-ruleset-player').value;
    $('no-ruleset-typed-player').hidden = player !== 'typed';
    const own = characterCards().find((/** @type {JsonRecord} */ card) => card.id === player);
    const row = $('no-ruleset-player-card');
    row.hidden = !own;
    row.innerHTML = own
      ? `${characterFace(own.name, own.portrait)}<p class="construction-summary">${escapeHtml(characterSummary(own) || own.name)}</p>`
      : '';
    const inputs = noRulesetCompanionInputs();
    inputs.forEach((input) => {
      if (input.value === player) input.checked = false;
    });
    const chosen = inputs.filter((input) => input.checked).length;
    inputs.forEach((input) => {
      // The Player Character's card is hidden from the companions, as the Rift starter is.
      const choice = /** @type {HTMLElement | null} */ (input.closest?.('.companion-choice') || null);
      if (choice) choice.hidden = input.value === player;
      input.disabled = input.value === player || (!input.checked && chosen >= NO_RULESET_MAX_COMPANIONS);
    });
    $('no-ruleset-companion-policy').textContent = `(optional, up to ${NO_RULESET_MAX_COMPANIONS})`;
    const empty = $('no-ruleset-companions-empty');
    empty.hidden = inputs.length > 0;
    empty.textContent = empty.hidden
      ? ''
      : 'No character cards yet. Create one in Builder, or import a card ' + 'into your Library, and it appears here.';
    updateCampaignLorebooks();
  }
  function updateNoRulesetPlayer() {
    updateNoRulesetParty();
    offerFinder($('no-ruleset-companions'));
  }
  /**
   * Fill the No Ruleset party step from the character cards, keeping `selection` when given.
   * @param {JsonRecord | null} [selection]
   */
  function renderNoRulesetPartyOptions(selection = null) {
    const party = selection || noRulesetPartySelection();
    const wanted = party.player_character ? 'typed' : party.player_character_id || '';
    $('no-ruleset-player').innerHTML =
      '<option value="">Choose your Player Character…</option>' +
      cardsByPersona(true)
        .map(
          (/** @type {JsonRecord} */ card) =>
            `<option value="${escapeHtml(card.id)}">${escapeHtml(card.name)}${card.persona ? ' (you)' : ''}</option>`,
        )
        .join('') +
      '<option value="typed">Describe a new character here…</option>';
    $('no-ruleset-player').value = [...$('no-ruleset-player').options].some((option) => option.value === wanted)
      ? wanted
      : '';
    if (party.player_character) {
      $('no-ruleset-player-name').value = party.player_character.name || '';
      $('no-ruleset-player-description').value = party.player_character.description || '';
    }
    const chosen = new Set(Array.isArray(party.companion_ids) ? party.companion_ids : []);
    $('no-ruleset-companions').innerHTML = cardsByPersona(false)
      .map(
        (/** @type {JsonRecord} */ card) =>
          `<label class="companion-choice">` +
          `<input type="checkbox" value="${escapeHtml(card.id)}"${chosen.has(card.id) ? ' checked' : ''}>` +
          characterFace(card.name, card.portrait) +
          `<strong>${escapeHtml(card.name)}</strong>` +
          (characterSummary(card) ? `<small>${escapeHtml(characterSummary(card))}</small>` : '') +
          '</label>',
      )
      .join('');
    updateNoRulesetPlayer();
  }
  /** Show the No Ruleset party block or the ruleset one, whichever the selected Ruleset uses. */
  function applyNoRulesetPartyMode() {
    const section = $('construction-panel').querySelector('[data-step-id="participants"]');
    section?.classList.toggle('no-ruleset-party-mode', isNoRuleset());
    $('no-ruleset-party').hidden = !isNoRuleset();
    if (isNoRuleset() && !$('no-ruleset-player').options.length) renderNoRulesetPartyOptions();
    updateCampaignLorebooks();
  }
  /**
   * Go back to the party step when the library lacks a character chosen in the saved answers.
   * Those answers name it, so the campaign couldn't start until the party is chosen again.
   */
  async function checkPartyIsSaved() {
    const party = state.constructionAnswers.participants?.value;
    if (!isNoRuleset() || !party || $('construction-panel').hidden) return;
    const saved = new Set(characterCards().map((/** @type {JsonRecord} */ card) => card.id));
    const chosen = [party.player_character_id, ...(party.companion_ids || [])].filter(Boolean);
    if (chosen.every((id) => saved.has(id))) return;
    if (constructionStepIds.indexOf(currentConstructionStepId()) > constructionStepIds.indexOf('participants'))
      await navigateConstructionInterview('participants');
    setInlineStatus(
      'A character you chose is no longer in your library. Check your party, then Continue.',
      'construction',
    );
  }
  function savedNoRulesetPlans() {
    return (state.reusableCampaignPlans || []).filter(
      (/** @type {JsonRecord} */ plan) => plan.ruleset == null && plan.campaign_setting == null,
    );
  }
  /** The No Ruleset Plan step's choices: Open story, the Plan made in Builder, or make one. */
  function renderNoRulesetPlanChoices() {
    const select = $('construction-template');
    const previous = select.value;
    const saved = savedNoRulesetPlans();
    // The Plan made in this Interview's independent Builder chat. It is always offered: the
    // owner finds the chat and checks its Plan when this is chosen, and says so if there is none.
    select.innerHTML =
      '<option value="">Choose a Campaign Plan…</option>' +
      '<option value="builder-plan">The Campaign Plan made in Builder</option>' +
      saved
        .map(
          (/** @type {JsonRecord} */ plan) =>
            `<option value="${escapeHtml(plan.id)}">${escapeHtml(plan.title)}` +
            ` · ${escapeHtml(savedPlanCopyLabel(plan, saved))}</option>`,
        )
        .join('') +
      '<option value="open-story">Open story (no prepared Plan)</option>';
    // "Create New Campaign Plan" is the button below the list, as in a Ruleset Interview.
    // Keep only a No Ruleset choice; the ruleset path's "Create a new" default must not carry over,
    // or Continue would open a Builder chat the player didn't choose.
    const kept = ['open-story', 'builder-plan', ...saved.map((/** @type {JsonRecord} */ plan) => plan.id)];
    select.value =
      kept.includes(previous) && [...select.options].some((option) => option.value === previous) ? previous : '';
  }
  function initNoRulesetPartyControls() {
    $('no-ruleset-player').addEventListener('change', updateNoRulesetPlayer);
    $('no-ruleset-companions').addEventListener('change', updateNoRulesetParty);
    $('no-ruleset-create-card').addEventListener('click', () => {
      void startBuilderChat({
        displayName: 'New character card',
        initialPrompt: 'Help me make a character card for a No Ruleset campaign: no stats, just who they are.',
      });
    });
  }
  /**
   * A No Ruleset Draft saved by 0.4.1 answered the Ruleset step in the old shape, which keeps the
   * five-step Interview with no Plan or party. Answer it again in the structured shape: the owner
   * accepts a new answer to an answered step and asks for the Plan next. The form keeps the
   * restored name, boundaries and requests, so nothing typed is lost.
   */
  /** @param {string} campaignId @param {string} sessionId */
  async function upgradeNoRulesetDraft(campaignId, sessionId) {
    const saved = state.constructionAnswers.ruleset?.value;
    if (!saved || saved.candidate_id || saved.setup === 'structured') return false;
    const result = await state.bridge.advance_guided_campaign_draft({
      operation_id: `guided-answer-${crypto.randomUUID()}`,
      campaign_id: campaignId,
      builder_session_id: sessionId,
      expected_construction_revision: state.constructionRevision,
      current_step: 'ruleset',
      visible_answer: 'No Ruleset — narrative play',
      answer: { candidate_id: null, setup: 'structured' },
    });
    state.constructionRevision = result.construction_revision;
    constructionStepIds.slice(1).forEach((stepId) => {
      delete state.constructionAnswers[stepId];
    });
    state.constructionAnswers.ruleset = {
      visible: 'No Ruleset — narrative play',
      value: { candidate_id: null, setup: 'structured' },
    };
    return true;
  }
  /** @param {string | null} [mode] A Campaign Plan id to open the Interview on. */
  async function showConstructionPanel(mode = null) {
    const generation = ++state.constructionPanelGeneration;
    const campaignId = state.activeCampaignId;
    const sessionId = state.activeSessionId;
    const stillSelected = () =>
      generation === state.constructionPanelGeneration &&
      campaignId === state.activeCampaignId &&
      sessionId === state.activeSessionId;
    const panel = $('construction-panel');
    if (!state.constructionPanelHome) {
      state.constructionPanelHome = panel.parentElement;
      state.constructionPanelNext = panel.nextSibling;
    }
    const chronology = $('chronology');
    chronology.innerHTML = '';
    chronology.appendChild(panel);
    panel.classList.add('guided-construction');
    restoreCampaignLorebooks();
    // Previous choices must stay unavailable until this Interview's library and answers are ready.
    panel.hidden = true;
    hideOnePrompt();
    // Ready to Begin gives the campaign its first turn. From then on it isn't a draft to discard.
    $('discard-construction-btn').hidden = Boolean(selectedIndexEntry()?.turn_id);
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
        const catalog = (await state.bridge.campaign_creation_catalog(false)) || [];
        if (!stillSelected()) return;
        state.campaignCreationCatalog = catalog;
        renderCharacterProfiles();
        state.reusableCampaignPlans = catalog.filter(
          (/** @type {JsonRecord} */ item) => item.kind === 'campaign_plan' && item.reusable === true,
        );
        const unavailable = catalog.filter((/** @type {JsonRecord} */ item) => item.kind === 'unavailable_content');
        $('construction-library-warnings').hidden = unavailable.length === 0;
        $('construction-library-warning-items').innerHTML = unavailable
          .map((/** @type {JsonRecord} */ item) => {
            const details = (item.validation_errors || [])
              .map((/** @type {JsonRecord} */ error) =>
                [error.file, error.path, error.message].filter(Boolean).join(' · '),
              )
              .join('; ');
            return (
              `<li>${escapeHtml(item.title)} (${escapeHtml(String(item.id).slice(-12))}): ` +
              `${escapeHtml(item.summary)}${details ? ` ${escapeHtml(details)}` : ''}</li>`
            );
          })
          .join('');
      } catch (e) {
        if (!stillSelected()) return;
        setInlineStatus('Campaign Plan library unavailable', 'construction');
        $('construction-library-warnings').hidden = false;
        $('construction-library-warning-items').textContent = friendlyCommandError(
          'The content library could not be loaded. Reopen this Interview to try again',
          e,
        );
      }
    }
    try {
      const select = $('construction-package');
      const rulesets = state.campaignCreationCatalog.filter(
        (/** @type {JsonRecord} */ item) => item.kind === 'ruleset' && item.selection_id,
      );
      const requestedPlan = state.campaignCreationCatalog.find(
        (/** @type {JsonRecord} */ item) => item.kind === 'campaign_plan' && item.id === mode,
      );
      if (requestedPlan) updateConstructionNameSuggestion(requestedPlan);
      const requestedRuleset = rulesets.find(
        (/** @type {JsonRecord} */ item) =>
          item.compatible_settings?.some(
            (/** @type {JsonRecord} */ setting) =>
              setting.ruleset?.id === requestedPlan?.ruleset?.id && setting.id === requestedPlan?.campaign_setting?.id,
          ) ||
          exactBindingMatches(
            {
              package_id: item.id,
              version: item.version,
              sha256: item.content_sha256,
            },
            requestedPlan?.ruleset,
          ),
      );
      const requestedSetting = requestedRuleset?.compatible_settings?.find(
        (/** @type {JsonRecord} */ item) =>
          (item.ruleset && item.id === requestedPlan?.campaign_setting?.id) ||
          exactBindingMatches(
            {
              package_id: item.id,
              version: item.version,
              sha256: item.content_sha256,
            },
            requestedPlan?.campaign_setting,
          ),
      );
      select.innerHTML =
        '<option value="">No Ruleset — narrative play</option>' +
        rulesets
          .map(
            (/** @type {JsonRecord} */ item) =>
              `<option value="${escapeHtml(item.selection_id)}">${escapeHtml(rulesetPackageName(item.id, item.title))}</option>`,
          )
          .join('');
      // A new Interview starts on the first Ruleset that has adventures to play; No Ruleset stays one choice away.
      const playable = rulesets.find(
        (/** @type {JsonRecord} */ item) =>
          resolveCampaignCreationOptions(state.campaignCreationCatalog, item.selection_id).plans.length > 0,
      );
      // A No Ruleset adventure asks for none.
      const chosen = requestedPlan && !requestedPlan.ruleset ? null : requestedRuleset || playable;
      select.value = chosen?.selection_id || '';
      updateConstructionCompatibility();
      if (requestedSetting) {
        $('construction-setting').value = requestedSetting.id;
        updateConstructionPlans();
      }
      if (requestedPlan) {
        $('construction-template').value = requestedPlan.id;
        updateConstructionMode();
      }
    } catch {
      setInlineStatus('Package library unavailable', 'construction');
    }
    if (stillSelected() && !state.constructionRestoreInProgress) {
      panel.hidden = false;
      if (
        [$('session-status-text').textContent, $('construction-status').textContent].includes(
          'Loading campaign Interview…',
        )
      ) {
        setInlineStatus('Campaign Interview ready', 'construction');
      }
    }
  }
  /** @param {string} stepId @param {JsonRecord} content */
  function restoreConstructionAnswer(stepId, content) {
    const value = (content && content.interview_value) || {};
    state.constructionAnswers[stepId] = {
      visible: String((content && content.text) || ''),
      value,
    };
    if (stepId === 'ruleset') {
      const choice = resolveCampaignCreationOptions(state.campaignCreationCatalog, value.candidate_id).rulesetChoice;
      $('construction-package').value = choice?.selection_id || value.candidate_id || '';
      updateConstructionCompatibility();
      renderSidebarState();
    }
    if (stepId === 'setting') {
      $('construction-setting').value = value.setting_id || '';
      updateConstructionPlans();
    }
    if (stepId === 'plan' && isNoRuleset()) {
      renderNoRulesetPlanChoices();
      $('construction-template').value =
        value.plan_mode === 'saved'
          ? value.saved_plan_id || ''
          : value.plan_mode === 'open_story'
            ? 'open-story'
            : 'builder-plan';
      updateConstructionMode();
    }
    if (stepId === 'participants') restoreCampaignLorebooks(value);
    if (stepId === 'participants' && isNoRuleset()) {
      renderNoRulesetPartyOptions({
        player_character_id: value.player_character_id || null,
        player_character: value.player_character || null,
        companion_ids: Array.isArray(value.companion_ids) ? value.companion_ids : [],
      });
    }
    if (stepId === 'plan' && value.plan_id) {
      $('construction-template').value = value.plan_id;
      updateConstructionMode();
    }
    if (stepId.endsWith('_contribution')) {
      Object.entries(value.answers || {}).forEach(([questionId, answer]) => {
        const input = document.querySelector(
          `[data-contribution-step-id="${stepId}"]` + `[data-contribution-question-id="${questionId}"]`,
        );
        if (input) input.value = String(answer);
      });
      updateContributionConditions(stepId);
    }
    if (stepId === 'name') {
      state.constructionNameSuggested = false;
      $('construction-name').value = value.display_name || '';
    }
    if (stepId === 'participants' && !isNoRuleset()) {
      if (value.archetype_id) $('rift-archetype').value = value.archetype_id;
      const selected = new Set(Array.isArray(value.companion_ids) ? value.companion_ids : []);
      $('rift-companions')
        .querySelectorAll('input[type="checkbox"]')
        .forEach((/** @type {HTMLInputElement} */ input) => {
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
  /** @param {JsonRecord[]} messages */
  function latestCampaignInterviewState(messages) {
    const interviewStates = messages.filter(
      (message) =>
        message.kind === 'evidence' && message.content && message.content.kind === 'campaign_interview_state',
    );
    const latest = interviewStates.reduce((selected, candidate) => {
      if (!selected) return candidate;
      const selectedRevision = Number(selected.content.construction_revision || 0);
      const candidateRevision = Number(candidate.content.construction_revision || 0);
      if (candidateRevision !== selectedRevision) {
        return candidateRevision > selectedRevision ? candidate : selected;
      }
      return Number(candidate.sequence || 0) > Number(selected.sequence || 0) ? candidate : selected;
    }, /** @type {JsonRecord | null} */ (null));
    return latest ? latest.content : null;
  }
  /** @param {string} campaignId @param {string} sessionId */
  async function resumeGuidedCampaignDraft(campaignId, sessionId) {
    if (!state.bridge || !state.bridge.session_context || !sessionId) return;
    setInlineStatus('Loading campaign Interview…', 'construction');
    const stillSelected = () =>
      state.view === 'session' && state.activeCampaignId === campaignId && state.activeSessionId === sessionId;
    const context = await state.bridge.session_context(sessionId);
    if (!stillSelected()) return;
    const messages = context && Array.isArray(context.messages) ? context.messages : [];
    const interviewState = latestCampaignInterviewState(messages);
    if (!interviewState) return;
    state.constructionNameSuggested = true;
    state.constructionDraftId = campaignId;
    state.constructionRevision = Number(interviewState.construction_revision || 0);
    // Kept on leaving, and only while the campaign has saved nothing since.
    const left = unsavedConstructions()[campaignId];
    const unsaved = left?.revision === state.constructionRevision ? left : null;
    const keptAnswers = unsaved?.answers || {};
    if (interviewState.active_subflow && interviewState.active_subflow.child_session_id !== sessionId) {
      await refreshCampaignIndex();
      if (!stillSelected()) return;
      await openCampaign(campaignId, interviewState.active_subflow.child_session_id);
      return;
    }
    const byId = new Map(messages.map((/** @type {JsonRecord} */ message) => [message.message_id, message]));
    state.constructionAnswers = {};
    state.constructionContributions = {};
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
      $('one-prompt-text').value = unsaved?.prompt || '';
      $('construction-template').value = '';
      renderCampaignPartyOptions(null);
      updateConstructionMode();
      state.hasDerivedCampaignPlan =
        Array.isArray(interviewState.subflows) &&
        interviewState.subflows.some(
          (/** @type {JsonRecord} */ subflow) =>
            subflow && subflow.used && ['plan', 'campaign_customization'].includes(subflow.purpose),
        );
      for (const stepId of constructionStepIds.filter((id) => id.endsWith('_contribution'))) {
        if ((interviewState.answers || {})[stepId] || interviewState.current_step === stepId || keptAnswers[stepId]) {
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
      if (
        interviewState.current_step === 'setting' &&
        !state.constructionAnswers.setting &&
        selectedCandidateSettingBindings().length
      ) {
        const setting = $('construction-setting');
        setting.innerHTML = '<option value="">Choose a Campaign Setting</option>' + setting.innerHTML;
        setting.value = '';
      }
      restoreUnsavedAnswers(keptAnswers);
    } finally {
      if (state.constructionRestoreInProgress === restoration) {
        state.constructionRestoreInProgress = false;
      }
    }
    if (!stillSelected()) return;
    const participantAnswer = byId.get((interviewState.answers || {}).participants);
    const participantValue =
      participantAnswer?.kind === 'user' ? participantAnswer.content?.interview_value || null : null;
    const pendingParty = participantValue
      ? null
      : loadPendingPartySelection(localStorage, campaignId, sessionId, selectedPartySourceIdentity());
    const pendingRecord = participantValue
      ? null
      : pendingPartySelections(localStorage)[pendingPartyStorageId(campaignId, sessionId)];
    // An adventure chosen and not saved isn't the saved one with changed content.
    const savedTarget = SOURCE_STEPS.some((stepId) => keptAnswers[stepId])
      ? null
      : participantValue?.target_identity ||
        pendingRecord?.source ||
        state.constructionAnswers.plan?.value?.target_identity ||
        null;
    const party = keptAnswers.participants || participantValue;
    await refreshCampaignPartyOptions({
      savedTarget,
      preserveSelection: party
        ? {
            archetype_id: party.archetype_id || '',
            companion_ids: Array.isArray(party.companion_ids) ? party.companion_ids : [],
          }
        : pendingParty,
    });
    if (!stillSelected()) return;
    let resumeStep = interviewState.current_step;
    if (isNoRuleset()) {
      try {
        if (await upgradeNoRulesetDraft(campaignId, sessionId)) {
          if (!stillSelected()) return;
          renderNoRulesetPlanChoices();
          resumeStep = 'plan';
        }
      } catch (e) {
        if (!stillSelected()) return;
        setInlineStatus(
          friendlyCommandError('This Draft could not move to the new No Ruleset setup', e),
          'construction',
        );
      }
    }
    if (keptAnswers.ruleset) renderSidebarState();
    showConstructionStepId(keptAnswers.ruleset ? 'ruleset' : resumeStep);
    $('construction-panel').hidden = false;
    setInlineStatus(partyChoiceNotice || 'Campaign Draft resumed', 'construction');
    partyChoiceNotice = '';
    await checkPartyIsSaved();
    if (!stillSelected()) return;
    // A one-prompt build reopens on its build or setup screen.
    await resumeOnePrompt(campaignId, sessionId);
  }
  function hideConstructionPanel(returnHomeWhenIdle = true) {
    const panel = $('construction-panel');
    keepUnsavedConstruction();
    panel.hidden = true;
    hideOnePrompt();
    panel.classList.remove('guided-construction');
    if (state.constructionPanelHome) {
      state.constructionPanelHome.insertBefore(panel, state.constructionPanelNext);
    }
    state.constructionStep = 0;
    if (returnHomeWhenIdle && !state.activeCampaignId && !state.activeSessionId) showHome();
  }

  // ---- Public API ----
  window.SylviaCampaignConstruction = {
    adaptSelectedCharacterProfile,
    advanceConstructionInterview,
    newCampaignChatStart,
    applyStartingPartyPolicy,
    campaignPartySelectionProblem,
    checkPartyIsSaved,
    initNoRulesetPartyControls,
    isNoRuleset,
    noRulesetPartySelection,
    renderNoRulesetPartyOptions,
    upgradeNoRulesetDraft,
    currentConstructionStepId,
    deleteReusableLibraryEntry,
    deleteSelectedReusablePlan,
    navigateConstructionInterview,
    renderNoRulesetPlanChoices,
    exportSelectedCampaignPlan,
    hideConstructionPanel,
    initStarterCharacterControls,
    forgetUnsavedConstructions,
    keepUnsavedConstruction,
    latestCampaignInterviewState,
    persistSelectedPendingParty,
    renderCharacterProfiles,
    reselectCampaignParty,
    resolveCampaignCreationOptions,
    resumeGuidedCampaignDraft,
    retreatConstructionInterview,
    returnCreationSubflow,
    returnToCampaignSetup,
    saveReusableCampaignPlan,
    savedPlanCopyLabel,
    selectedCampaignPlan,
    showConstructionPanel,
    showConstructionStepId,
    startCreationSubflow,
    unsavedConstructions,
    updateCampaignPartyActionAvailability,
    updateCampaignReturnControl,
    updateCharacterProfileControls,
    updateCampaignLorebooks,
    updateConstructionCompatibility,
    updateConstructionMode,
    updateConstructionPlans,
    updateReusableLibraryDeleteControls,
    usesBundledCampaignSetup,
  };
})();
