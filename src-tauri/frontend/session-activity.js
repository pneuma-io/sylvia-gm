// @ts-check
/* Sylvia GM — each session's model-turn activity, and the status line (window.SylviaSessionActivity). */
/**
 * The interrupted turn a retry or a redirected message resolves.
 * @typedef {object} RetryBasis
 * @property {string} [interruption_id]
 * @property {string} [failed_attempt_id]
 * @property {string | null} [resolving_retry_id]
 * @property {boolean} [can_redirect]
 * @property {boolean} [needs_player] the model's mistakes ended the turn and the player chooses: keep trying or stop
 */
/**
 * The player's answer to an interrupted turn: a message held until they choose, or the turn they left.
 * @typedef {null | { kind: 'held', text: string } | { kind: 'left', interruptionId: string }} InterruptChoice
 */
/**
 * A message waiting to be sent; `interruptionId` names the interrupted turn whose card was already on
 * screen when it was queued, or is null when it was queued before any interruption.
 * @typedef {{ sessionId: string, campaignId: string | null, text: string, oocText: string,
 *   interruptionId: string | null }} QueuedSend
 */
/**
 * One session's model turn. A `stopping` turn is still working: its Stop request is in flight.
 * @typedef {object} SessionActivity
 * @property {string} sessionId
 * @property {string} sessionRole
 * @property {string | null} campaignId
 * @property {string | null} ownerId
 * @property {'idle' | 'working' | 'stopping' | 'completed' | 'stopped' | 'interrupted'} phase
 * @property {string | null} attemptId
 * @property {number | null} [startedAt] when the player sent this turn (`Date.now()`); none when restored
 * @property {string} [activityPhase]
 * @property {string | null} [terminalLabel]
 * @property {number} acknowledgedSequence
 * @property {number | null} attachmentGeneration
 * @property {boolean} restored
 * @property {boolean} [contextCompaction]
 * @property {JsonRecord[]} [liveWords] this reply's words last seen coming in and not yet in the chat's history
 * @property {RetryBasis | null} retryBasis
 * @property {InterruptChoice} interruptChoice
 * @property {{ sessionId: string, messageId: string, text: string, oocText: string } | null} pendingInput
 * @property {QueuedSend | null} [queuedSend]
 * @property {Promise<unknown>} [submissionSettled]
 * @property {ReturnType<typeof setInterval> | null} projectionTimer
 * @property {boolean} projectionPollBusy
 * @property {ReturnType<typeof setInterval> | null} heartbeatTimer
 * @property {boolean} heartbeatBusy
 * @property {{ context: any, projections: any[] }} [drawn] what the story last showed
 */
