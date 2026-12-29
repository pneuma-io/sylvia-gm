// @ts-check
/* Sylvia GM — starting, finalizing and managing campaigns: ready campaigns, lifecycle, sequels, export and recovery (window.SylviaCampaignActions). */
(() => {
  'use strict';
  // ---- Imports ----
  const { controllers, lateBound, state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError, uploadCommandError } = window.SylviaDom;
  const {
    activityIsWorking,
    beginSessionActivity,
    ensureSessionActivity,
    selectedActivity,
    selectedActivityMatches,
    selectedSessionIsWorking,
    selectedStatus,
    setInlineStatus,
  } = window.SylviaSessionActivity;
  const { currentDictation } = window.SylviaDictationControls;
  const { openSettings } = window.SylviaSettingsProviders;
  const {
    chooseChatStart,
    defaultModelChoice,
    newChatModelChoice,
    refuseWithoutModel,
    selectedModelChoice,
    updateModelSwitchButtons,
  } = window.SylviaSettingsModels;
  const { campaignLorebooks } = window.SylviaLorebooks;
  const { openBuilderChat, refreshBuilderChats, refreshCampaignIndex } = window.SylviaCampaignIndex;
  const { askInApp, gamePanels } = window.SylviaGamePanels;
  const { campaignDisplayPending, clearCampaignFrame, followStoryLatest, openCampaign, updateLifecycleControls } =
    window.SylviaSessionView;
  const { renderBuilderSession, renderPlayerProjection } = window.SylviaSessionRender;
  const {
    campaignPartySelectionProblem,
    hideConstructionPanel,
    newCampaignChatStart,
    selectedCampaignPlan,
    showConstructionPanel,
    showConstructionStepId,
    updateCampaignPartyActionAvailability,
    updateConstructionCompatibility,
    usesBundledCampaignSetup,
  } = window.SylviaCampaignConstruction;
  // Defined in scripts that load after this one: looked up when called.
  const {
    finishSessionActivity,
    refreshActivityControls,
    renderActivityIndexes,
    restoreSelectedSessionDraft,
    saveSelectedSessionDraft,
    startProjectionPolling,
    startStreamHeartbeat,
    stop,
    stopProjectionPolling,
    stopStreamHeartbeat,
  } = lateBound('SylviaPlayLoop', [
    'finishSessionActivity',
    'refreshActivityControls',
    'renderActivityIndexes',
    'restoreSelectedSessionDraft',
    'saveSelectedSessionDraft',
    'startProjectionPolling',
    'startStreamHeartbeat',
    'stop',
    'stopProjectionPolling',
    'stopStreamHeartbeat',
  ]);
  // ---- End of imports ----

  /**
   * A model the person chose, with the effort and speed of a Game Master start when it has them.
   * @typedef {object} ChatStart
   * @property {string} provider_id
   * @property {string} model_id
   * @property {string} [reasoning_effort]
   * @property {string} [speed]
   */

  /** @param {{ displayName?: string, initialPrompt?: string }} [options] */
  async function startBuilderChat(options = {}) {
    if (!state.bridge || !state.bridge.create_builder_chat) return;
    // Without a default, Builder starts with the first configured model; the owner
    // picks Settings' default itself only when the command names no model.
    const selected = newChatModelChoice();
    const fallback = selected && !defaultModelChoice() ? selected : null;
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
        provider_id: fallback ? fallback.provider_id : null,
        model_id: fallback ? fallback.model_id : null,
      });
      await refreshBuilderChats();
      await openBuilderChat(chat.session.session_id);
      if (options.initialPrompt) {
        $('player-input').value = options.initialPrompt;
        saveSelectedSessionDraft();
      }
      setInlineStatus('');
      $('player-input').focus();
    } catch {
      setInlineStatus('Builder chat could not start');
    }
  }
  /** @param {{ campaign_id: string, dm_session_id: string, dm_turn_id: string, dm_attempt_id: string }} result */
  async function openReadyCampaign(result) {
    let activity = null;
    let openingSettles = false;
    const previousSelection = [state.view, state.activeCampaignId, state.activeSessionId];
    const atPreviousSelection = () =>
      previousSelection[0] === state.view &&
      previousSelection[1] === state.activeCampaignId &&
      previousSelection[2] === state.activeSessionId;
    const atReadySelection = () =>
      state.view === 'session' &&
      state.activeCampaignId === result.campaign_id &&
      state.activeSessionId === result.dm_session_id;
    try {
      await refreshCampaignIndex();
      /** @type {PendingStart} */
      const start = {
        campaignId: result.campaign_id,
        sessionId: result.dm_session_id,
        turnId: result.dm_turn_id,
        attemptId: result.dm_attempt_id,
      };
      // Saved before the play screen opens, so its first draw shows the card as the start's.
      const waiting = state.bridge.start_dm_session ? await startWaitsForLevelUp(start) : null;
      const tooSmall = state.bridge.start_dm_session && !waiting ? await startWaitsForWindow(start) : null;
      if (atPreviousSelection()) {
        if (tooSmall) noteJustMeasured(start.sessionId);
        await openCampaign(result.campaign_id, result.dm_session_id);
      }
      if (atReadySelection()) {
        setInlineStatus(
          waiting
            ? startingLevelStatus(waiting)
            : tooSmall?.sentence || 'Campaign ready. The Game Master is preparing the opening.',
        );
        controllers.tutorials?.notify('ready-started', result.dm_session_id);
      }
      if (!state.bridge.start_dm_session || waiting || tooSmall) return;
      activity = beginCampaignOpening(start);
      selectedStatus(activity, 'Campaign ready. Game Master is opening the adventure.');
      const opening = runCampaignOpening(activity, start, null, 'Opening interrupted');
      openingSettles = true;
      await opening;
      if (selectedActivityMatches(activity)) await refreshSelectedCampaign();
    } catch (error) {
      if (activity && !openingSettles) finishSessionActivity(activity, 'interrupted', 'Opening interrupted');
      if (activity && selectedActivityMatches(activity)) {
        try {
          await renderPlayerProjection(activity.campaignId, activity.sessionId, { loadPanels: false });
        } catch {
          /* The saved opening failure still reports if history is unavailable. */
        }
      }
      if (activity ? selectedActivityMatches(activity) : atPreviousSelection()) {
        setInlineStatus(
          friendlyCommandError(
            'Your prepared campaign is saved. The opening was interrupted; reopen it to continue',
            error,
          ),
        );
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
  /** @param {{ provider_id: string, model_id: string, operation_id?: string } | null} [draftRequest] */
  async function startCampaignBuilder(draftRequest = null) {
    if (!state.bridge || !state.bridge.create_guided_campaign_draft) return;
    hideConstructionPanel(false);
    const selected = draftRequest || newChatModelChoice();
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
      setInlineStatus('Check the rules and world, then Continue.', 'construction');
      return draft;
    } catch (e) {
      const message = friendlyCommandError('Campaign Draft could not be created', e);
      setInlineStatus(message);
    }
  }
  /** New Campaign with this adventure, its rules and its world already chosen. @param {string} planId */
  async function startCampaignWithPlan(planId) {
    const draft = await startCampaignBuilder();
    if (draft && state.activeCampaignId === draft.campaign_id) await showConstructionPanel(planId);
  }
  async function beginConstruction() {
    if (!state.bridge) return;
    const selected = selectedModelChoice();
    if (!selected) {
      refuseWithoutModel('construction');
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
    // first, unless this Draft's Builder chat already asked. Cancelling here leaves the
    // Interview exactly as it was.
    const draftId = state.constructionDraftId;
    const interviewId = state.activeSessionId;
    const stillSelected = () => state.constructionDraftId === draftId && state.activeSessionId === interviewId;
    setInlineStatus('Preparing your adventure…', 'construction');
    const gameMasterStart =
      newCampaignChatStart(state.constructionDraftId) ||
      (await chooseChatStart({
        role: 'dm',
        title: 'Start Game Master',
        action: 'Begin adventure',
        model: selected,
      }));
    if (!stillSelected()) return;
    if (!gameMasterStart) {
      setInlineStatus('Not started. Nothing was sent to the model.', 'construction');
      return;
    }
    if (state.campaignConfirmationPending) return;
    state.campaignConfirmationPending = true;
    const confirmationControls = [
      $('begin-construction-btn'),
      $('cancel-construction-btn'),
      $('discard-construction-btn'),
      $('construction-next-btn'),
      $('construction-back-btn'),
    ].filter(Boolean);
    const confirmationControlStates = confirmationControls.map((control) => control.disabled);
    confirmationControls.forEach((control) => {
      control.disabled = true;
    });
    const nonce = Date.now();
    const boundaries = $('construction-boundaries').value.trim();
    const preferences = $('construction-preferences').value.trim();
    const specificRequests = $('construction-no-requests').checked ? '' : $('construction-premise').value.trim();
    const customizationParts = [];
    if (boundaries) customizationParts.push(`Hard boundaries: ${boundaries}`);
    if (preferences) customizationParts.push(`Preferences: ${preferences}`);
    if (specificRequests) customizationParts.push(`Specific requests: ${specificRequests}`);
    const premise = customizationParts.join('\n');
    // A No Ruleset party is the Interview's saved party step, which the owner reads itself.
    const playerCharacterId = hasRuleset ? $('rift-archetype').value || null : null;
    const companionIds = hasRuleset
      ? [...$('rift-companions').querySelectorAll('input[type="checkbox"]:checked')].map((input) => input.value)
      : [];
    const lorebooks = campaignLorebooks();
    const constructionIntent = {
      boundaries,
      preferences,
      specific_requests: specificRequests,
      contributions: hasRuleset
        ? Object.fromEntries(
            Object.entries(state.constructionAnswers)
              .filter(([stepId]) => stepId.endsWith('_contribution'))
              .map(([stepId, captured]) => [stepId, captured.value]),
          )
        : {},
    };
    setInlineStatus('Saving your party and adventure…', 'construction');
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
        ...(lorebooks ? { lorebooks } : {}),
        construction_intent: constructionIntent,
      });
      // The campaign is made now, so there is no draft left to discard if the Game Master can't start.
      if (stillSelected()) $('discard-construction-btn').hidden = true;
      // A saved Interview is already open. Reloading it here would put the review
      // screen back while the GM starts, and could take focus from another chat.
      if (!stillSelected()) return;
      if (state.activeCampaignId !== begun.campaign_id || interviewId !== begun.builder_session_id) {
        await refreshCampaignIndex();
        if (!stillSelected()) return;
        hideConstructionPanel();
        await openCampaign(begun.campaign_id, begun.builder_session_id || null);
      }
      await finalizeSelectedConstruction(gameMasterStart);
    } catch (e) {
      setInlineStatus(friendlyCommandError('Construction could not start', e), 'construction');
    } finally {
      state.campaignConfirmationPending = false;
      confirmationControls.forEach((control, index) => {
        control.disabled = confirmationControlStates[index];
      });
      updateCampaignPartyActionAvailability();
    }
  }
  /** @param {ChatStart | null} [chosenStart]  the Game Master start already chosen for this handoff */
  async function finalizeSelectedConstruction(chosenStart = null) {
    if (!state.activeCampaignId || !state.bridge || !state.bridge.finalize_campaign_construction) return;
    const openingCampaignId = state.activeCampaignId;
    const interviewSessionId = state.activeSessionId;
    let openingActivity = null;
    const stillInInterview = () =>
      state.activeCampaignId === openingCampaignId && state.activeSessionId === interviewSessionId;
    let selected = selectedModelChoice();
    if (!selected) {
      refuseWithoutModel('construction');
      return;
    }
    if (state.campaignHandoffPending) return;
    state.campaignHandoffPending = true;
    const handoffControls = [$('finalize-construction-btn')].filter(Boolean);
    const handoffControlStates = handoffControls.map((control) => control.disabled);
    handoffControls.forEach((control) => {
      control.disabled = true;
    });
    try {
      // Settle the Game Master's model, effort and speed before anything is committed.
      let start = chosenStart;
      if (!start) {
        start = await chooseChatStart({
          role: 'dm',
          title: 'Start Game Master',
          action: 'Begin adventure',
          model: selected,
        });
        if (!start) {
          if (stillInInterview()) setInlineStatus('Not started. Nothing was sent to the model.', 'construction');
          return;
        }
      }
      if (start?.provider_id) {
        selected = state.modelChoices.find(
          (/** @type {ChatStart} */ choice) =>
            choice.provider_id === start.provider_id && choice.model_id === start.model_id,
        ) || { provider_id: start.provider_id, model_id: start.model_id };
      }
      setInlineStatus('Starting the Game Master…', 'construction');
      let handoffCommitted = false;
      try {
        const result = await state.bridge.finalize_campaign_construction(
          openingCampaignId,
          selected.provider_id,
          selected.model_id,
          start,
        );
        handoffCommitted = true;
        // The Ready panel is rendered inside chronology. Restore it before polling can
        // clear chronology so later campaign refreshes never address a detached node.
        if (stillInInterview()) {
          hideConstructionPanel(false);
          saveSelectedSessionDraft();
          state.activeSessionId = result.handoff.dm_session_id;
          state.activeSessionRole = 'dm';
          $('builder-input-options').hidden = true;
          restoreSelectedSessionDraft();
        }
        if (state.bridge.start_dm_session) {
          if (!result.dm_attempt_id) throw new Error('Campaign opening attempt is unavailable');
          /** @type {PendingStart} */
          const start = {
            campaignId: openingCampaignId,
            sessionId: result.handoff.dm_session_id,
            turnId: result.dm_turn_id,
            attemptId: result.dm_attempt_id,
          };
          if (await startWaitsForLevelUp(start)) return;
          if (await startWaitsForWindow(start)) return;
          openingActivity = beginCampaignOpening(start);
          await runCampaignOpening(openingActivity, start);
        }
        if (selectedActivityMatches(openingActivity)) await refreshSelectedCampaign();
        else await refreshCampaignIndex();
      } catch (e) {
        // Before handoff, the Ready panel is still the player's durable recovery surface. Re-rendering
        // the session here resets the visible interview cursor even though preflight correctly left the
        // Draft untouched. Only refresh after a committed handoff, where the DM projection owns recovery.
        if (handoffCommitted && selectedActivityMatches(openingActivity)) {
          try {
            await refreshSelectedCampaign();
          } catch {
            /* preserve start failure */
          }
        }
        if (stillInInterview() || selectedActivityMatches(openingActivity)) {
          setInlineStatus(
            friendlyCommandError(
              handoffCommitted ? 'Opening narration was interrupted' : 'Game Master could not start',
              e,
            ),
            'construction',
          );
        }
      }
    } finally {
      state.campaignHandoffPending = false;
      handoffControls.forEach((control, index) => {
        if (stillInInterview()) control.disabled = handoffControlStates[index];
      });
    }
  }
  // ---- The campaign start, after the level-up card ----
  // A Plan that starts above the party's level offers the level-up card before the Game Master's
  // opening. The start waits, saved by Game Master chat, until the card's button sends the choices
  // with it; nothing changes before then, so leaving and coming back shows the card again.
  // A start whose opening is larger than the model's context window waits the same way, on a card
  // that says so: the player switches the chat's model, which measures again, or starts anyway.
  /**
   * @typedef {{ sentence: string, window?: number, needed?: number, unread?: boolean }} SmallWindow
   * @typedef {{ campaignId: string, sessionId: string, turnId: string, attemptId: string,
   *   smallWindow?: SmallWindow, levelUpChoice?: JsonRecord | null }} PendingStart
   */
  const PENDING_STARTS_KEY = 'sylvia.pendingCampaignStarts.v1';
  /** @returns {Record<string, PendingStart>} */
  function pendingCampaignStarts() {
    try {
      const saved = JSON.parse(localStorage.getItem(PENDING_STARTS_KEY) || '{}');
      return saved && typeof saved === 'object' && !Array.isArray(saved) ? saved : {};
    } catch {
      return {};
    }
  }
  /** @param {Record<string, PendingStart>} starts */
  function savePendingCampaignStarts(starts) {
    try {
      if (Object.keys(starts).length) localStorage.setItem(PENDING_STARTS_KEY, JSON.stringify(starts));
      else localStorage.removeItem(PENDING_STARTS_KEY);
    } catch {
      /* The start still waits for this run of the app. */
    }
  }
  /** The start waiting for the level-up card in this Game Master chat, if any. @param {string | null} sessionId */
  function pendingCampaignStart(sessionId) {
    const start = sessionId ? pendingCampaignStarts()[sessionId] : null;
    return start && start.campaignId && start.turnId && start.attemptId ? start : null;
  }
  /**
   * The level-up offer this start waits for, saving the start, or null: the rules offer a level for
   * a player character now, as at a Plan's starting level. The card then shows in the empty story.
   * @param {PendingStart} start @returns {Promise<JsonRecord | null>}
   */
  async function startWaitsForLevelUp(start) {
    if (!state.bridge.session_history_page) return null;
    let offers;
    try {
      const page = await state.bridge.session_history_page(start.sessionId, null, 1);
      offers = (Array.isArray(page?.level_up_offers) ? page.level_up_offers : []).filter(
        (/** @type {JsonRecord} */ offer) => offer && typeof offer.character === 'string' && !offer.blocked,
      );
    } catch {
      return null;
    }
    if (!offers.length) return null;
    savePendingCampaignStarts({ ...pendingCampaignStarts(), [start.sessionId]: start });
    if (state.activeSessionId === start.sessionId) {
      await refreshSelectedCampaign();
      setInlineStatus(startingLevelStatus(offers[0]));
    }
    return offers[0];
  }
  /** What the card says when the model's window can't be read. @type {SmallWindow} */
  const UNREAD_WINDOW = {
    unread: true,
    sentence:
      "Sylvia couldn't read this model's context window, so it can't tell whether this campaign will start. If the " +
      'model runs in its own program, open that program and check again. You can also set the limit in Settings, ' +
      'Models: Model settings, Advanced model settings, or choose another model.',
  };
  /**
   * The opening's size when the chat's model is too small for it, or UNREAD_WINDOW when the
   * model's server doesn't say how large a window it has. Null when the opening fits, and when
   * there is no window to compare: nobody declared one, or the model's own program manages it.
   * @param {PendingStart} start @returns {Promise<SmallWindow | null>}
   */
  async function openingTooLarge(start) {
    if (!state.bridge.opening_size) return null;
    try {
      const size = await state.bridge.opening_size(start.campaignId, start.sessionId);
      if (size === null || size?.too_large === false) return null;
      if (size?.too_large !== true || typeof size.sentence !== 'string' || !size.sentence) return UNREAD_WINDOW;
      return { sentence: size.sentence, window: Number(size.window), needed: Number(size.needed) };
    } catch {
      return UNREAD_WINDOW;
    }
  }
  /**
   * Save the start to wait on the card when its opening is too large for the model, with the
   * level-up choices it will send. A size nobody knows holds nothing back that the player has just
   * asked for.
   * @param {PendingStart} start @param {JsonRecord | null} [levelUpChoice] @returns {Promise<SmallWindow | null>}
   */
  async function startWaitsForWindow(start, levelUpChoice = null) {
    const smallWindow = await openingTooLarge(start);
    if (!smallWindow || smallWindow.unread) return null;
    savePendingCampaignStarts({
      ...pendingCampaignStarts(),
      [start.sessionId]: { ...start, smallWindow, levelUpChoice },
    });
    if (state.activeSessionId === start.sessionId) {
      noteJustMeasured(start.sessionId);
      await refreshSelectedCampaign();
      setInlineStatus(smallWindow.sentence);
    }
    return smallWindow;
  }
  /** The chats whose waiting start is being measured again. @type {Set<string>} */
  const measuringStarts = new Set();
  /** What each waiting start was last measured for, in this run of the app. @type {Map<string, string | null>} */
  const measuredStarts = new Map();
  /** Whether the open campaign can be played: not in the Trash or the archive. */
  function selectedCampaignIsActive() {
    const lifecycle = state.activeSnapshot?.lifecycle || selectedIndexEntry()?.lifecycle;
    return !lifecycle || (lifecycle.value || lifecycle) === 'active';
  }
  /** What this chat's card says while its start waits on one. @param {string | null} sessionId @returns {SmallWindow | null} */
  function waitingSmallWindow(sessionId) {
    return (selectedCampaignIsActive() && pendingCampaignStart(sessionId)?.smallWindow) || null;
  }
  /**
   * What the open chat's opening takes its size from: the chat's model with its settings, and the
   * campaign as saved, its party included. Null while any of them is still loading, and while the
   * session is stopped, when nothing can start.
   * @param {JsonRecord | null | undefined} context the history page's context
   * @returns {string | null}
   */
  function openingDependsOn(context) {
    const session = context?.session;
    const revision = state.activeSnapshot?.revision;
    const model = state.modelChoices.find(
      (/** @type {JsonRecord} */ choice) =>
        choice.provider_id === session?.provider_id && choice.model_id === session?.model_id,
    );
    if (!model || revision == null || session?.status !== 'active') return null;
    // When a figure was last read changes nothing about it.
    const figures = Object.entries(model).filter(([name]) => !name.endsWith('_observed_at'));
    return JSON.stringify([figures, revision]);
  }
  /**
   * Measure the open chat's waiting start again when something its size depends on has changed, or
   * the player has opened the campaign or asked. Any other draw measures nothing: measuring builds
   * the whole opening, and asks a local model's server for its window.
   * @param {JsonRecord | null | undefined} [context] the history page's context
   * @returns {Promise<void>}
   */
  async function recheckWaitingStart(context = state.displayHistory?.context) {
    const start = pendingCampaignStart(state.activeSessionId);
    // A change made while a measurement runs is measured when that one ends.
    if (!start?.smallWindow || !selectedCampaignIsActive() || measuringStarts.has(start.sessionId)) return;
    const measuredFor = openingDependsOn(context);
    const last = measuredStarts.get(start.sessionId);
    if (measuredFor === null || measuredFor === last) return;
    measuredStarts.set(start.sessionId, measuredFor);
    if (last === null) return;
    await remeasurePendingStart(start, measuredFor);
    await recheckWaitingStart();
  }
  /** Its first draw only notes what this start was measured for. @param {string} sessionId */
  function noteJustMeasured(sessionId) {
    measuredStarts.set(sessionId, null);
  }
  /**
   * The next look at this chat's card measures again, unless it was measured for that look.
   * @param {string | null} sessionId
   */
  function forgetMeasuredStart(sessionId) {
    if (sessionId && measuredStarts.get(sessionId) !== null) measuredStarts.delete(sessionId);
  }
  /** The card's "Check again". @param {string} sessionId */
  async function checkWaitingStart(sessionId) {
    measuredStarts.delete(sessionId);
    await recheckWaitingStart();
    const still = state.activeSessionId === sessionId && waitingSmallWindow(sessionId);
    if (still) setInlineStatus(still.sentence);
  }
  /**
   * Measure a start waiting on the window card again: with a model it fits, the opening goes
   * ahead, since the player has already asked for it. With another too small one the card says
   * that one's sizes, and a size that can't be read leaves the card, saying so.
   * @param {PendingStart} start @param {string} measuredFor
   */
  async function remeasurePendingStart(start, measuredFor) {
    measuringStarts.add(start.sessionId);
    try {
      const smallWindow = await openingTooLarge(start);
      const waiting = pendingCampaignStart(start.sessionId);
      if (!waiting?.smallWindow) return;
      // The player has left the chat, or changed what was measured: this answer is about neither.
      if (waitingStartMovedOn(start, measuredFor)) {
        measuredStarts.delete(start.sessionId);
        return;
      }
      if (!smallWindow) {
        void startPendingCampaign(start.sessionId, waiting.levelUpChoice || null, { anyway: true });
        return;
      }
      if (smallWindow.sentence === waiting.smallWindow.sentence) return;
      savePendingCampaignStarts({ ...pendingCampaignStarts(), [start.sessionId]: { ...waiting, smallWindow } });
      await refreshSelectedCampaign();
      setInlineStatus(smallWindow.sentence);
    } finally {
      measuringStarts.delete(start.sessionId);
    }
  }
  /** Whether the open chat has changed since it was measured. @param {PendingStart} start @param {string} measuredFor */
  function waitingStartMovedOn(start, measuredFor) {
    return (
      state.activeSessionId !== start.sessionId ||
      !selectedCampaignIsActive() ||
      openingDependsOn(state.displayHistory?.context) !== measuredFor
    );
  }
  /** What the waiting start asks of the player, in the Ruleset's words when it gives them. @param {JsonRecord} offer */
  function startingLevelStatus(offer) {
    const name = String(offer.name || 'Your character');
    const words = typeof offer.labels?.starting_level_status === 'string' ? offer.labels.starting_level_status : '';
    return words
      ? words.replace(/\{name\}/g, name).replace(/\{level\}/g, String(offer.next_level))
      : `${name} starts this adventure at level ${offer.next_level}. Choose what they gain, then start the adventure.`;
  }
  /** @param {string} sessionId */
  function dropPendingCampaignStart(sessionId) {
    const starts = pendingCampaignStarts();
    if (starts[sessionId]) {
      delete starts[sessionId];
      savePendingCampaignStarts(starts);
    }
  }
  /**
   * A waiting start the saved story has moved past, settled as the story draws, so the card's
   * button never waits on a start that can't run: a chat with its start event or any story message
   * saved has started, and the record goes; with no open level-up offer left the record goes and
   * the opening runs without choices. The owner's bookkeeping evidence, such as a failed attempt's
   * end, starts nothing.
   * @param {string | null} sessionId @param {JsonRecord[]} messages
   * @param {JsonRecord | null | undefined} context the history page's context, when it loaded
   */
  function settlePendingCampaignStart(sessionId, messages, context) {
    const start = pendingCampaignStart(sessionId);
    if (!start) return;
    const started = messages.some(
      (message) => message?.kind !== 'evidence' || message.content?.kind === 'campaign_start',
    );
    if (started) {
      dropPendingCampaignStart(start.sessionId);
      return;
    }
    if (!selectedCampaignIsActive()) return;
    if (start.smallWindow) {
      void recheckWaitingStart(context);
      return;
    }
    const offers = context?.level_up_offers;
    if (!Array.isArray(offers)) return;
    if (offers.some((offer) => offer && typeof offer.character === 'string' && !offer.blocked)) return;
    void startPendingCampaign(start.sessionId, null);
  }
  /**
   * The campaign's open turn now. Stop Session and Resume open a new turn while a start waits, and
   * the owner starts the opening only on the open one; the saved turn stands when the list is unavailable.
   * @param {PendingStart} start @returns {Promise<string>}
   */
  async function openTurnOf(start) {
    try {
      await refreshCampaignIndex();
    } catch {
      return start.turnId;
    }
    const entry = state.campaigns.find(
      (/** @type {CampaignSummary} */ campaign) => campaign.campaign_id === start.campaignId,
    );
    return typeof entry?.turn_id === 'string' && entry.turn_id ? entry.turn_id : start.turnId;
  }
  /** @param {PendingStart} start */
  function beginCampaignOpening(start) {
    dropPendingCampaignStart(start.sessionId);
    const activity = beginSessionActivity(
      ensureSessionActivity({ sessionId: start.sessionId, sessionRole: 'dm', campaignId: start.campaignId }),
      start.attemptId,
    );
    selectedStatus(activity, 'Game Master is opening the campaign…');
    refreshActivityControls(activity);
    renderActivityIndexes();
    startProjectionPolling(activity);
    return activity;
  }
  /**
   * The Game Master's opening, with the level-up card's choices when there are any.
   * @param {JsonRecord} activity @param {PendingStart} start @param {JsonRecord | null} [levelUpChoice]
   * @param {string} [interrupted] the activity's words when the opening fails
   */
  async function runCampaignOpening(activity, start, levelUpChoice = null, interrupted = 'Generation was interrupted') {
    try {
      const opening = levelUpChoice
        ? state.bridge.start_dm_session(start.campaignId, start.sessionId, start.turnId, levelUpChoice)
        : state.bridge.start_dm_session(start.campaignId, start.sessionId, start.turnId);
      startStreamHeartbeat(activity, true);
      const opened = await opening;
      if (opened?.interruption) throw new Error('The opening response was interrupted.');
      finishSessionActivity(activity, 'completed', 'Completed');
      return opened;
    } catch (e) {
      finishSessionActivity(activity, 'interrupted', interrupted);
      throw e;
    } finally {
      stopStreamHeartbeat(activity);
      stopProjectionPolling(activity);
      refreshActivityControls(activity);
    }
  }
  /** A refused card leaves the opening as it was; the card waits in the story with the reason. @param {JsonRecord | null} opened */
  function reportRefusedStartingLevel(opened) {
    const reason = typeof opened?.level_up_choice_refused === 'string' ? opened.level_up_choice_refused : '';
    if (reason) setInlineStatus(`${reason.replace(/\.$/, '')}. Choose again on the level-up card in the story.`);
  }
  /**
   * The level-up card's button before the opening: start the adventure with its choices, on the
   * campaign's open turn. A start that fails with choices waits again, so the card can send them
   * once more; one that has saved its start event is the story's from then on.
   * An opening too large for the model waits on its card first, unless the player starts it anyway.
   * @param {string} sessionId @param {JsonRecord | null} levelUpChoice @param {{ anyway?: boolean }} [options]
   */
  async function startPendingCampaign(sessionId, levelUpChoice, { anyway = false } = {}) {
    const saved = pendingCampaignStart(sessionId);
    if (!saved || !state.bridge.start_dm_session) return;
    if (!anyway && (await startWaitsForWindow(saved, levelUpChoice))) return;
    if (!pendingCampaignStart(sessionId)) return;
    // The card was read from its top; the story is followed from here on.
    if (saved.smallWindow && state.activeSessionId === sessionId) followStoryLatest();
    const activity = beginCampaignOpening(saved);
    /** @type {PendingStart} */
    const start = {
      campaignId: saved.campaignId,
      sessionId: saved.sessionId,
      turnId: await openTurnOf(saved),
      attemptId: saved.attemptId,
    };
    try {
      const opened = await runCampaignOpening(activity, start, levelUpChoice);
      if (selectedActivityMatches(activity)) {
        await refreshSelectedCampaign();
        reportRefusedStartingLevel(opened);
      } else await refreshCampaignIndex();
    } catch (e) {
      if (levelUpChoice) savePendingCampaignStarts({ ...pendingCampaignStarts(), [start.sessionId]: start });
      if (selectedActivityMatches(activity)) {
        try {
          await refreshSelectedCampaign();
        } catch {
          /* The opening failure still reports. */
        }
        setInlineStatus(friendlyCommandError('Opening narration was interrupted', e));
      }
    }
  }
  /**
   * @typedef {{ session_id: string, role?: string, status?: string, provider_id?: string, model_id?: string }} SessionSummary
   * @typedef {{ campaign_id: string, display_name?: string, lifecycle?: string, turn_id?: string | null, turn_status?: string, sessions?: SessionSummary[] }} CampaignSummary
   */
  /** @returns {CampaignSummary | null} */
  function selectedIndexEntry() {
    return (
      state.campaigns.find((/** @type {CampaignSummary} */ entry) => entry.campaign_id === state.activeCampaignId) ||
      null
    );
  }
  /** @returns {SessionSummary | null} */
  function selectedSessionEntry(entry = selectedIndexEntry()) {
    if (!entry || !Array.isArray(entry.sessions)) return null;
    return entry.sessions.find((session) => session.session_id === state.activeSessionId) || null;
  }
  // Return the selected session regardless of whether it belongs to a campaign or Builder home.
  function activeSessionEntry() {
    const campaignSession = selectedSessionEntry();
    if (campaignSession) return campaignSession;
    const chat = state.builderChats.find(
      (/** @type {{ session?: SessionSummary }} */ entry) =>
        entry.session && entry.session.session_id === state.activeSessionId,
    );
    return chat ? chat.session : null;
  }
  /**
   * Why the message box is unavailable, in the player's words.
   * @param {SessionSummary | null | undefined} session
   * @param {boolean} configured
   */
  function composerUnavailableReason(session, configured) {
    const dm = state.activeSessionRole === 'dm';
    if (session?.status === 'stopped')
      return dm ? 'Session stopped. Press Resume Session to keep playing.' : 'This chat is stopped.';
    if (session && !configured && (!session.provider_id || !session.model_id))
      return 'Choose a model for this chat before sending.';
    if (campaignDisplayPending()) return dm ? 'Loading the campaign…' : 'Loading the chat…';
    if (dm && waitingSmallWindow(state.activeSessionId)) return 'Choose another model, or start anyway on the card.';
    if (dm && pendingCampaignStart(state.activeSessionId)) {
      // The Ruleset's words for its level-up card, when it gives them.
      const offers = state.displayHistory?.context?.level_up_offers;
      const prompt = (Array.isArray(offers) ? offers : [])
        .map((offer) => offer?.labels?.starting_level_prompt)
        .find((text) => typeof text === 'string' && text);
      return prompt || 'Choose the starting level on the card, then start the adventure.';
    }
    return 'Sending is unavailable right now.';
  }
  // Keep input admission derived from the authoritative session and turn lifecycle.
  function refreshSessionInputAdmission() {
    const session = activeSessionEntry();
    const configured = Boolean(
      state.bridge &&
      state.bridge.submit_session_input &&
      state.activeSessionId &&
      session &&
      session.status === 'active' &&
      session.provider_id &&
      session.provider_id !== 'preview.synthetic' &&
      session.model_id,
    );
    const activity = selectedActivity();
    // The message box stays open while the Game Master works (a message queues for the turn's
    // end) and after an interrupted turn (sending asks to Retry or discard it).
    const canSubmit =
      configured &&
      !campaignDisplayPending() &&
      !pendingCampaignStart(state.activeSessionId) &&
      !state.deletingBuilderChats.has(state.activeSessionId) &&
      !state.archivingItems.has(state.activeSessionId);
    if ($('compact-context-btn'))
      $('compact-context-btn').disabled =
        !configured ||
        activityIsWorking(activity) ||
        (state.activeSessionRole === 'builder' &&
          state.activeCampaignId &&
          state.constructionDraftId === state.activeCampaignId &&
          !state.activeCreationSubflow);
    $('campaign-sequel-btn').disabled = !configured || activityIsWorking(activity) || Boolean(activity?.retryBasis);
    $('player-input').disabled = !canSubmit;
    // A message box the player cannot use says why, and how to continue.
    const input = $('player-input');
    input.dataset.placeholder ??= input.placeholder;
    input.placeholder = canSubmit ? input.dataset.placeholder : composerUnavailableReason(session, configured);
    $('player-input').setAttribute(
      'aria-label',
      state.activeSessionRole === 'dm' ? 'In-character message or action' : 'Message to Builder',
    );
    $('ooc-input').disabled = !canSubmit || state.activeSessionRole !== 'dm';
    $('ooc-note').hidden = state.activeSessionRole !== 'dm';
    $('send-btn').disabled = !canSubmit;
    $('stop-btn').disabled = activity?.phase !== 'working';
    $('stop-btn').hidden = !activityIsWorking(activity);
    $('send-btn').hidden = activityIsWorking(activity);
    $('composer-steering-hint').hidden = !canSubmit || !activityIsWorking(activity);
    $('composer-steering-hint').textContent =
      state.activeSessionRole === 'builder'
        ? 'Enter to send a follow-up while the Builder works · Shift+Enter for a new line'
        : 'Enter to queue a message for when the Game Master finishes · Shift+Enter for a new line';
    // The card that says what the player can do now offers what the message box does, once a message. A host
    // with no Game Master has no message box, and the card stands alone.
    const next = /** @type {HTMLElement | null} */ ($('chronology')?.querySelector?.('.whats-next-card'));
    const canGoOn = canSubmit || Boolean(state.applicationInfo?.no_game_master_note);
    if (next) next.hidden = !canGoOn || activityIsWorking(activity);
    const queued = activity?.queuedSend;
    if ($('composer-queued')) {
      $('composer-queued').hidden = !queued;
      $('composer-queued-text').textContent = queued ? queued.text || queued.oocText : '';
    }
    $('ooc-note').classList.toggle('has-note', Boolean($('ooc-input').value.trim()));
    controllers.tutorials?.refresh();
    currentDictation()?.sync();
    rescuePlayFocus();
    return canSubmit;
  }
  // ---- Keyboard focus in the play loop ----
  // The control that has keyboard focus can be disabled, hidden or removed under it: the message
  // box while the Game Master works, Stop once stopped, a Retry card once answered, Home's
  // campaign button once the campaign opens. Focus would then fall to the page and the next Tab
  // start again at the top. It moves instead to the most useful control.
  let playFocusTracked = false;
  let focusParkedOnTitle = false;
  const PLAY_CONTROLS = '#player-input, #send-btn, #stop-btn, #ooc-input, .retry-card, #home-view, #session-title';
  /**
   * @param {Element | null | undefined} element
   * @returns {element is Element}
   */
  function focusUsable(element) {
    return Boolean(
      element &&
      element.isConnected &&
      !element.disabled &&
      !element.closest('[hidden]') &&
      element.getClientRects().length > 0,
    );
  }
  let lastPointerDown = -Infinity;
  /** @param {FocusEvent} event */
  function trackPlayFocus(event) {
    const element = /** @type {Element | null} */ (event.target);
    if (event.type === 'focusin') {
      playFocusTracked = Boolean(element?.closest?.(PLAY_CONTROLS));
      if (element !== $('session-title')) focusParkedOnTitle = false;
      return;
    }
    if (event.relatedTarget || !playFocusTracked) return;
    // Clicking outside any control is the person's choice; focus stays where they put it.
    if (performance.now() - lastPointerDown < 1000 && focusUsable(element)) {
      playFocusTracked = false;
      return;
    }
    // Otherwise the page took focus away: a re-render moved the control, or it was disabled,
    // hidden or removed. Once the change is painted, focus returns to it or to the best control.
    const restore = () => {
      const active = document.activeElement;
      // Focus that left the page itself (another window, the browser's own controls) is not taken back.
      if (
        !playFocusTracked ||
        !document.hasFocus() ||
        (active && active !== document.body && active !== document.documentElement)
      )
        return;
      if (focusUsable(element) && element.closest(PLAY_CONTROLS) && state.view === 'session') {
        element.focus({ preventScroll: true });
      } else {
        rescuePlayFocus();
      }
    };
    if (window.requestAnimationFrame) window.requestAnimationFrame(restore);
    else setTimeout(restore, 0);
  }
  function rescuePlayFocus() {
    if (!playFocusTracked || state.view !== 'session' || window.__sylviaPanelContext) return;
    const title = $('session-title');
    const active = document.activeElement;
    const lost = !active || active === document.body || active === document.documentElement || !focusUsable(active);
    if (!lost && !(focusParkedOnTitle && active === title)) return;
    // Stop while the Game Master works, else the message box, else the turn's Manual Retry.
    const target = [$('stop-btn'), $('player-input'), $('chronology')?.querySelector('.retry-card button')].find(
      focusUsable,
    );
    if (target) {
      target.focus({ preventScroll: true });
    } else if (lost && title) {
      // Nothing to operate yet (the campaign is still opening): wait on its heading.
      title.focus({ preventScroll: true });
      focusParkedOnTitle = true;
    }
  }
  function wirePlayFocus() {
    document.addEventListener(
      'pointerdown',
      () => {
        lastPointerDown = performance.now();
      },
      true,
    );
    document.addEventListener('focusin', trackPlayFocus);
    document.addEventListener('focusout', trackPlayFocus);
  }
  async function refreshSelectedCampaign() {
    if (window.__sylviaPanelContext) return gamePanels().request('refresh', {});
    const campaignId = state.activeCampaignId;
    const sessionId = state.activeSessionId;
    await refreshCampaignIndex();
    if (
      state.activeCampaignId === campaignId &&
      state.activeSessionId === sessionId &&
      campaignId &&
      state.campaigns.some((/** @type {CampaignSummary} */ entry) => entry.campaign_id === campaignId)
    ) {
      await openCampaign(campaignId, sessionId);
    }
  }
  async function renameSelectedCampaign() {
    if (!state.activeSnapshot || !state.bridge || !state.bridge.rename_campaign) return;
    const displayName = await askInApp({
      title: 'Rename',
      field: { label: 'Campaign name', value: state.activeSnapshot.display_name || '' },
      confirmLabel: 'Rename',
    });
    if (displayName == null || !displayName.trim()) return;
    try {
      await state.bridge.rename_campaign(
        `rename-${Date.now()}`,
        state.activeCampaignId,
        displayName.trim(),
        state.activeSnapshot.revision,
      );
      await refreshSelectedCampaign();
      setInlineStatus('Campaign renamed', 'campaign-management');
    } catch (error) {
      setInlineStatus(friendlyCommandError('The campaign was not renamed', error), 'campaign-management');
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
    } catch (/** @type {any} */ error) {
      selectedStatus(activity, friendlyCommandError('The session was not stopped', error), 'campaign-management');
    }
  }
  async function resumeSelectedSession() {
    const entry = selectedIndexEntry();
    if (!entry || !state.activeSessionId || !state.bridge || !state.bridge.resume_agent_session) return;
    try {
      await state.bridge.resume_agent_session(state.activeSessionId);
      await refreshSelectedCampaign();
      setInlineStatus('Session resumed', 'campaign-management');
    } catch (error) {
      setInlineStatus(friendlyCommandError('The session was not resumed', error), 'campaign-management');
    }
  }
  async function archiveSelectedCampaign() {
    const entry = selectedIndexEntry();
    if (!entry || !state.activeSnapshot || !state.bridge || !state.bridge.archive_campaign) return;
    // A stopped session keeps its turn open only for a question from the rules, which is saved.
    const playing = (entry.sessions || []).some((session) => session.role === 'dm' && session.status === 'active');
    if (entry.turn_status === 'open' && playing) {
      setInlineStatus('Press Stop Session first, then Archive', 'campaign-management');
      return;
    }
    try {
      await state.bridge.archive_campaign(
        `archive-${Date.now()}`,
        entry.campaign_id,
        state.activeSnapshot.revision,
        state.activeSessionId,
      );
      await refreshSelectedCampaign();
      setInlineStatus('Campaign archived', 'campaign-management');
    } catch (error) {
      setInlineStatus(friendlyCommandError('The campaign was not archived', error), 'campaign-management');
    }
  }
  async function restoreSelectedCampaign() {
    const entry = selectedIndexEntry();
    if (!entry || !state.activeSnapshot || !state.bridge) return;
    const lifecycle =
      (state.activeSnapshot.lifecycle && state.activeSnapshot.lifecycle.value) || state.activeSnapshot.lifecycle;
    try {
      if (lifecycle === 'archived') {
        await state.bridge.restore_archived_campaign(
          `restore-${Date.now()}`,
          entry.campaign_id,
          state.activeSnapshot.revision,
          state.activeSessionId,
        );
      } else {
        await state.bridge.restore_trashed_campaign(
          `restore-${Date.now()}`,
          entry.campaign_id,
          state.activeSnapshot.revision,
        );
      }
      await refreshSelectedCampaign();
      setInlineStatus('Campaign restored', 'campaign-management');
    } catch (error) {
      setInlineStatus(friendlyCommandError('The campaign was not restored', error), 'campaign-management');
    }
  }
  async function trashSelectedCampaign() {
    if (!state.activeSnapshot || !state.bridge || !state.bridge.trash_campaign) return;
    try {
      await state.bridge.trash_campaign(
        `trash-${Date.now()}`,
        state.activeCampaignId,
        state.activeSnapshot.revision,
        state.activeSessionId,
      );
      await refreshSelectedCampaign();
      setInlineStatus('Campaign moved to Trash', 'campaign-management');
    } catch (error) {
      setInlineStatus(friendlyCommandError('The campaign was not moved to Trash', error), 'campaign-management');
    }
  }
  async function purgeSelectedCampaign() {
    if (!state.activeSnapshot || !state.bridge || !state.bridge.purge_campaign) return;
    // The player types DELETE, as for Builder chats; the owner still receives its own
    // exact confirmation, which names the campaign by its ID.
    const campaignId = state.activeCampaignId;
    const name = selectedIndexEntry()?.display_name;
    const confirmation = await askInApp({
      title: 'Delete permanently',
      message:
        `Permanently delete ${name ? `“${name}”` : 'this campaign'} and all its saved play? ` +
        'This cannot be undone. Type DELETE to continue.',
      field: { match: 'DELETE' },
      confirmLabel: 'Delete permanently',
      danger: true,
    });
    if (confirmation !== 'DELETE' || state.activeCampaignId !== campaignId) {
      setInlineStatus('Permanent deletion cancelled', 'campaign-deletion');
      return;
    }
    try {
      await state.bridge.purge_campaign(
        `purge-${Date.now()}`,
        campaignId,
        state.activeSnapshot.revision,
        `permanently purge ${campaignId}`,
      );
      // Its waiting starts go with it.
      savePendingCampaignStarts(
        Object.fromEntries(
          Object.entries(pendingCampaignStarts()).filter(([, start]) => start?.campaignId !== campaignId),
        ),
      );
      // Its New Campaign form goes back to its own place in the page, with nothing kept from it.
      if (state.constructionDraftId === campaignId) state.constructionDraftId = null;
      hideConstructionPanel(false);
      state.activeCampaignId = null;
      state.activeSessionId = null;
      state.activeSessionRole = null;
      state.activeSnapshot = null;
      updateModelSwitchButtons();
      await refreshCampaignIndex();
      updateLifecycleControls(null, null);
      clearCampaignFrame();
      $('chronology').innerHTML =
        '<div class="empty-state"><div class="empty-icon">◆</div><div>Campaign permanently deleted.</div></div>';
      setInlineStatus('Campaign permanently deleted', 'campaign-deletion');
    } catch (error) {
      setInlineStatus(friendlyCommandError('The campaign was not deleted', error), 'campaign-deletion');
    }
  }
  // ---- Start a no-rules campaign through the standard Builder construction path ----
  async function createNoRulesCampaign() {
    const draft = await startCampaignBuilder();
    if (!draft || state.activeCampaignId !== draft.campaign_id || state.activeSessionId !== draft.builder_session_id)
      return;
    $('construction-package').value = '';
    updateConstructionCompatibility();
    state.constructionNameSuggested = true;
    $('construction-name').value = 'No-Rules Campaign ' + new Date().toLocaleTimeString();
    showConstructionStepId('ruleset');
    setInlineStatus('Campaign Draft · narrative play', 'construction');
  }
  // Keep archive results visible in the Settings panel where the operation began.
  /** @param {string} message */
  function setCampaignDataStatus(message) {
    $('campaign-data-status').textContent = message;
  }
  function sequelSelectionIsCurrent(dialog = state.sequelDialog) {
    return (
      dialog &&
      state.sequelDialog === dialog &&
      state.view === 'session' &&
      state.activeCampaignId === dialog.campaign_id &&
      state.activeSessionId === dialog.session_id
    );
  }
  function refreshSequelConfirmation() {
    const dialog = state.sequelDialog;
    $('campaign-sequel-append').disabled =
      !dialog?.preview ||
      dialog.busy ||
      (!dialog.request && (!$('campaign-sequel-reviewed').checked || !$('campaign-sequel-connection').value.trim()));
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
    const dialog = {
      campaign_id: state.activeCampaignId,
      session_id: state.activeSessionId,
      operation_id: `append-adventure-${crypto.randomUUID()}`,
      preview: null,
      request: null,
      busy: false,
      context: null,
    };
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
        state.bridge.campaign_sequel_context({ campaign_id: dialog.campaign_id, session_id: dialog.session_id }),
      ]);
      if (!sequelSelectionIsCurrent(dialog)) return;
      dialog.context = context;
      $('campaign-sequel-source').innerHTML =
        '<option value="">Choose an adventure…</option>' +
        catalog
          .filter((/** @type {{ kind: string }} */ item) => item.kind === 'campaign_plan')
          .map(
            (/** @type {{ id: string, title: string }} */ item) =>
              `<option value="${escapeHtml(item.id)}">${escapeHtml(item.title)}</option>`,
          )
          .join('');
      $('campaign-sequel-status').textContent =
        'Choose an adventure to check its exact world and rules. You can also author a compatible next adventure in Builder.';
    } catch (error) {
      if (sequelSelectionIsCurrent(dialog))
        $('campaign-sequel-status').textContent = friendlyCommandError('Adventure library could not load', error);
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
      const preview = await state.bridge.preview_campaign_sequel({
        campaign_id: dialog.campaign_id,
        session_id: dialog.session_id,
        source_id: sourceId,
      });
      if (!sequelSelectionIsCurrent(dialog) || sourceId !== $('campaign-sequel-source').value) return;
      dialog.preview = preview;
      const initial = preview.source_initial_state || {};
      const facts = (initial.facts || []).map((/** @type {string | { fact: string }} */ item) =>
        typeof item === 'string' ? item : item.fact,
      );
      $('campaign-sequel-review').innerHTML =
        `<h3>${escapeHtml(preview.title)}</h3><p>${escapeHtml(preview.summary)}</p>` +
        `<p>${escapeHtml(preview.warning)}</p>` +
        `<p><strong>Retained characters:</strong> ${preview.participants.map((/** @type {{ name: string }} */ item) => escapeHtml(item.name)).join(', ') || 'Current campaign party'}</p>` +
        (preview.ending.choice === 'finish' && preview.ending.has_after_story
          ? '<p><strong>This campaign already chose its after-story.</strong> Review the saved future in history. The next adventure must follow those events.</p>'
          : '') +
        '<h4>New sequence</h4><ol>' +
        preview.acts
          .map(
            (/** @type {{ number: number, title: string }} */ item) =>
              `<li>Act ${item.number}: ${escapeHtml(item.title)}</li>`,
          )
          .join('') +
        '</ol>' +
        '<details><summary>Retained story for review</summary>' +
        '<p>This excerpt includes up to 64 recent history entries and current facts. The complete saved history remains authoritative.</p>' +
        `<pre>${escapeHtml(
          JSON.stringify(
            {
              scene: preview.current_scene,
              facts: preview.retained_facts,
              recent_history: dialog.context?.recent_history,
            },
            null,
            2,
          ),
        )}</pre></details>` +
        '<details><summary>Review preparation and setup assumptions (contains story spoilers)</summary>' +
        '<p>Authored starting facts are shown for compatibility review. They are not applied to the campaign.</p>' +
        (facts.length
          ? '<ul>' + facts.map((/** @type {string} */ item) => `<li>${escapeHtml(item)}</li>`).join('') + '</ul>'
          : '') +
        `<pre>${escapeHtml(preview.source_markdown)}</pre>` +
        '<details><summary>Exact authored setup</summary>' +
        `<pre>${escapeHtml(
          JSON.stringify(
            {
              initial_state: initial,
              starting_location: preview.source_plan?.starting_location,
              starting_party: preview.source_plan?.starting_party,
            },
            null,
            2,
          ),
        )}</pre></details></details>` +
        '<details><summary>Review separate story identities</summary>' +
        '<p>These mappings keep new progress separate from earlier acts and objectives. World identities are retained.</p>' +
        '<table><thead><tr><th>Authored reference</th><th>Campaign reference</th></tr></thead><tbody>' +
        Object.entries(preview.identity_mapping)
          .map(([from, to]) => `<tr><td>${escapeHtml(from)}</td><td>${escapeHtml(to)}</td></tr>`)
          .join('') +
        '</tbody></table></details>' +
        `<details><summary>Exact source</summary><pre>${escapeHtml(
          JSON.stringify(
            {
              id: preview.basis.source_id,
              sha256: preview.basis.source_sha256,
              bindings: preview.source_bindings,
            },
            null,
            2,
          ),
        )}</pre></details>`;
      $('campaign-sequel-review').hidden = false;
      $('campaign-sequel-confirmation').hidden = false;
      $('campaign-sequel-status').textContent =
        'Review the adventure against your history. Resolve incompatible assumptions in Builder before appending.';
    } catch (error) {
      if (sequelSelectionIsCurrent(dialog))
        $('campaign-sequel-status').textContent = friendlyCommandError('This adventure cannot be appended', error);
    } finally {
      dialog.busy = false;
      if (sequelSelectionIsCurrent(dialog)) refreshSequelConfirmation();
    }
  }
  async function appendCampaignSequel() {
    const dialog = state.sequelDialog;
    if (!sequelSelectionIsCurrent(dialog) || !dialog.preview || dialog.busy || $('campaign-sequel-append').disabled)
      return;
    if (!dialog.request)
      dialog.request = {
        campaign_id: dialog.campaign_id,
        session_id: dialog.session_id,
        operation_id: dialog.operation_id,
        source_id: dialog.preview.basis.source_id,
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
          'Append was not confirmed. Retry this exact request to recover its result; if the review is stale, cancel and review again',
          error,
        );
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
      source_plan_id: context.accepted_plan?.id,
      source_references: context.source_references,
      bindings: context.accepted_plan?.bindings,
      boundaries: context.accepted_plan?.boundaries,
      current_scene: context.current_scene,
      participants: context.participants.map((/** @type {{ id: string, data: { name: string } }} */ item) => ({
        id: item.id,
        name: item.data.name,
      })),
      recent_facts: context.facts.slice(-64),
      recent_history: context.recent_history,
      ending: context.ending,
    };
    const fullContext = JSON.stringify(preparation, null, 2);
    const contextExcerpt =
      fullContext.length <= 60000
        ? fullContext
        : fullContext.slice(0, 60000) +
          '\n\n[Context excerpt truncated at 60,000 characters. ' +
          'It may end during a field. Complete saved history and boundaries remain authoritative. ' +
          'Ask me for missing material rather than treating it as absent.]';
    $('campaign-sequel-dialog').close();
    await startBuilderChat({
      displayName: `Next adventure: ${context.campaign_name}`,
      initialPrompt:
        'Help me author or adapt a compatible next Campaign Plan for this existing campaign. ' +
        'Keep its exact Setting and Ruleset snapshots, characters, boundaries, played events, ' +
        'unresolved consequences and already narrated future. This independent Builder may publish ' +
        'a reusable Plan; it cannot change the live campaign. Its starting setup will not reset ' +
        'the campaign. Ask about genuine narrative conflicts. I will review and append it separately. ' +
        'This context includes up to 64 recent facts and history excerpts (up to 4000 characters each); ' +
        'my complete saved history remains authoritative.\n\n' +
        contextExcerpt,
    });
  }
  async function exportSelectedCampaign() {
    if (!state.activeCampaignId || !state.bridge || !state.bridge.export_campaign_file) return;
    const includeThinking = $('export-include-thinking')?.checked === true;
    if ($('export-include-thinking')) $('export-include-thinking').checked = false;
    const nonce = Date.now();
    const exportId = `export-file-${nonce}`;
    const name = selectedIndexEntry()?.display_name;
    setCampaignDataStatus('Choose export destination…');
    // The desktop host says when the destination is chosen and the archive is being written,
    // which can take minutes on a slow disk. Without that event the status stays as is.
    let unlisten = null;
    let finished = false;
    try {
      const listen = window.__TAURI__?.event?.listen;
      if (listen) {
        /** @typedef {{ payload?: { export_id?: string } }} ExportWriting */
        unlisten = await listen('campaign-export-writing', (/** @type {ExportWriting} */ { payload }) => {
          if (finished || payload?.export_id !== exportId) return;
          setCampaignDataStatus(
            `Exporting ${name ? `“${name}”` : 'the campaign'}… This can take a few ` +
              'minutes on a slow disk. Keep Sylvia open until it finishes.',
          );
        });
      }
    } catch {
      /* The export still runs; only the in-progress line is unavailable. */
    }
    try {
      const result = await state.bridge.export_campaign_file(
        exportId,
        `export-file-operation-${nonce}`,
        state.activeCampaignId,
        includeThinking,
      );
      finished = true;
      setCampaignDataStatus(
        result.status === 'cancelled' ? 'Export cancelled' : `Exported ${result.file_name || 'campaign archive'}`,
      );
    } catch (e) {
      finished = true;
      setCampaignDataStatus(friendlyCommandError('Export failed', e));
    } finally {
      finished = true;
      if (typeof unlisten === 'function') unlisten();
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
      // Read the owner's code from the raw rejection; the shown text drops it.
      const error = /** @type {{ message?: string } | null | undefined} */ (e);
      const collision = String(error?.message ?? e).includes('portable_recovery_campaign_collision');
      setCampaignDataStatus(
        collision
          ? 'This campaign already exists here. Your current campaign is unchanged.'
          : uploadCommandError('Recovery', e),
      );
    }
  }
  async function attachBuilderSources() {
    if (state.activeSessionRole !== 'builder' || selectedSessionIsWorking() || !state.activeSessionId) return;
    if (!state.bridge || !state.bridge.ingest_builder_sources) return;
    const activity = selectedActivity();
    const sessionId = state.activeSessionId;
    setInlineStatus('Choose text or PDF sources…');
    try {
      const result = await state.bridge.ingest_builder_sources(sessionId, 'source-ingestion-' + Date.now());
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

  // ---- Public API ----
  window.SylviaCampaignActions = {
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
    pendingCampaignStart,
    settlePendingCampaignStart,
    previewCampaignSequel,
    purgeSelectedCampaign,
    recheckWaitingStart,
    forgetMeasuredStart,
    checkWaitingStart,
    recoverCampaignFile,
    refreshSelectedCampaign,
    refreshSequelConfirmation,
    refreshSessionInputAdmission,
    renameSelectedCampaign,
    resetSequelReview,
    restoreSelectedCampaign,
    resumeSelectedSession,
    selectedIndexEntry,
    selectedSessionEntry,
    startBuilderChat,
    startCampaignBuilder,
    startCampaignWithPlan,
    startPendingCampaign,
    stopSelectedSession,
    trashSelectedCampaign,
    waitingSmallWindow,
    wirePlayFocus,
  };
})();
