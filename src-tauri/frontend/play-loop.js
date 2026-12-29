// @ts-check
/* Sylvia GM — the play loop: drafts, submit, live streaming, Stop, Retry and reconnect (window.SylviaPlayLoop). */
/** @typedef {{ campaignId: string, sessionId: string, actionId: string, automatic?: boolean }} PlayerAction */
/**
 * A saved action the Game Master goes on from by itself, and whether the player was told that it hasn't yet.
 * @typedef {{ campaignId: string, sessionId: string, actionId: string, told: boolean, tell: () => void }} WaitingReply
 */
(() => {
  'use strict';
  // ---- Imports ----
  const { DISCONNECTED_STREAM_KEY, controllers, lateBound, state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError, renderNarrationMarkdown } = window.SylviaDom;
  const {
    activityForSession,
    activityIsWorking,
    beginSessionActivity,
    currentActivity,
    ensureSessionActivity,
    selectedActivity,
    selectedActivityMatches,
    selectedSessionIsWorking,
    selectedStatus,
    setInlineStatus,
    setWebResearchPermission,
    webResearchPermission,
  } = window.SylviaSessionActivity;
  const { composerTextReplaced, currentDictation } = window.SylviaDictationControls;
  const { openSettings } = window.SylviaSettingsProviders;
  const { switchSelectedSessionModel, updateModelSwitchButtons } = window.SylviaSettingsModels;
  const { refreshBuilderChats, refreshCampaignIndex, renderBuilderChatRail, renderHome, updateCampaignSetupControl } =
    window.SylviaCampaignIndex;
  const { publishPanelWorkspace } = window.SylviaGamePanels;
  const { refreshQueuePresentation, sequenceLanes } = window.SylviaActionQueue;
  const {
    narrationNoticeKey,
    narrationNotices,
    renderBuilderSession,
    renderChangedPlayerProjection,
    renderPlayerProjection,
    tickActivityTime,
    waitingReplies,
  } = window.SylviaSessionRender;
  const { refreshSessionInputAdmission } = window.SylviaCampaignActions;
  const { followStoryLatest } = window.SylviaSessionView;
  // Defined in scripts that load after this one: looked up when called.
  const { renderSidebarState } = lateBound('SylviaShell', ['renderSidebarState']);
  // ---- End of imports ----
  /** @typedef {{ provider_id?: string, model_id?: string, model_name?: string }} ModelChoice */
  /** @typedef {{ session_id: string, role: string }} SessionEntry */
  /** @typedef {{ campaign_id: string, turn_id?: string | null, sessions?: SessionEntry[] }} CampaignEntry */

  // ---- Submit player input through the configured canonical session loop ----
  function saveSelectedSessionDraft() {
    const input = $('player-input');
    if (!input || !state.activeSessionId) return;
    const oocText = state.activeSessionRole === 'dm' ? $('ooc-input').value : '';
    if (input.value || oocText || $('ooc-note').open) {
      state.sessionDrafts.set(state.activeSessionId, {
        text: input.value,
        oocText,
        oocOpen: $('ooc-note').open,
      });
    } else state.sessionDrafts.delete(state.activeSessionId);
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
  /**
   * Clear only the accepted session's draft; navigating to another chat must not erase its text.
   * @param {SessionActivity | null} activity
   */
  function clearAcceptedInput(activity) {
    const submitted = activity && activity.pendingInput;
    if (!submitted || !currentActivity(activity)) return;
    const saved = state.sessionDrafts.get(submitted.sessionId);
    if (saved && saved.text === submitted.text && saved.oocText === submitted.oocText) {
      state.sessionDrafts.delete(submitted.sessionId);
      state.desktopDrafts?.changed();
    }
    if (
      state.activeSessionId === submitted.sessionId &&
      $('player-input').value === submitted.text &&
      $('ooc-input').value === submitted.oocText
    ) {
      $('player-input').value = '';
      $('ooc-input').value = '';
      $('ooc-note').open = false;
    }
    activity.pendingInput = null;
  }
  /**
   * Render only owner-projected block kinds and labels; model HTML and image paths are not UI.
   * @param {unknown} blocks
   * @param {string} fallbackText
   */
  function renderResponseBlocks(blocks, fallbackText) {
    if (!Array.isArray(blocks) || !blocks.length) {
      return `<div class="story-text">${renderNarrationMarkdown(fallbackText)}</div>`;
    }
    return blocks
      .map((block) => {
        if (block.kind === 'npc_dialogue') {
          const label = block.speaker_label || 'Unknown speaker';
          // An empty slot for the speaker's portrait, named by the label the box shows and, for a
          // known speaker, the speaker's id. Portraits fill it; nothing here goes to the model.
          const speakerId =
            typeof block.speaker_id === 'string' ? ` data-speaker-id="${escapeHtml(block.speaker_id)}"` : '';
          return (
            `<section class="response-block npc-dialogue" aria-label="NPC dialogue">` +
            `<span class="speaker-portrait" data-speaker-name="${escapeHtml(label)}"${speakerId} aria-hidden="true"></span>` +
            `<div class="response-label">${escapeHtml(label)}</div>` +
            `<div class="story-text">${renderNarrationMarkdown(block.text || '')}</div></section>`
          );
        }
        if (block.kind === 'ooc') {
          return (
            `<section class="response-block ooc-message" aria-label="Out of character">` +
            `<div class="response-label">OOC · Sylvia</div>` +
            `<div class="story-text">${renderNarrationMarkdown(block.text || '')}</div></section>`
          );
        }
        return `<div class="response-block story-text">${renderNarrationMarkdown(block.text || '')}</div>`;
      })
      .join('');
  }
  /** @param {string} reference */
  function modelChoiceFromReference(reference) {
    const folded = reference.toLowerCase();
    const matches = /** @type {ModelChoice[]} */ (state.modelChoices)
      .map((choice, index) => {
        const prefix = String(choice.provider_id || '').replaceAll('_', '-') + '/';
        const upstream = String(choice.model_id || '').startsWith(prefix)
          ? String(choice.model_id).slice(prefix.length)
          : String(choice.model_id || '');
        const names = [choice.model_id, choice.model_name, upstream]
          .filter(Boolean)
          .map((value) => String(value).toLowerCase());
        return names.includes(folded) ? { choice, index } : null;
      })
      .filter(Boolean);
    return matches.length === 1 ? matches[0] : null;
  }
  /** @param {string} text */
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
      $('model-status').textContent =
        mode === 'global'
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
  // How often the page asks whether the Game Master can go on, and after how long it says that it couldn't.
  const REPLY_ASK_MS = 500;
  const REPLY_ASK_SLOWEST_MS = 5000;
  const REPLY_QUIET_MS = 10000;
  /**
   * Whether the Game Master can go on from a saved action now. While a reply is live or the owner holds the
   * campaign for other work, the panels say nothing certain about it, so they aren't asked.
   * `none`: nothing is left to ask for, because the action was answered or its rules want no reply by itself.
   * @param {WaitingReply} waiting
   * @returns {Promise<'offered' | 'waiting' | 'busy' | 'failed' | 'none'>}
   */
  async function replyOffer({ campaignId, sessionId, actionId }) {
    if (activityIsWorking(activityForSession(sessionId))) return 'busy';
    try {
      const changes = await state.bridge.display_changes?.(campaignId, sessionId);
      if (changes?.busy || changes?.held) return 'busy';
      const offer = (await state.bridge.campaign_panels(campaignId))?.response_action;
      if (activityIsWorking(activityForSession(sessionId))) return 'busy';
      if (!offer?.automatic || offer.action_id !== actionId || (offer.session_id && offer.session_id !== sessionId))
        return 'none';
      return offer.available ? 'offered' : 'waiting';
    } catch {
      return 'failed';
    }
  }
  /** Draw or take away the card that says the Game Master hasn't gone on. @param {WaitingReply} waiting */
  async function showWaitingReply({ campaignId, sessionId }) {
    if (state.activeCampaignId !== campaignId || state.activeSessionId !== sessionId) return;
    await renderPlayerProjection(campaignId, sessionId, { loadPanels: false });
  }
  /**
   * Say that the Game Master hasn't gone on, with a button to ask again, and let the caller go on.
   * @param {WaitingReply} waiting
   */
  async function tellWaitingReply(waiting) {
    waiting.told = true;
    waitingReplies.set(waiting.sessionId, waiting);
    selectedStatus(activityForSession(waiting.sessionId), '');
    waiting.tell();
    await showWaitingReply(waiting);
  }
  /**
   * Ask for the Game Master's reply to a saved action. A request the owner didn't take leaves the action as it
   * was, so the player is given the button again; one it took has the Retry card.
   * @param {WaitingReply} waiting
   */
  async function askToGoOn(waiting) {
    const { campaignId, sessionId, actionId } = waiting;
    await submitInput('', { playerAction: { campaignId, sessionId, actionId, automatic: true } });
    // The request never began: the owner wasn't asked.
    if (waitingReplies.get(sessionId) === waiting) return tellWaitingReply(waiting);
    if (waitingReplies.has(sessionId) || activityForSession(sessionId)?.phase !== 'interrupted') return;
    if ((await replyOffer(waiting)) === 'offered' && !waitingReplies.has(sessionId)) await tellWaitingReply(waiting);
  }
  /**
   * Ask until the Game Master can go on, then ask for the reply. Any request for a reply, such as a typed
   * message, takes its place (`submitInput`).
   * @param {WaitingReply} waiting
   */
  async function waitToGoOn(waiting) {
    const { sessionId } = waiting;
    let pause = REPLY_ASK_MS;
    for (let waited = 0; ; waited += pause) {
      const answer = await replyOffer(waiting);
      if (waitingReplies.get(sessionId) !== waiting) return;
      if (answer === 'offered') return askToGoOn(waiting);
      if (answer === 'none') {
        waitingReplies.delete(sessionId);
        if (waited) selectedStatus(activityForSession(sessionId), '');
        if (waiting.told) await showWaitingReply(waiting);
        return;
      }
      if (waiting.told) {
        // The chat may be closed or its campaign gone; its card asks again when the player is back.
        if (answer === 'failed' && state.activeSessionId !== sessionId) return;
      } else if (waited >= REPLY_QUIET_MS) await tellWaitingReply(waiting);
      else if (answer !== 'busy' || !activityIsWorking(activityForSession(sessionId)))
        selectedStatus(activityForSession(sessionId), 'Saved · the Game Master goes on in a moment');
      // Reading the panels is work for the owner in a long campaign: ask for them less and less often.
      pause = answer === 'busy' ? REPLY_ASK_MS : Math.min(pause * 2, REPLY_ASK_SLOWEST_MS);
      await new Promise((resolve) => setTimeout(resolve, pause));
      if (waitingReplies.get(sessionId) !== waiting) return;
    }
  }
  /**
   * The Game Master goes on by itself from an action the player saved, as soon as Sylvia lets it. It returns
   * once the reply is over, nothing is to be answered, or the page has said that it is still waiting.
   * @param {string} campaignId
   * @param {string} sessionId
   * @param {string} actionId
   */
  async function respondToPlayerAction(campaignId, sessionId, actionId) {
    // Main already schedules the response after a forwarded action commits.
    if (window.__sylviaPanelContext) return;
    if (!sessionId || !state.bridge.campaign_panels) return;
    /** @type {WaitingReply} */
    const waiting = { campaignId, sessionId, actionId, told: false, tell: () => {} };
    /** @type {Promise<void>} */
    const told = new Promise((resolve) => {
      waiting.tell = resolve;
    });
    waitingReplies.set(sessionId, waiting);
    try {
      await Promise.race([waitToGoOn(waiting), told]);
    } catch (error) {
      selectedStatus(
        activityForSession(sessionId),
        friendlyCommandError('Action saved; Sylvia’s response could not start', error),
      );
    }
  }
  /**
   * Say that a reply is still due in a chat that has just been opened or resumed. Its action was saved and Sylvia
   * was closed before the Game Master was asked, so only the owner's panels tell of it. Opening a chat asks for
   * nothing by itself: the player does, with the button.
   * @param {string} campaignId
   * @param {string} sessionId
   */
  async function tellReplyDue(campaignId, sessionId) {
    const open = () => state.activeCampaignId === campaignId && state.activeSessionId === sessionId;
    const pause = () => new Promise((resolve) => setTimeout(resolve, REPLY_ASK_MS));
    // A newer read may still be drawing the panels.
    while (open() && state.panelProjection?.loading === 'loading') await pause();
    const offer = open() ? state.panelProjection?.response_action : null;
    // An unfinished reply has its own card, with its own ways on.
    if (!offer?.automatic || waitingReplies.has(sessionId) || activityForSession(sessionId)?.retryBasis) return;
    /** @type {WaitingReply} */
    const waiting = { campaignId, sessionId, actionId: offer.action_id, told: false, tell: () => {} };
    waitingReplies.set(sessionId, waiting);
    let answer = await replyOffer(waiting);
    while (answer === 'busy' && open() && waitingReplies.get(sessionId) === waiting) {
      await pause();
      answer = await replyOffer(waiting);
    }
    if (waitingReplies.get(sessionId) !== waiting) return;
    if (answer === 'offered' && open()) await tellWaitingReply(waiting);
    else waitingReplies.delete(sessionId);
  }
  /** The player presses Go on: ask for the reply now, whatever the panels say. @param {string} sessionId */
  async function goOnNow(sessionId) {
    const waiting = waitingReplies.get(sessionId);
    if (waiting && !activityIsWorking(activityForSession(sessionId))) await askToGoOn(waiting);
  }
  /**
   * @param {string} text
   * @param {{ builderStart?: boolean, builderSessionId?: string | null, playerAction?: PlayerAction | null,
   *   campaignEndingChoice?: unknown, builderQuestionAnswers?: unknown, discardInterruption?: boolean,
   *   queued?: QueuedSend | null, withNote?: boolean }} [options]
   */
  async function submitInput(
    text,
    {
      builderStart = false,
      builderSessionId = null,
      playerAction = null,
      campaignEndingChoice = null,
      builderQuestionAnswers = null,
      discardInterruption = false,
      queued = null,
      withNote = true,
    } = {},
  ) {
    if (builderSessionId && !builderStart) return;
    // A queued message goes to the session it was written in, whichever chat is open now.
    const sessionId = queued?.sessionId || playerAction?.sessionId || builderSessionId || state.activeSessionId;
    if (state.deletingBuilderChats.has(sessionId)) return;
    const sessionRole = queued || playerAction ? 'dm' : builderSessionId ? 'builder' : state.activeSessionRole;
    const campaignId =
      queued?.campaignId || playerAction?.campaignId || (builderSessionId ? null : state.activeCampaignId);
    const queueLane = sequenceLanes.get(JSON.stringify([campaignId, sessionId]));
    const compact = text.trim() === '/compact' && !playerAction && !builderStart && !queued;
    const oocText = queued
      ? queued.oocText
      : withNote && !compact && !playerAction && !campaignEndingChoice && sessionRole === 'dm'
        ? $('ooc-input').value
        : '';
    if ((!playerAction && !builderStart && !campaignEndingChoice && !text.trim() && !oocText.trim()) || !sessionId)
      return;
    if (!state.bridge || !state.bridge.submit_session_input) {
      setInlineStatus('Model session configuration required');
      return;
    }
    if (!queued && !oocText.trim() && /^\/model(?:\s|$)/i.test(text.trim())) {
      if (
        (await handleModelSlashCommand(text.trim())) &&
        state.activeSessionId === sessionId &&
        $('player-input').value === text
      ) {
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
      if (!state.bridge.steer_session || activity.phase === 'stopping' || !text.trim()) return;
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
      } catch {
        selectedStatus(activity, 'Steering rejected');
      }
      return;
    }
    // Plain input may leave an interrupted turn behind it once the player chooses to, and waits
    // its turn while the Game Master works or queued actions save (sent when they end).
    const plainDmInput = sessionRole === 'dm' && !compact && !playerAction && !campaignEndingChoice;
    if (plainDmInput && (activityIsWorking(activity) || queueLane?.pending)) {
      queueSend(activity, text, oocText, Boolean(queueLane?.pending) && !activityIsWorking(activity));
      return;
    }
    if (activityIsWorking(activity)) {
      selectedStatus(activity, 'Stop or finish the current model turn first');
      return;
    }
    const campaign = /** @type {CampaignEntry[]} */ (state.campaigns).find((entry) => entry.campaign_id === campaignId);
    const choice = activity.interruptChoice;
    const unfinished = activity.retryBasis;
    const left = choice?.kind === 'left' && choice.interruptionId === unfinished?.interruption_id;
    const discarding = plainDmInput && Boolean(unfinished) && (discardInterruption || left);
    // A pressed action is already saved, so there is nothing to ask: the owner's response to it
    // leaves the interrupted turn behind, as a message does.
    if (
      !compact &&
      sessionRole !== 'builder' &&
      (!campaign ||
        !campaign.turn_id ||
        (unfinished && !playerAction && ((!unfinished.can_redirect && !discarding) || campaignEndingChoice)))
    ) {
      if (activity.retryBasis && plainDmInput && campaign?.turn_id) {
        // Ask on the interrupted turn's card: Retry it, or discard it and send this message.
        activity.interruptChoice = { kind: 'held', text };
        selectedStatus(activity, 'Retry the interrupted turn, or discard it and send your message.');
        if (selectedActivityMatches(activity)) {
          await renderPlayerProjection(campaignId, sessionId, { loadPanels: false });
          // The panels' reason names the held message: repaint them from what is loaded.
          if (selectedActivityMatches(activity)) refreshQueuePresentation();
        }
        return;
      }
      selectedStatus(activity, activity.retryBasis ? 'Retry or resolve the interrupted turn first' : 'No active turn');
      return;
    }
    if (choice?.kind === 'held') activity.interruptChoice = null;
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
      redirect_interruption_id:
        !compact && !playerAction && !campaignEndingChoice && sessionRole === 'dm'
          ? activity.retryBasis?.interruption_id || null
          : null,
      discard_interruption: discarding,
    };
    if (
      !queued &&
      !playerAction &&
      !builderStart &&
      !campaignEndingChoice &&
      !compact &&
      state.activeSessionId === sessionId
    ) {
      currentDictation()?.cancel('', { announce: false });
    }
    if (state.activeSessionId === sessionId) {
      setWebResearchPermission(false);
      saveSelectedSessionDraft();
    }
    activity = beginSessionActivity(activity, command.attempt_id);
    // Any reply answers the saved actions too. Shortening the chat is no reply.
    if (!compact) waitingReplies.delete(sessionId);
    activity.contextCompaction = compact;
    activity.ownerId = compact || sessionRole === 'builder' ? sessionId : campaignId;
    // A queued message already left the message box, which may hold the player's next one.
    activity.pendingInput =
      queued || playerAction || compact || campaignEndingChoice || builderQuestionAnswers
        ? null
        : { sessionId, messageId: command.message_id, text, oocText };
    // The player's own Send, choice or Execute in this window shows the newest story; a queued
    // message sent later, or an automatic reply, leaves a reader where they are.
    if (state.activeSessionId === sessionId && !queued && !playerAction?.automatic) followStoryLatest();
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
      // Stop finishes only after this request settles, so a Stop in flight still reads `stopping`;
      // a saved outcome read meanwhile may already have finished this attempt as stopped.
      const stopped = activity.phase === 'stopping' || activity.phase === 'stopped';
      const interrupted = result && (result.interruption || result.status === 'interrupted');
      finishSessionActivity(
        activity,
        stopped ? 'stopped' : interrupted ? 'interrupted' : 'completed',
        stopped
          ? 'Stopped'
          : interrupted
            ? 'Generation was interrupted'
            : compact
              ? 'Context compacted · saved conversation is kept'
              : 'Completed',
      );
    } catch (e) {
      const error = /** @type {{ code?: string, message?: string } | null | undefined} */ (e);
      const stopped = activity.phase === 'stopping' || activity.phase === 'stopped';
      // The action was already committed; only its narration request failed or went unconfirmed.
      const uncertain = error?.code === 'outcome_unknown';
      if (playerAction && !stopped)
        narrationNotices.set(
          narrationNoticeKey(sessionId, playerAction.actionId),
          // The desktop bridge rejects with "owner_code: message"; show only the owner's words.
          {
            uncertain,
            attemptId: command.attempt_id,
            reason: String(error?.message || e || '')
              .replace(/^Error:\s*/, '')
              .replace(/^[a-z]+(?:_[a-z]+)+:\s+/, '')
              .trim(),
          },
        );
      if (currentActivity(activity)) {
        finishSessionActivity(
          activity,
          stopped ? 'stopped' : 'interrupted',
          stopped
            ? 'Stopped'
            : playerAction
              ? uncertain
                ? 'Narration request unconfirmed · the saved action was not repeated'
                : 'Narration unavailable · the saved action was not repeated'
              : friendlyCommandError('Session request failed', e),
        );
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
        } catch {
          /* A failed final paint does not change the request result. */
        }
        refreshActivityControls(activity);
        renderActivityIndexes();
      }
      releaseQueuedSend(sessionId);
    }
  }
  // ---- Messages queued while the Game Master works (G22) or queued actions save (G23) ----
  /** @param {...(string | null | undefined)} parts */
  const joinedText = (...parts) => parts.filter((part) => part && part.trim()).join('\n\n');
  /**
   * @param {SessionActivity} activity
   * @param {string} text
   * @param {string} oocText
   * @param {boolean} behindActions
   */
  function queueSend(activity, text, oocText, behindActions) {
    const queued = activity.queuedSend;
    // Queued while an interrupted turn's card is already showing (its last saved action still
    // finishing): the player has seen that interruption, so the message is not handed back for it.
    const seen = !activityIsWorking(activity) ? activity.retryBasis?.interruption_id || null : null;
    activity.queuedSend = {
      sessionId: activity.sessionId,
      campaignId: activity.campaignId,
      text: joinedText(queued?.text, text),
      oocText: joinedText(queued?.oocText, oocText),
      interruptionId: queued ? queued.interruptionId : seen,
    };
    if (state.activeSessionId === activity.sessionId) {
      currentDictation()?.cancel('', { announce: false });
      if ($('player-input').value === text) $('player-input').value = '';
      if ($('ooc-input').value === oocText) {
        $('ooc-input').value = '';
        $('ooc-note').open = false;
      }
      saveSelectedSessionDraft();
      // A deliberate Send: show the newest story, wherever the player was reading.
      followStoryLatest();
    }
    selectedStatus(
      activity,
      behindActions
        ? 'Message queued · it is sent when the queued actions finish'
        : 'Message queued · it is sent when this turn ends',
    );
    refreshActivityControls(activity);
  }
  /**
   * Put a queued message back in its session's message box, ahead of anything typed since.
   * @param {QueuedSend} queued
   */
  function returnQueuedSend(queued) {
    if (state.activeSessionId === queued.sessionId) {
      $('player-input').value = joinedText(queued.text, $('player-input').value);
      $('ooc-input').value = joinedText(queued.oocText, $('ooc-input').value);
      if (queued.oocText.trim()) $('ooc-note').open = true;
      saveSelectedSessionDraft();
      return;
    }
    const draft = state.sessionDrafts.get(queued.sessionId) || {};
    state.sessionDrafts.set(queued.sessionId, {
      text: joinedText(queued.text, draft.text),
      oocText: joinedText(queued.oocText, draft.oocText),
      oocOpen: Boolean(draft.oocOpen || queued.oocText.trim()),
    });
    state.desktopDrafts?.changed();
  }
  /** Send a session's queued message once nothing is ahead of it: after a completed turn, after
   * an interruption the player chose to stop at, or after one whose card was already showing when
   * the message was queued (it then asks Retry or End its turn and send, as a message sent then
   * would); after any other Stop or interruption it goes back to the message box for the player
   * to decide.
   * @param {string} sessionId
   */
  function releaseQueuedSend(sessionId) {
    const activity = activityForSession(sessionId);
    const queued = activity?.queuedSend;
    if (!queued || activityIsWorking(activity)) return;
    if (sequenceLanes.get(JSON.stringify([queued.campaignId, queued.sessionId]))?.pending) return;
    activity.queuedSend = null;
    // Stop here already chose what the next message does to the interrupted turn: send it.
    const choice = activity.interruptChoice;
    const left = choice?.kind === 'left' && choice.interruptionId === activity.retryBasis?.interruption_id;
    const seen = Boolean(queued.interruptionId) && queued.interruptionId === activity.retryBasis?.interruption_id;
    if (['stopped', 'interrupted'].includes(activity.phase) && !left && !seen) {
      returnQueuedSend(queued);
      selectedStatus(activity, 'Your queued message is back in the message box');
      refreshActivityControls(activity);
      return;
    }
    void submitInput(queued.text, { queued });
  }
  /** Take the selected session's queued message back into the message box to edit. */
  function editQueuedSend() {
    const activity = selectedActivity();
    const queued = activity?.queuedSend;
    if (!queued) return;
    activity.queuedSend = null;
    returnQueuedSend(queued);
    selectedStatus(activity, '');
    refreshActivityControls(activity);
    $('player-input').focus();
  }
  function renderActivityIndexes() {
    renderBuilderChatRail();
    renderSidebarState();
    renderHome();
  }
  /** @param {SessionActivity | null} activity */
  function refreshActivityControls(activity) {
    if (!activity || !selectedActivityMatches(activity)) return;
    publishPanelWorkspace();
    const canSubmit = refreshSessionInputAdmission();
    updateModelSwitchButtons();
    updateCampaignSetupControl();
    const builderAvailable = canSubmit && activity.sessionRole === 'builder' && !activityIsWorking(activity);
    $('attach-builder-sources-btn').disabled = !builderAvailable;
    $('allow-public-web').disabled = !builderAvailable;
  }
  /**
   * @param {SessionActivity | null} activity
   * @param {'completed' | 'stopped' | 'interrupted'} phase
   * @param {string} label
   */
  function finishSessionActivity(activity, phase, label) {
    if (!activity || !currentActivity(activity)) return;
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
  /** @param {SessionActivity | null} activity */
  function startProjectionPolling(activity) {
    if (!activity) return;
    stopProjectionPolling(activity);
    const poll = async () => {
      if (!activityIsWorking(activity) || !currentActivity(activity) || activity.projectionPollBusy) return;
      activity.projectionPollBusy = true;
      try {
        if (activity.restored && activity.attemptId) {
          const statusMethod =
            activity.sessionRole === 'builder' || activity.contextCompaction
              ? state.bridge.provider_stream_status
              : state.bridge.narration_attempt_status;
          if (statusMethod) {
            const attempt = await statusMethod(activity.ownerId, activity.attemptId);
            if (!currentActivity(activity) || !activityIsWorking(activity)) return;
            /** @type {Record<string, ['completed' | 'stopped' | 'interrupted', string]>} */
            const terminal = {
              completed: ['completed', 'Completed'],
              cancelled: ['stopped', 'Stopped'],
              stopped: ['stopped', 'Stopped'],
              interrupted: ['interrupted', 'Generation was interrupted'],
              failed: ['interrupted', 'Generation was interrupted'],
              unavailable: ['interrupted', 'Previous generation could not be restored · Saved work retained'],
            };
            const ending = terminal[attempt.status];
            if (ending) finishSessionActivity(activity, ...ending);
            else if (attempt.status === 'disconnected') {
              await reconnect(
                activity.attemptId,
                activity.acknowledgedSequence,
                activity.attachmentGeneration,
                activity,
              );
            }
          }
        }
        if (selectedActivityMatches(activity)) {
          await renderChangedPlayerProjection(activity.campaignId, activity.sessionId);
          refreshActivityControls(activity);
        }
      } catch {
        // Failed observation leaves the attempt attached; the next poll can recover.
      } finally {
        activity.projectionPollBusy = false;
      }
    };
    activity.projectionTimer = setInterval(() => {
      tickActivityTime(activity);
      void poll();
    }, 500);
    void poll();
  }
  /** @param {SessionActivity | null} [activity] */
  function stopProjectionPolling(activity = selectedActivity()) {
    if (!activity) return;
    if (activity.projectionTimer != null) clearInterval(activity.projectionTimer);
    activity.projectionTimer = null;
    activity.projectionPollBusy = false;
  }
  /**
   * @param {SessionActivity | null} activity
   * @param {boolean} [immediate]
   */
  function startStreamHeartbeat(activity, immediate = false) {
    if (!activity) return;
    stopStreamHeartbeat(activity);
    if (!state.bridge || !activity.attemptId || !activity.ownerId) return;
    const heartbeatMethod =
      activity.sessionRole === 'builder' || activity.contextCompaction
        ? state.bridge.provider_stream_heartbeat
        : state.bridge.stream_heartbeat;
    if (!heartbeatMethod) return;
    const heartbeat = async () => {
      if (
        !activityIsWorking(activity) ||
        activity.heartbeatBusy ||
        state.sessionActivities.get(activity.sessionId) !== activity
      )
        return;
      activity.heartbeatBusy = true;
      try {
        const lease = await heartbeatMethod(activity.ownerId, activity.attemptId, activity.attachmentGeneration);
        // The owner answers a beat that arrives before the attempt is admitted as `pending`, and
        // one after it has ended as `ended`. Neither is a lost connection: keep beating
        // until admission, and leave the ending to the request that ran the attempt.
        if (lease?.status === 'ended') {
          if (state.sessionActivities.get(activity.sessionId) === activity) stopStreamHeartbeat(activity);
        } else if (
          state.sessionActivities.get(activity.sessionId) === activity &&
          lease &&
          Number.isSafeInteger(lease.attachment_generation)
        ) {
          activity.attachmentGeneration = lease.attachment_generation;
          persistDisconnectedActivities();
        }
      } catch {
        // Initial attachment may still be pending. Reclaim an established connection
        // during its disconnect grace so a delayed heartbeat does not stop live work.
        if (
          currentActivity(activity) &&
          activityIsWorking(activity) &&
          Number.isSafeInteger(activity.attachmentGeneration)
        ) {
          await reconnect(activity.attemptId, activity.acknowledgedSequence, activity.attachmentGeneration, activity);
        }
      } finally {
        activity.heartbeatBusy = false;
      }
    };
    activity.heartbeatTimer = setInterval(() => {
      void heartbeat();
    }, 2000);
    if (immediate) void heartbeat();
  }
  /** @param {SessionActivity | null} [activity] */
  function stopStreamHeartbeat(activity = selectedActivity()) {
    if (!activity) return;
    if (activity.heartbeatTimer != null) clearInterval(activity.heartbeatTimer);
    activity.heartbeatTimer = null;
    activity.heartbeatBusy = false;
  }
  // ---- Stop: interrupt the narration through authority command ----
  async function stop() {
    const activity = selectedActivity();
    if (!state.bridge || activity?.phase !== 'working' || !activity.ownerId || !activity.attemptId) return;
    const interrupt =
      activity.sessionRole === 'builder' || activity.contextCompaction
        ? state.bridge.interrupt_provider_stream
        : state.bridge.interrupt_stream;
    if (!interrupt) return;
    activity.phase = 'stopping';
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
    } catch {
      if (activity.phase === 'stopping') activity.phase = 'working';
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
    if (!interruption?.interruption_id && interruption?.failed_attempt_id) {
      try {
        interruption = await state.bridge.retryable_interruption(campaignId, interruption.failed_attempt_id);
      } catch {
        interruption = null;
      }
      if (!currentActivity(activity) || activityIsWorking(activity)) return;
    }
    if (!interruption || !interruption.interruption_id) {
      selectedStatus(activity, 'No retry basis');
      return;
    }
    const retryId = interruption.resolving_retry_id || 'retry-' + crypto.randomUUID();
    activity.interruptChoice = null;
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
      finishSessionActivity(activity, 'completed', 'Completed');
    } catch (e) {
      let nextBasis = null;
      try {
        nextBasis = await state.bridge.retryable_interruption(campaignId, retryId);
      } catch {
        /* Keep the last known basis until the next projection. */
      }
      if (!currentActivity(activity)) return;
      activity.retryBasis = nextBasis || activity.retryBasis;
      const stopped = activity.phase === 'stopping' || activity.phase === 'stopped';
      finishSessionActivity(
        activity,
        stopped ? 'stopped' : 'interrupted',
        stopped ? 'Stopped' : friendlyCommandError('Retry failed', e),
      );
    } finally {
      stopStreamHeartbeat(activity);
      stopProjectionPolling(activity);
      if (selectedActivityMatches(activity)) {
        await renderPlayerProjection(campaignId, sessionId);
        refreshActivityControls(activity);
      }
      releaseQueuedSend(sessionId);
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
    } catch {
      /* Best-effort transport metadata; saved conversations belong to the owner. */
    }
  }
  function signalActiveStreamDisconnect() {
    persistDisconnectedActivities();
    for (const activity of state.sessionActivities.values()) {
      if (!activityIsWorking(activity)) continue;
      stopStreamHeartbeat(activity);
      stopProjectionPolling(activity);
      const disconnect =
        activity.sessionRole === 'builder' || activity.contextCompaction
          ? state.bridge && state.bridge.disconnect_provider_stream
          : state.bridge && state.bridge.disconnect_stream;
      if (
        disconnect &&
        (activity.sessionRole === 'builder' ||
          activity.contextCompaction ||
          Number.isSafeInteger(activity.attachmentGeneration))
      ) {
        void disconnect(activity.ownerId, activity.attemptId, activity.attachmentGeneration).catch(() => {});
      }
    }
  }
  let browserVisibilityGeneration = 0;
  /** @param {boolean} visible */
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
    await Promise.all(
      working.map(async (activity) => {
        await reconnect(activity.attemptId, activity.acknowledgedSequence, activity.attachmentGeneration, activity);
        if (document.hidden) {
          // A reconnect can finish after the background notification. Release its
          // newly attached lease too, using the owner's updated generation.
          signalActiveStreamDisconnect();
          return;
        }
        if (
          generation !== browserVisibilityGeneration ||
          document.hidden ||
          !currentActivity(activity) ||
          !activityIsWorking(activity)
        )
          return;
        startStreamHeartbeat(activity, true);
        startProjectionPolling(activity);
      }),
    );
  }
  async function restoreDisconnectedStream() {
    let saved;
    try {
      saved = JSON.parse(sessionStorage.getItem(DISCONNECTED_STREAM_KEY) || 'null');
    } catch {
      sessionStorage.removeItem(DISCONNECTED_STREAM_KEY);
      return;
    }
    const streams = saved && saved.version === 2 ? saved.streams : saved ? [saved] : [];
    if (!Array.isArray(streams)) {
      sessionStorage.removeItem(DISCONNECTED_STREAM_KEY);
      return;
    }
    const restored = [];
    for (const hint of streams) {
      if (
        !hint ||
        typeof hint.session_id !== 'string' ||
        typeof hint.attempt_id !== 'string' ||
        (hint.attachment_generation != null && !Number.isSafeInteger(hint.attachment_generation))
      )
        continue;
      const campaign = /** @type {CampaignEntry[]} */ (state.campaigns).find(
        (entry) => entry.campaign_id === hint.campaign_id,
      );
      const session = campaign
        ? (campaign.sessions || []).find((entry) => entry.session_id === hint.session_id)
        : !hint.campaign_id &&
          /** @type {{ session?: SessionEntry }[]} */ (state.builderChats).find(
            (entry) => entry.session && entry.session.session_id === hint.session_id,
          )?.session;
      if (!session || !['builder', 'dm'].includes(session.role)) continue;
      const previous = ensureSessionActivity({
        sessionId: session.session_id,
        sessionRole: session.role,
        campaignId: campaign?.campaign_id || null,
      });
      if (activityIsWorking(previous)) continue;
      // Restore all identities before saving the combined set or awaiting a single reconnect.
      /** @type {SessionActivity} */
      const activity = {
        ...previous,
        attemptId: hint.attempt_id,
        phase: 'working',
        restored: true,
        contextCompaction: Boolean(hint.context_compaction),
        acknowledgedSequence: Number(hint.acknowledged_sequence) || 0,
        attachmentGeneration: hint.attachment_generation ?? null,
      };
      state.sessionActivities.set(activity.sessionId, activity);
      restored.push(activity);
    }
    persistDisconnectedActivities();
    await Promise.all(
      restored.map(async (activity) => {
        await reconnect(activity.attemptId, activity.acknowledgedSequence, activity.attachmentGeneration, activity);
        if (!currentActivity(activity) || !activityIsWorking(activity)) return;
        startStreamHeartbeat(activity, true);
        startProjectionPolling(activity);
      }),
    );
    renderActivityIndexes();
  }
  /**
   * @param {string | null} attemptId
   * @param {number} acknowledgedSequence
   * @param {number | null} attachmentGeneration
   * @param {SessionActivity | null} [activity]
   */
  async function reconnect(attemptId, acknowledgedSequence, attachmentGeneration, activity = selectedActivity()) {
    if (!state.bridge || !activity || !currentActivity(activity) || activity.attemptId !== attemptId) return null;
    try {
      const replay =
        activity.sessionRole === 'builder' || activity.contextCompaction
          ? await state.bridge.reconnect_provider_stream(activity.ownerId, attemptId, attachmentGeneration)
          : await state.bridge.reconnect_stream(
              activity.ownerId,
              attemptId,
              acknowledgedSequence || 0,
              attachmentGeneration,
            );
      if (!currentActivity(activity) || !activityIsWorking(activity)) return null;
      // Nothing to reattach before admission or after the end; the request or the
      // saved status reports the outcome.
      if (replay?.status === 'pending' || replay?.status === 'ended') return null;
      activity.attachmentGeneration = replay.attachment_generation;
      persistDisconnectedActivities();
      selectedStatus(activity, 'Reconnected');
      return replay;
    } catch {
      // A transient reconnect failure is not evidence that generation ended.
      if (!currentActivity(activity) || !activityIsWorking(activity)) return null;
      selectedStatus(activity, 'Reconnecting…');
      return null;
    }
  }

  // ---- Public API ----
  window.SylviaPlayLoop = {
    clearAcceptedInput,
    editQueuedSend,
    finishSessionActivity,
    goOnNow,
    persistDisconnectedActivities,
    reconnect,
    refreshActivityControls,
    releaseQueuedSend,
    renderActivityIndexes,
    renderResponseBlocks,
    respondToPlayerAction,
    restoreDisconnectedStream,
    restoreSelectedSessionDraft,
    retry,
    saveSelectedSessionDraft,
    setBrowserVisibility,
    signalActiveStreamDisconnect,
    startProjectionPolling,
    startStreamHeartbeat,
    stop,
    stopProjectionPolling,
    stopStreamHeartbeat,
    submitInput,
    tellReplyDue,
  };
})();