(() => {
  'use strict';
  // ---- Imports ----
  const { lateBound, state } = window.SylviaState;
  const { $ } = window.SylviaDom;
  // Defined in scripts that load after this one: looked up when called.
  const {
    finishSessionActivity,
    persistDisconnectedActivities,
    startProjectionPolling,
    startStreamHeartbeat,
    stopProjectionPolling,
    stopStreamHeartbeat,
  } = lateBound('SylviaPlayLoop', [
    'finishSessionActivity',
    'persistDisconnectedActivities',
    'startProjectionPolling',
    'startStreamHeartbeat',
    'stopProjectionPolling',
    'stopStreamHeartbeat',
  ]);
  // ---- End of imports ----

  /**
   * @param {{ sessionId?: string | null, sessionRole?: string, campaignId?: string | null, ownerId?: string | null }} [options]
   * @returns {SessionActivity | null}
   */
  function ensureSessionActivity({
    sessionId = state.activeSessionId,
    sessionRole = state.activeSessionRole,
    campaignId = state.activeCampaignId,
    ownerId = null,
  } = {}) {
    if (!sessionId) return null;
    let activity = state.sessionActivities.get(sessionId);
    if (!activity) {
      activity = {
        sessionId,
        sessionRole,
        campaignId,
        ownerId: ownerId || (sessionRole === 'builder' ? sessionId : campaignId),
        phase: 'idle',
        attemptId: null,
        acknowledgedSequence: 0,
        attachmentGeneration: null,
        restored: false,
        retryBasis: null,
        interruptChoice: null,
        pendingInput: null,
        projectionTimer: null,
        projectionPollBusy: false,
        heartbeatTimer: null,
        heartbeatBusy: false,
      };
      state.sessionActivities.set(sessionId, activity);
    } else {
      if (sessionRole) activity.sessionRole = sessionRole;
      if (campaignId !== undefined) activity.campaignId = campaignId;
      if (ownerId) activity.ownerId = ownerId;
      else if (!activity.ownerId) {
        activity.ownerId =
          activity.sessionRole === 'builder' || activity.contextCompaction ? sessionId : activity.campaignId;
      }
    }
    return activity;
  }
  /**
   * @param {string | null | undefined} sessionId
   * @returns {SessionActivity | null}
   */
  function activityForSession(sessionId) {
    return sessionId ? state.sessionActivities.get(sessionId) || null : null;
  }
  function selectedActivity() {
    return activityForSession(state.activeSessionId);
  }
  /**
   * A new attempt owns a new object, so callbacks from an older attempt cannot change it.
   * @param {SessionActivity} previous
   * @param {string} attemptId
   * @returns {SessionActivity}
   */
  function beginSessionActivity(previous, attemptId) {
    stopStreamHeartbeat(previous);
    stopProjectionPolling(previous);
    /** @type {SessionActivity} */
    const activity = {
      ...previous,
      attemptId,
      startedAt: Date.now(),
      phase: 'working',
      activityPhase: 'queued',
      attachmentGeneration: null,
      terminalLabel: null,
      restored: false,
      liveWords: [],
      pendingInput: null,
      projectionTimer: null,
      projectionPollBusy: false,
      heartbeatTimer: null,
      heartbeatBusy: false,
    };
    state.sessionActivities.set(activity.sessionId, activity);
    persistDisconnectedActivities();
    return activity;
  }
  /**
   * @param {SessionActivity | null | undefined} activity
   * @returns {activity is SessionActivity}
   */
  function currentActivity(activity) {
    return Boolean(activity && activityForSession(activity.sessionId) === activity);
  }
  /** @param {SessionActivity | null | undefined} activity */
  function selectedActivityMatches(activity) {
    return currentActivity(activity) && state.view === 'session' && state.activeSessionId === activity.sessionId;
  }
  /**
   * Whether the play view still shows this campaign session. Work that ran the GM's turn (a queued
   * action, an end of turn) began a new activity, so its closing redraw asks this, not the activity.
   * @param {string | null | undefined} campaignId @param {string | null | undefined} sessionId
   */
  function sessionStillOpen(campaignId, sessionId) {
    return (
      Boolean(campaignId && sessionId) &&
      state.view === 'session' &&
      state.activeCampaignId === campaignId &&
      state.activeSessionId === sessionId
    );
  }
  /** @param {SessionActivity | null | undefined} activity */
  function activityIsWorking(activity) {
    return activity?.phase === 'working' || activity?.phase === 'stopping';
  }
  function selectedSessionIsWorking() {
    if (window.__sylviaPanelContext) return Boolean(state.panelWindowBusy);
    return activityIsWorking(selectedActivity());
  }
  function anySessionIsWorking() {
    return [...state.sessionActivities.values()].some(activityIsWorking);
  }
  const STATUS_LABELS = {
    idle: '',
    working: 'Working…',
    stopping: 'Working…',
    completed: 'Completed',
    stopped: 'Stopped',
    interrupted: 'Interrupted',
  };
  /**
   * @param {string} sessionId
   * @param {string} [fallback]
   */
  function activityStatusLabel(sessionId, fallback = 'active') {
    const activity = activityForSession(sessionId);
    return (activity && STATUS_LABELS[activity.phase]) || fallback;
  }
  /**
   * Put feedback beside its action; collapsed panels fall back to the visible composer.
   * @param {unknown} message
   * @param {string} [target]
   */
  function setInlineStatus(message, target = 'chat') {
    let id = 'session-status-text';
    // Detached windows have one status element and none of the main shell's destinations.
    if (window.__sylviaPanelContext) id = 'session-status-text';
    else if (target === 'campaign-data') id = 'campaign-data-status';
    else if (target === 'campaign-management') id = 'campaign-management-status';
    else if (target === 'campaign-deletion') id = 'campaign-deletion-status';
    else if (target === 'construction' && !$('construction-panel').hidden) id = 'construction-status';
    else if (target === 'panels' && !state.sidebarCollapsed.right && state.view === 'session')
      id = 'panel-action-status';
    else if (state.view === 'home') id = 'home-action-status';
    if (id === 'construction-status' && $('session-status-text').textContent === 'Loading campaign Interview…') {
      $('session-status-text').textContent = '';
      $('session-status-text').hidden = true;
    }
    const output = $(id);
    output.textContent = String(message || '');
    output.hidden = !message;
  }
  /**
   * @param {SessionActivity | null | undefined} activity
   * @param {string} text
   * @param {string} [target]
   */
  function selectedStatus(activity, text, target = 'chat') {
    if (selectedActivityMatches(activity)) {
      setInlineStatus(text, target);
    }
  }
  /** @type {Record<string, 'working' | 'completed' | 'stopped' | 'interrupted'>} */
  const REPORTED_PHASES = {
    active: 'working',
    completed: 'completed',
    stopped: 'stopped',
    interrupted: 'interrupted',
    unavailable: 'interrupted',
  };
  /**
   * Saved outcomes can finish the same attempt, but cannot replace a newer local submission.
   * @param {SessionActivity | null} activity
   * @param {{ attempt_id?: unknown, status: string } | null | undefined} reported
   */
  function reconcileBuilderActivity(activity, reported) {
    if (!currentActivity(activity) || !reported || typeof reported.attempt_id !== 'string') return;
    if (activity.phase !== 'idle' && activity.attemptId !== reported.attempt_id) return;
    const phase = REPORTED_PHASES[reported.status];
    if (!phase) return;
    const wasIdle = activity.phase === 'idle';
    if (!wasIdle && !activityIsWorking(activity) && phase === 'working') return;
    activity.attemptId = reported.attempt_id;
    if (phase === 'working') {
      if (wasIdle) {
        activity.phase = phase;
        activity.restored = true;
        persistDisconnectedActivities();
        startStreamHeartbeat(activity, true);
        startProjectionPolling(activity);
      }
      return;
    }
    if (!wasIdle && activity.phase === phase) return;
    finishSessionActivity(
      activity,
      phase,
      phase === 'completed'
        ? 'Builder completed'
        : phase === 'stopped'
          ? 'Builder stopped · Saved work retained'
          : 'Builder generation was interrupted · Saved work retained',
    );
  }
  /** @param {boolean} enabled */
  function setWebResearchPermission(enabled) {
    const button = $('allow-public-web');
    button.setAttribute('aria-pressed', enabled ? 'true' : 'false');
    button.textContent = enabled ? 'Web on' : 'Web';
  }
  function webResearchPermission() {
    return $('allow-public-web').getAttribute('aria-pressed') === 'true';
  }

  // ---- Public API ----
  window.SylviaSessionActivity = {
    activityForSession,
    activityIsWorking,
    activityStatusLabel,
    anySessionIsWorking,
    beginSessionActivity,
    currentActivity,
    ensureSessionActivity,
    reconcileBuilderActivity,
    selectedActivity,
    selectedActivityMatches,
    selectedSessionIsWorking,
    selectedStatus,
    sessionStillOpen,
    setInlineStatus,
    setWebResearchPermission,
    webResearchPermission,
  };
})();
