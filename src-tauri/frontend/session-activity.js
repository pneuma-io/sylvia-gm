// @ts-check
/* Sylvia GM — each session's model-turn activity, and the status line (window.SylviaSessionActivity). */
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

  // Keep every provider turn's renderer-owned lifecycle under its session identity.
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
        stopRequestedAttemptId: null,
        retryBasis: null,
        interruptedAttemptId: null,
        // The interrupted turn the player chose to leave, and a message waiting on that choice.
        discardInterruptionId: null,
        heldSend: null,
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
  function activityForSession(sessionId) {
    return sessionId ? state.sessionActivities.get(sessionId) || null : null;
  }
  function selectedActivity() {
    return activityForSession(state.activeSessionId);
  }
  // A new attempt owns a new object, so callbacks from an older attempt cannot change it.
  function beginSessionActivity(previous, attemptId) {
    stopStreamHeartbeat(previous);
    stopProjectionPolling(previous);
    const activity = {
      ...previous,
      attemptId,
      phase: 'working',
      activityPhase: 'queued',
      attachmentGeneration: null,
      terminalLabel: null,
      restored: false,
      stopRequestedAttemptId: null,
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
  function currentActivity(activity) {
    return Boolean(activity && activityForSession(activity.sessionId) === activity);
  }
  function selectedActivityMatches(activity) {
    return currentActivity(activity) && state.view === 'session' && state.activeSessionId === activity.sessionId;
  }
  function activityIsWorking(activity) {
    return Boolean(activity && activity.phase === 'working');
  }
  function selectedSessionIsWorking() {
    if (window.__sylviaPanelContext) return Boolean(state.panelWindowBusy);
    return activityIsWorking(selectedActivity());
  }
  function anySessionIsWorking() {
    return [...state.sessionActivities.values()].some(activityIsWorking);
  }
  function activityStatusLabel(sessionId, fallback = 'active') {
    const activity = activityForSession(sessionId);
    if (!activity || activity.phase === 'idle') return fallback;
    const labels = {
      working: 'Working…',
      completed: 'Completed',
      stopped: 'Stopped',
      interrupted: 'Interrupted',
    };
    return labels[activity.phase] || fallback;
  }
  // Put feedback beside its action; collapsed panels fall back to the visible composer.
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
  function selectedStatus(activity, text, target = 'chat') {
    if (selectedActivityMatches(activity)) {
      setInlineStatus(text, target);
    }
  }
  // Saved outcomes can finish the same attempt, but cannot replace a newer local submission.
  function reconcileBuilderActivity(activity, reported) {
    if (!currentActivity(activity) || !reported || typeof reported.attempt_id !== 'string') return;
    if (activity.phase !== 'idle' && activity.attemptId !== reported.attempt_id) return;
    const phase = {
      active: 'working',
      completed: 'completed',
      stopped: 'stopped',
      interrupted: 'interrupted',
      unavailable: 'interrupted',
    }[reported.status];
    if (!phase) return;
    const wasIdle = activity.phase === 'idle';
    if (!wasIdle && !activityIsWorking(activity) && phase === 'working') return;
    activity.attemptId = reported.attempt_id;
    if (phase === 'working') {
      activity.phase = phase;
      if (wasIdle) {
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
    setInlineStatus,
    setWebResearchPermission,
    webResearchPermission,
  };
})();
