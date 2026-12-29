// @ts-check
/* Sylvia GM — opening a campaign session, the chronology and Builder questions (window.SylviaSessionView). */
(() => {
  'use strict';
  // ---- Imports ----
  const { lateBound, state } = window.SylviaState;
  const { $, escapeHtml } = window.SylviaDom;
  const {
    activityIsWorking,
    ensureSessionActivity,
    selectedActivity,
    selectedActivityMatches,
    selectedSessionIsWorking,
    selectedStatus,
    setInlineStatus,
    setWebResearchPermission,
  } = window.SylviaSessionActivity;
  const { renderChatModelPicker, renderReasoningPicker, updateModelSwitchButtons } = window.SylviaSettingsModels;
  const { renderBuilderChatRail, showSessionView, updateCampaignSetupControl } = window.SylviaCampaignIndex;
  const { gamePanels, renderRulesetPanelProjection, renderRulesetPanels } = window.SylviaGamePanels;
  // Defined in scripts that load after this one: looked up when called.
  const { applicationResultMarkup } = lateBound('SylviaResultCards', ['applicationResultMarkup']);
  const { renderPlayerProjection, wireThinkingInspection } = lateBound('SylviaSessionRender', [
    'renderPlayerProjection',
    'wireThinkingInspection',
  ]);
  const { hideConstructionPanel, resumeGuidedCampaignDraft } = lateBound('SylviaCampaignConstruction', [
    'hideConstructionPanel',
    'resumeGuidedCampaignDraft',
  ]);
  const {
    forgetMeasuredStart,
    recheckWaitingStart,
    refreshSessionInputAdmission,
    selectedIndexEntry,
    selectedSessionEntry,
  } = lateBound('SylviaCampaignActions', [
    'forgetMeasuredStart',
    'recheckWaitingStart',
    'refreshSessionInputAdmission',
    'selectedIndexEntry',
    'selectedSessionEntry',
  ]);
  const { restoreSelectedSessionDraft, saveSelectedSessionDraft, submitInput, tellReplyDue } = lateBound(
    'SylviaPlayLoop',
    ['restoreSelectedSessionDraft', 'saveSelectedSessionDraft', 'submitInput', 'tellReplyDue'],
  );
  const { renderSidebarState } = lateBound('SylviaShell', ['renderSidebarState']);
  // ---- End of imports ----
  /**
   * @typedef {{ id: string, campaignId: string, sessionId: string | null, history: string, snapshot: string,
   *   panels: string, refreshHistory?: () => void, [part: string]: unknown }} CampaignOpening
   * @typedef {{ session_id: string, role?: string }} ViewSession
   * @typedef {{ campaign_id: string, session_id?: string, writer?: string, display_name?: string,
   *   availability?: string, sessions?: ViewSession[] }} ViewIndexEntry
   * @typedef {{ latest: boolean, anchor: { card: HTMLElement, key: string, offset: number } | null,
   *   written: number | null, gestureUntil: number, pointerDown: boolean, width: number, height: number,
   *   content: number, resize?: ResizeObserver }} ChronologyFollow
   * @typedef {{ value: string, label: string }} QuestionOption
   * @typedef {{ id: string, question: string, type: string, options: QuestionOption[], awaiting: boolean, key: string,
   *   toolCallId?: string, index: number, answer?: { label: string } }} BuilderQuestion
   */

  function selectedCampaignOpening() {
    const opening = state.campaignOpening;
    return opening &&
      state.view === 'session' &&
      state.activeCampaignId === opening.campaignId &&
      state.activeSessionId === opening.sessionId
      ? opening
      : null;
  }
  function cancelCampaignOpening() {
    const opening = state.campaignOpening;
    state.campaignOpening = null;
    if (opening?.id && state.bridge?.cancel_display_load)
      void state.bridge.cancel_display_load(opening.id).catch(() => {});
  }
  // Display readiness never interrupts a saved turn; it only gates controls using unfinished data.
  function campaignDisplayPending() {
    const opening = selectedCampaignOpening();
    return Boolean(opening && ['history', 'snapshot', 'panels'].some((part) => opening[part] !== 'ready'));
  }
  /** @param {CampaignOpening | null} opening @param {string} part @param {string} result */
  function updateCampaignOpening(opening, part, result) {
    if (!opening || selectedCampaignOpening() !== opening) return;
    opening[part] = result;
    const failed = ['history', 'snapshot', 'panels'].filter((key) => opening[key] === 'error');
    const loading = ['history', 'snapshot', 'panels'].filter((key) => opening[key] === 'loading');
    const notice = $('campaign-loading-status');
    notice.hidden = !failed.length && !loading.length;
    notice.innerHTML = failed.length
      ? 'Some campaign data could not be loaded. Saved history is kept. ' +
        '<button type="button" class="btn btn-secondary btn-sm" data-retry-display>Retry loading</button>'
      : loading.length
        ? 'Loading game state and panels…'
        : '';
    notice.querySelector('[data-retry-display]')?.addEventListener('click', () => {
      if (selectedCampaignOpening() === opening) void openCampaign(opening.campaignId, opening.sessionId);
    });
    refreshSessionInputAdmission();
    if (!failed.length && !loading.length && state.activeSessionRole === 'dm')
      void tellReplyDue(opening.campaignId, opening.sessionId);
  }
  /**
   * Say that the open campaign's panels can't be read, with Retry, as an opening that fails does. A chat that
   * was only refreshed has no opening, so it gets one here. False when no campaign's chat is open.
   */
  function panelsUnread() {
    if (window.__sylviaPanelContext || state.view !== 'session' || state.activeSessionRole !== 'dm') return false;
    if (!selectedCampaignOpening())
      state.campaignOpening = {
        id: crypto.randomUUID(),
        campaignId: state.activeCampaignId,
        sessionId: state.activeSessionId,
        history: 'ready',
        snapshot: 'ready',
        panels: 'ready',
      };
    const opening = selectedCampaignOpening();
    if (opening?.panels !== 'error') updateCampaignOpening(opening, 'panels', 'error');
    return true;
  }
  /** The panels that couldn't be read are drawn after all. */
  function panelsReadAgain() {
    const opening = selectedCampaignOpening();
    if (opening?.panels === 'error') updateCampaignOpening(opening, 'panels', 'ready');
  }
  // ---- Open a campaign session and render its authoritative projection ----
  /** @param {string} campaignId @param {string | null} [sessionId] */
  async function openCampaign(campaignId, sessionId = null, { restoreOnly = false } = {}) {
    const retryDisplay = campaignDisplayPending();
    cancelCampaignOpening();
    const previousView = state.view;
    const previousCampaignId = state.activeCampaignId,
      previousSessionId = state.activeSessionId;
    saveSelectedSessionDraft();
    hideConstructionPanel(false);
    showSessionView();
    setWebResearchPermission(false);
    state.activeCampaignId = campaignId;
    const indexEntry = state.campaigns.find(
      (/** @type {ViewIndexEntry} */ campaign) => campaign.campaign_id === campaignId,
    );
    const sessions = indexEntry && Array.isArray(indexEntry.sessions) ? indexEntry.sessions : [];
    const selectedSession =
      sessions.find((/** @type {ViewSession} */ session) => session.session_id === sessionId) ||
      sessions.find((/** @type {ViewSession} */ session) => session.session_id === state.activeSessionId) ||
      sessions.find(
        (/** @type {ViewSession} */ session) => indexEntry && session.session_id === indexEntry.session_id,
      ) ||
      null;
    state.activeSessionId = selectedSession ? selectedSession.session_id : indexEntry && indexEntry.session_id;
    state.activeSessionRole = selectedSession ? selectedSession.role : indexEntry && indexEntry.writer;
    if (
      previousCampaignId !== campaignId ||
      previousSessionId !== state.activeSessionId ||
      state.activeSessionRole !== 'dm'
    ) {
      gamePanels().leave();
      state.panelProjectionKey = null;
      renderRulesetPanelProjection(null);
    }
    const openingSelection =
      previousView !== 'session' || previousCampaignId !== campaignId || previousSessionId !== state.activeSessionId;
    // A map action refreshes this same chat. Invalidate any pending read but keep the
    // loaded pages, or replies falling off the newest page vanish until loaded again.
    const history = state.displayHistory;
    if (
      openingSelection ||
      retryDisplay ||
      state.activeSessionRole !== 'dm' ||
      history?.sessionId !== state.activeSessionId
    )
      state.displayHistory = null;
    else if (history) history.generation++;
    /** @type {CampaignOpening | null} */
    const opening =
      openingSelection || retryDisplay
        ? {
            id: crypto.randomUUID(),
            campaignId,
            sessionId: state.activeSessionId,
            history: 'loading',
            snapshot: 'loading',
            panels: state.activeSessionRole === 'dm' ? 'loading' : 'ready',
          }
        : null;
    state.campaignOpening = opening;
    $('campaign-loading-status').hidden = true;
    if (openingSelection) {
      forgetMeasuredStart(state.activeSessionId);
      const openingName = indexEntry?.display_name || 'Campaign';
      $('session-title').textContent = openingName;
      updateChronology(
        $('chronology'),
        '<div class="empty-state" data-chronology-key="opening-campaign">' +
          '<div class="empty-icon">◇</div>' +
          `<div>Opening ${escapeHtml(openingName)}…</div>` +
          '<div class="muted">Saved history and game panels are loading.</div>' +
          '</div>',
        () => {},
      );
    }
    ensureSessionActivity({
      sessionId: state.activeSessionId,
      sessionRole: state.activeSessionRole,
      campaignId,
    });
    const openingSessionId = state.activeSessionId;
    const stillSelected = () =>
      state.view === 'session' &&
      state.activeCampaignId === campaignId &&
      state.activeSessionId === openingSessionId &&
      (!opening || state.campaignOpening === opening);
    restoreSelectedSessionDraft();
    state.activeSnapshot = null;
    refreshSessionInputAdmission();
    updateLifecycleControls(null, null);
    if (opening && state.activeSessionRole === 'dm')
      renderRulesetPanelProjection(gamePanels().loading(campaignId, openingSessionId));
    $('export-campaign-btn').disabled = !indexEntry;
    renderBuilderChatRail();
    renderSidebarState();
    $('builder-input-options').hidden = state.activeSessionRole !== 'builder';
    updateCampaignSetupControl();
    updateModelSwitchButtons();
    // Start the small state read first, then let conversation and panels finish independently.
    const loadState = async () => {
      try {
        const snap = await state.bridge.snapshot(campaignId, opening?.id);
        if (!stillSelected()) return;
        if (!snap) throw new Error('Snapshot unavailable');
        state.activeSnapshot = snap;
        const displayName = selectedIndexEntry()?.display_name || snap.display_name;
        $('session-title').textContent = displayName || 'Campaign';
        updateLifecycleControls(indexEntry, snap);
        updateCampaignOpening(opening, 'snapshot', 'ready');
        void recheckWaitingStart();
      } catch {
        if (!stillSelected()) return;
        updateCampaignOpening(opening, 'snapshot', 'error');
        if (!opening) setInlineStatus('Snapshot unavailable');
        updateLifecycleControls(null, null);
        return;
      }
      if (!stillSelected()) return;
      if (state.activeSessionRole === 'dm') {
        const loaded = await renderRulesetPanels(campaignId, true, opening?.id);
        if (!stillSelected()) return;
        // No answer means a newer read overtook this one and draws the panels itself: nothing failed.
        // A read that failed has said so already.
        if (loaded !== false) updateCampaignOpening(opening, 'panels', 'ready');
      }
    };
    await Promise.all([
      loadState(),
      renderPlayerProjection(campaignId, openingSessionId, { loadPanels: false, opening }),
    ]);
    if (!stillSelected()) return;
    const canSubmit = refreshSessionInputAdmission();
    const builderCanSubmit = canSubmit && state.activeSessionRole === 'builder';
    $('attach-builder-sources-btn').disabled = !builderCanSubmit || selectedSessionIsWorking();
    $('allow-public-web').disabled = !builderCanSubmit || selectedSessionIsWorking();
    if (!campaignDisplayPending()) {
      opening?.refreshHistory?.();
      const activity = selectedActivity();
      setInlineStatus(
        activityIsWorking(activity)
          ? `${state.activeSessionRole === 'builder' ? 'Builder' : 'Game Master'} is working…`
          : activity && ['interrupted', 'stopped'].includes(activity.phase)
            ? activity.terminalLabel || 'Generation was interrupted'
            : '',
      );
      if (state.panelProjection) renderRulesetPanelProjection(state.panelProjection);
    }
    if (
      !restoreOnly &&
      indexEntry &&
      indexEntry.availability === 'draft' &&
      state.activeSessionRole === 'builder' &&
      !state.activeCreationSubflow
    ) {
      try {
        await resumeGuidedCampaignDraft(campaignId, state.activeSessionId);
      } catch {
        if (!stillSelected()) return;
        setInlineStatus('Campaign Draft could not be resumed');
      }
    }
  }
  /** @param {JsonRecord | null} indexEntry @param {any} snapshot */
  function updateLifecycleControls(indexEntry, snapshot) {
    const lifecycle = snapshot && ((snapshot.lifecycle && snapshot.lifecycle.value) || snapshot.lifecycle);
    const selected = Boolean(snapshot);
    const updateRules = $('campaign-rules-update');
    if (updateRules) {
      const id = `${snapshot?.campaign_id || ''}:${state.activeSessionRole || ''}`;
      if (updateRules.dataset.campaignId !== id) state.rulesUpdateController?.reset();
      updateRules.dataset.campaignId = id;
      updateRules.hidden = !selected || lifecycle !== 'active' || state.activeSessionRole !== 'dm';
    }
    const session = selectedSessionEntry(indexEntry);
    const canRename = selected && lifecycle === 'active';
    const canStop = selected && Boolean(session) && session.status === 'active';
    const canResume = selected && lifecycle === 'active' && Boolean(session) && session.status === 'stopped';
    const canFinalize =
      indexEntry &&
      indexEntry.availability !== 'draft' &&
      selected &&
      lifecycle === 'active' &&
      Boolean(session) &&
      session.role === 'builder' &&
      session.status === 'active';
    $('rename-campaign-btn').disabled = !canRename;
    for (const [controlId, available] of [
      ['stop-session-btn', canStop],
      ['resume-session-btn', canResume],
      ['finalize-construction-btn', canFinalize],
    ]) {
      const control = $(controlId);
      control.disabled = !available;
      control.hidden = !available;
    }
    $('lifecycle-actions').hidden = !(canResume || canFinalize);
    $('archive-campaign-btn').disabled = !selected || lifecycle !== 'active';
    $('restore-campaign-btn').disabled = !selected || !['archived', 'tombstoned'].includes(lifecycle);
    $('trash-campaign-btn').disabled = !selected || !['active', 'archived'].includes(lifecycle);
    $('purge-campaign-btn').disabled = !selected || lifecycle !== 'tombstoned';
    $('settings-campaign-context').textContent = selected
      ? `Selected: ${snapshot.display_name || snapshot.campaign_id} · ${lifecycle}`
      : 'Select a campaign to export, rename, archive, or delete.';
  }
  function clearCampaignFrame() {
    state.activeSessionRole = null;
    if ($('compact-context-btn')) $('compact-context-btn').disabled = true;
    $('session-title').textContent = 'No campaign selected';
    $('player-input').disabled = true;
    $('send-btn').disabled = true;
    $('builder-input-options').hidden = true;
    updateCampaignSetupControl();
    $('attach-builder-sources-btn').disabled = true;
    $('allow-public-web').disabled = true;
    setWebResearchPermission(false);
    $('export-campaign-btn').disabled = true;
    updateLifecycleControls(null, null);
    $('settings-campaign-context').textContent = 'Select a campaign to export, rename, archive, or delete.';
    updateModelSwitchButtons();
    state.panelProjectionKey = null;
    renderRulesetPanelProjection(null);
  }
  /** @param {JsonRecord | null | undefined} context */
  function renderSessionModelState(context) {
    const modelState = context && context.model_state;
    state.sessionReasoning = {
      sessionId: state.activeSessionId,
      value: context?.reasoning_state || null,
      modelState,
      speed: context?.speed_state || null,
    };
    renderReasoningPicker();
    const current = modelState && modelState.current;
    if (!current) return;
    const index = state.modelChoices.findIndex(
      (/** @type {{ provider_id: string, model_id: string }} */ choice) =>
        choice.provider_id === current.provider_id && choice.model_id === current.model_id,
    );
    $('chat-model-choice').value = index >= 0 ? String(index) : '';
    renderChatModelPicker();
    updateModelSwitchButtons();
  }
  // Keep the focused summary, animation and opted-in Thinking nodes across timer updates.
  /** @param {Element} current @param {Element} next */
  function syncActivityRow(current, next) {
    const summary = current.querySelector('summary');
    const nextSummary = next.querySelector('summary');
    if (!summary?.firstChild || !nextSummary?.firstChild) return false;
    summary.firstChild.nodeValue = nextSummary.firstChild.nodeValue;
    current.dataset.activityPhase = next.dataset.activityPhase;
    for (const selector of ['[data-activity-status]', '[data-activity-time]']) {
      const oldText = summary.querySelector(selector);
      const newText = nextSummary.querySelector(selector);
      if (
        selector === '[data-activity-status]' &&
        oldText &&
        newText &&
        oldText.getAttribute('aria-live') !== newText.getAttribute('aria-live')
      ) {
        oldText.setAttribute('aria-live', /** @type {string} */ (newText.getAttribute('aria-live')));
      }
      if (oldText && newText && oldText.textContent !== newText.textContent) {
        oldText.textContent = newText.textContent;
        if (
          selector === '[data-activity-status]' &&
          !window.matchMedia?.('(prefers-reduced-motion: reduce)')?.matches
        ) {
          oldText.animate?.(
            [
              { opacity: 0.35, transform: 'translateY(2px)' },
              { opacity: 1, transform: 'translateY(0)' },
            ],
            { duration: 160, easing: 'ease-out' },
          );
        }
      }
    }
    const trail = current.querySelector('.agent-activity-trail');
    const nextTrail = next.querySelector('.agent-activity-trail');
    if (!trail || !nextTrail) return true;
    /** @type {Map<string | undefined, Element>} */
    const retained = new Map(Array.from(trail.children).map((child) => [child.dataset.activityEntry, child]));
    const desired = Array.from(nextTrail.children);
    desired.forEach((child, index) => {
      let existing = child.dataset.activityEntry
        ? retained.get(child.dataset.activityEntry)
        : trail.querySelector('[data-activity-observation]');
      if (
        existing &&
        existing.dataset.thinkingResponse &&
        existing.dataset.thinkingVersion === child.dataset.thinkingVersion
      ) {
        // Private inspection text is owned by its open Thinking control.
      } else if (existing && existing.outerHTML !== child.outerHTML) {
        existing.innerHTML = child.innerHTML;
        if (child.dataset.thinkingVersion) existing.dataset.thinkingVersion = child.dataset.thinkingVersion;
      }
      existing ||= child;
      if (trail.children[index] !== existing) trail.insertBefore(existing, trail.children[index] || null);
    });
    while (trail.children.length > desired.length) /** @type {Element} */ (trail.lastElementChild).remove();
    return true;
  }
  // Whether the player is following the newest Story reply, and where they are reading if not.
  //
  // Following is the player's choice, so only the player's own scrolling changes it: never a
  // measurement taken while Story changes, since text growing below the view (a portrait loading, a
  // beat arriving, a column rewrapping) is not the player scrolling away. Only a deliberate Send or
  // "Jump to latest" brings a reader who scrolled back down.
  //
  // A reader who is not following keeps the card at the top of their view where it is on screen.
  // The browser's own scroll anchoring is off (it moved Story only sometimes), and a bare scroll
  // position isn't enough: a narrower column rewraps the text above the view taller, which slides
  // the view up to older text.
  /** @type {WeakMap<Element, ChronologyFollow>} */
  const chronologyFollowState = new WeakMap();
  const STORY_LATEST_SLACK = 48;
  // How long after a wheel, key, touch or pointer release a scroll still counts as the player's.
  const STORY_GESTURE_MS = 800;
  /** @param {Element} container */
  function chronologyAtLatest(container) {
    return container.scrollHeight - container.scrollTop - container.clientHeight <= STORY_LATEST_SLACK;
  }
  /** @param {Element} container */
  function chronologyFollow(container) {
    let follow = /** @type {ChronologyFollow} */ (chronologyFollowState.get(container));
    if (follow) return follow;
    follow = /** @type {ChronologyFollow} */ ({
      latest: chronologyAtLatest(container),
      anchor: null,
      written: null,
      gestureUntil: 0,
      pointerDown: false,
      width: container.clientWidth,
      height: container.clientHeight,
      content: container.scrollHeight,
    });
    chronologyFollowState.set(container, follow);
    const gesture = () => {
      follow.gestureUntil = Date.now() + STORY_GESTURE_MS;
    };
    container.addEventListener?.(
      'wheel',
      (/** @type {Event} */ event) => {
        gesture();
        if (chronologyHoldsForm(container)) return;
        // Upward wheel at the bottom: the player is leaving, even before the scroll lands.
        if (/** @type {WheelEvent} */ (event).deltaY < 0 && container.scrollTop > 0) follow.latest = false;
      },
      { passive: true },
    );
    container.addEventListener?.('touchmove', gesture, { passive: true });
    container.addEventListener?.('keydown', gesture);
    container.addEventListener?.('pointerdown', () => {
      follow.pointerDown = true;
      gesture();
    });
    const release = () => {
      if (!follow.pointerDown) return;
      follow.pointerDown = false;
      gesture();
      settleChronology(container);
    };
    container.ownerDocument?.defaultView?.addEventListener('pointerup', release);
    container.ownerDocument?.defaultView?.addEventListener('pointercancel', release);
    container.ownerDocument?.addEventListener?.('selectionchange', () => updateStoryJump(container));
    container.addEventListener?.(
      'scroll',
      () => {
        if (!container.clientHeight) return;
        if (chronologyHoldsForm(container)) {
          settleChronology(container);
          return;
        }
        // Story's own writes (pinning to the newest reply, keeping a reader's card in place) are
        // not the player's choice, and neither is the browser clamping the view when Story's box
        // changes size. In a steady box, a scroll is the player's; while the text grows or
        // shrinks, only one during the player's own gesture is.
        const ours = follow.written !== null && Math.abs(container.scrollTop - follow.written) < 1;
        follow.written = null;
        const sameBox = follow.width === container.clientWidth && follow.height === container.clientHeight;
        const sameText = follow.content === container.scrollHeight;
        follow.content = container.scrollHeight;
        if (ours || !sameBox || (!sameText && !follow.pointerDown && Date.now() >= follow.gestureUntil)) {
          // The layout moved the view: put the reader's card back, or keep following.
          settleChronology(container);
          return;
        }
        follow.latest = chronologyAtLatest(container);
        if (!follow.latest) captureStoryAnchor(container, follow);
        updateStoryJump(container);
      },
      { passive: true },
    );
    if (typeof ResizeObserver === 'function') {
      // Story's box or any card in it changing size: a layout switch, the composer growing, a
      // portrait loading or a card opening. Follow the newest reply, or keep the reader's card.
      follow.resize = new ResizeObserver(() => {
        follow.width = container.clientWidth;
        follow.height = container.clientHeight;
        follow.content = container.scrollHeight;
        settleChronology(container);
      });
      follow.resize.observe(container);
    }
    return follow;
  }
  // Whether the player is selecting text in Story: Story never moves under a selection.
  /** @param {Element} container @param {ChronologyFollow} follow */
  function storySelecting(container, follow) {
    if (follow.pointerDown) return true;
    const selection = container.ownerDocument?.getSelection?.();
    return Boolean(
      selection && !selection.isCollapsed && selection.anchorNode && container.contains(selection.anchorNode),
    );
  }
  // Where a card sits in the view, from the layout rather than from where it is drawn: a card's
  // entrance animation slides it a few pixels on screen, and replays when Story is shown again,
  // so a drawn position taken mid-animation would leave the reader off by that slide.
  /** @param {Element} container @param {HTMLElement} card @returns {{ top: number, bottom: number }} */
  function storyCardPlace(container, card) {
    const box = /** @type {HTMLElement} */ (container);
    if (typeof card.offsetTop === 'number' && typeof box.offsetTop === 'number') {
      // offsetTop counts from the nearest positioned ancestor: Story itself, or the one they share.
      const base = card.offsetParent === box ? 0 : box.offsetTop + box.clientTop;
      const top = card.offsetTop - base - box.scrollTop;
      return { top, bottom: top + card.offsetHeight };
    }
    const view = container.getBoundingClientRect();
    const rect = card.getBoundingClientRect();
    return { top: rect.top - view.top, bottom: rect.bottom - view.top };
  }
  // The card the reader's view is held by, and how far it sits from the view's top edge: the
  // first card that starts in view, so the text on screen stays put when a card above it rewraps
  // to a new height. A card shown only in part above it keeps its visible end where it was. When
  // one card fills the whole view, it holds the view itself.
  /** @param {Element} container @param {ChronologyFollow} follow */
  function captureStoryAnchor(container, follow) {
    if (!container.clientHeight || typeof container.getBoundingClientRect !== 'function') return;
    const cards = /** @type {HTMLElement[]} */ (Array.from(container.children));
    for (let index = 0; index < cards.length; index += 1) {
      const place = storyCardPlace(container, cards[index]);
      if (place.bottom <= 1) continue;
      const next = place.top < 0 ? cards[index + 1] : undefined;
      const nextPlace = next ? storyCardPlace(container, next) : null;
      const [card, top] =
        next && nextPlace && nextPlace.top < container.clientHeight ? [next, nextPlace.top] : [cards[index], place.top];
      follow.anchor = { card, key: card.dataset?.chronologyKey || '', offset: top };
      return;
    }
    follow.anchor = null;
  }
  /** @param {Element} container @param {number} top */
  function writeStoryScroll(container, top) {
    const follow = chronologyFollow(container);
    const before = container.scrollTop;
    container.scrollTop = top;
    if (Math.abs(container.scrollTop - before) >= 1) follow.written = container.scrollTop;
  }
  // Put Story where the player wants it: at the newest reply when following, otherwise with the
  // reader's card where it was on screen. Writes only when something moved, so a scroll under way
  // is never cut short.
  /** @param {Element} container */
  function settleChronology(container) {
    const follow = chronologyFollow(container);
    if (!container.clientHeight) return;
    if (chronologyHoldsForm(container)) {
      // The Story that takes the form's place opens at its newest reply.
      follow.latest = true;
      follow.anchor = null;
      updateStoryJump(container);
      return;
    }
    follow.resize?.observe(container);
    for (const card of Array.from(container.children)) follow.resize?.observe(card);
    if (follow.latest && !storySelecting(container, follow)) {
      if (container.scrollHeight - container.scrollTop - container.clientHeight > 0)
        writeStoryScroll(container, container.scrollHeight);
    } else if (follow.anchor && typeof container.getBoundingClientRect === 'function') {
      const { key, offset } = follow.anchor;
      const card = follow.anchor.card.isConnected
        ? follow.anchor.card
        : key
          ? /** @type {HTMLElement | undefined} */ (
              Array.from(container.children).find(
                (child) => /** @type {HTMLElement} */ (child).dataset?.chronologyKey === key,
              )
            )
          : null;
      if (card) {
        const moved = storyCardPlace(container, card).top - offset;
        if (Math.abs(moved) >= 1) writeStoryScroll(container, container.scrollTop + moved);
        follow.anchor = { card, key, offset };
      }
    }
    follow.content = container.scrollHeight;
    updateStoryJump(container);
  }
  // A card to be read from its top, such as one the player must answer: Story shows its first line
  // even where the whole card doesn't fit, and holds it there until the player scrolls.
  /** @param {HTMLElement} card */
  function readStoryFrom(card) {
    const container = /** @type {HTMLElement} */ (card.parentElement);
    const follow = chronologyFollow(container);
    follow.latest = false;
    follow.anchor = { card, key: card.dataset.chronologyKey || '', offset: 20 };
    settleChronology(container);
  }

  // Whether a form (marked `data-story-form`) is showing in Story's place. A form has no newest reply
  // to follow or jump to: it scrolls only where the player takes it. A hidden one changes nothing.
  /** @param {Element} container */
  function chronologyHoldsForm(container) {
    return Array.from(container.children).some(
      (child) =>
        /** @type {HTMLElement} */ (child).dataset?.storyForm !== undefined &&
        !(/** @type {HTMLElement} */ (child).hidden),
    );
  }
  // "Jump to latest" shows while the newest reply is out of view and Story isn't following it.
  /** @param {Element} container */
  function updateStoryJump(container) {
    const jump = container.id === 'chronology' ? $('story-jump-btn') : null;
    if (!jump) return;
    const follow = chronologyFollowState.get(container);
    const away = Boolean(
      follow &&
      container.clientHeight &&
      !chronologyHoldsForm(container) &&
      (!follow.latest || storySelecting(container, follow)) &&
      container.scrollHeight - container.scrollTop - container.clientHeight > STORY_LATEST_SLACK,
    );
    if (jump.hidden === away) jump.hidden = !away;
  }
  // A deliberate Send or "Jump to latest": follow the newest reply again.
  function followStoryLatest(container = $('chronology')) {
    if (!container) return;
    const follow = chronologyFollow(container);
    follow.latest = true;
    follow.anchor = null;
    const selection = container.ownerDocument?.getSelection?.();
    if (selection && !selection.isCollapsed && selection.anchorNode && container.contains(selection.anchorNode))
      selection.removeAllRanges();
    settleChronology(container);
  }
  // The markup each Story card was last drawn from. A card is drawn again only when its markup
  // changes, not when its page differs from it: a speaker's portrait filled in, a section the
  // player opened or a button a click is waiting on are not changes. Drawing such a card again
  // took its portraits off and put them back, and the Story, shorter for that moment, pulled a
  // reader at the bottom up by their height on every poll while the GM worked.
  /** @type {WeakMap<Element, string>} */
  const drawnFrom = new WeakMap();
  // A card whose contents were written outside updateChronology: compare its page next time.
  /** @param {Element} card */
  function forgetDrawnMarkup(card) {
    drawnFrom.delete(card);
  }
  // Update only chronology cards whose authoritative projection changed.
  // Keeping stable card elements prevents streaming polls from replaying every
  // entrance animation or resetting the player's expanded cards and scroll.
  /** @param {any} container @param {string} html @param {() => void} wireControls */
  function updateChronology(container, html, wireControls) {
    if (container.dataset.chronologyHtml === html || container.innerHTML === html) return false;

    const follow = chronologyFollow(container);
    // The reader's card as it is on screen now, before the redraw moves anything.
    if (!follow.latest || storySelecting(container, follow)) captureStoryAnchor(container, follow);
    const expandedKeys = new Set(
      Array.from(container.querySelectorAll('.story-card.expanded[data-chronology-key]'))
        .map((card) => card.dataset.chronologyKey)
        .filter(Boolean),
    );
    const openDisclosures = new Set(
      Array.from(container.querySelectorAll('details[data-disclosure-key]'))
        .filter((element) => element.open)
        .map((element) => element.dataset.disclosureKey),
    );
    const template = document.createElement('template');
    template.innerHTML = html;
    const nextCards = Array.from(template.content.children);

    // A history page or a GM activity row can change the index of every reply below it.
    // Remove departed rows first and insert new rows around the retained cards. Replacing
    // those cards would replay their entrance animation, blanking the visible story.
    const nextKeys = new Set(nextCards.map((card) => card.dataset.chronologyKey));
    const retained = new Map();
    for (const card of Array.from(container.children)) {
      const key = card.dataset.chronologyKey;
      if (!key) continue;
      if (!nextKeys.has(key)) card.remove();
      else {
        // Multiple narration beats can share an attempt key. Match them in story order.
        if (!retained.has(key)) retained.set(key, []);
        retained.get(key).push(card);
      }
    }
    nextCards.forEach((nextCard, index) => {
      const nextKey = nextCard.dataset.chronologyKey;
      const atIndex = container.children[index];
      const currentCard = nextKey ? retained.get(nextKey)?.shift() : atIndex;
      if (!currentCard) {
        drawnFrom.set(nextCard, nextKey ? nextCard.innerHTML : nextCard.outerHTML);
        if (atIndex) container.insertBefore(nextCard, atIndex);
        else container.appendChild(nextCard);
        return;
      }
      if (currentCard !== atIndex) {
        if (container.moveBefore) container.moveBefore(currentCard, atIndex);
        else container.insertBefore(currentCard, atIndex);
      }
      if (nextKey) {
        if (currentCard.classList.contains('agent-activity')) {
          // The activity row is kept current in place, by its timer and syncActivityRow.
          forgetDrawnMarkup(currentCard);
          if (syncActivityRow(currentCard, nextCard)) return;
        }
        if (currentCard.className !== nextCard.className) currentCard.className = nextCard.className;
        // What a card says about itself, such as whether a reply is running, is on its root.
        for (const { name, value } of nextCard.attributes) {
          if (name !== 'class' && currentCard.getAttribute(name) !== value) currentCard.setAttribute(name, value);
        }
        for (const name of currentCard.getAttributeNames()) {
          if (!nextCard.hasAttribute(name)) currentCard.removeAttribute(name);
        }
        if ((drawnFrom.get(currentCard) ?? currentCard.innerHTML) !== nextCard.innerHTML) {
          currentCard.innerHTML = nextCard.innerHTML;
        }
        drawnFrom.set(currentCard, nextCard.innerHTML);
        return;
      }
      if ((drawnFrom.get(currentCard) ?? currentCard.outerHTML) !== nextCard.outerHTML) {
        drawnFrom.set(nextCard, nextCard.outerHTML);
        currentCard.replaceWith(nextCard);
      }
    });
    while (container.children.length > nextCards.length) {
      container.lastElementChild.remove();
    }
    container.querySelectorAll('[data-chronology-key]').forEach((/** @type {Element} */ card) => {
      if (expandedKeys.has(card.dataset.chronologyKey)) card.classList.add('expanded');
    });
    container.dataset.chronologyHtml = html;
    container.querySelectorAll('details[data-disclosure-key]').forEach((/** @type {HTMLDetailsElement} */ element) => {
      element.open = openDisclosures.has(element.dataset.disclosureKey);
    });
    wireControls();
    wireThinkingInspection(container);
    // Move the reader only when they need moving. The browser scrolls off the page's thread, so a
    // position read here trails a scroll under way, and any write cuts that scroll short: writing a
    // read position back would pull a reader up while the GM's beats arrive.
    settleChronology(container);
    return true;
  }
  /** @param {unknown} key */
  function chronologyKeyAttribute(key) {
    return ` data-chronology-key="${escapeHtml(String(key))}"`;
  }
  /** @param {any} element @param {(event: Event) => void} handler */
  function replaceClickHandler(element, handler) {
    if (element.sylviaClickHandler) {
      element.removeEventListener('click', element.sylviaClickHandler);
    }
    element.sylviaClickHandler = handler;
    element.addEventListener('click', handler);
  }
  /** @param {unknown} name */
  function readableToolName(name) {
    return String(name || 'ruleset')
      .replace(/^tool_\d+_/, '')
      .replaceAll('_', ' ')
      .replace(/\b\w/g, (letter) => letter.toUpperCase());
  }
  // A refusal by one of the Ruleset's own character rules: its message is the rule's sentence.
  const RULE_REFUSAL = 'character_initial_state_rule_rejected';
  /**
   * Why the character was refused, as the player sees it: the sentences of the Ruleset's character
   * rules that refused it, without field paths or the guidance written for the Builder, which keeps
   * the whole refusal in its context. Any other refusal reads as one plain line. Never submitted
   * values, source text or tool arguments.
   * @param {JsonRecord} result
   */
  function participantRejectionDetail(result) {
    const text = (/** @type {unknown} */ value) => (typeof value === 'string' ? value.trim().slice(0, 500) : '');
    const diagnostics = Array.isArray(result.validation_errors) ? result.validation_errors : [];
    const reasons = [
      result.code === RULE_REFUSAL ? text(result.message) : '',
      ...diagnostics.map((issue) => (issue && issue.code === RULE_REFUSAL ? text(issue.message) : '')),
    ].filter(Boolean);
    /** @type {string[]} */
    const lines = [];
    const seen = new Set();
    for (const reason of reasons) {
      const key = reason.replace(/[.\s]+$/, '').toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      lines.push(reason);
    }
    if (!lines.length) return "Some of this character's details don't fit the rules yet. Sylvia is fixing them.";
    if (lines.length > 3) return [...lines.slice(0, 3), 'Other choices need fixing too.'].join('\n');
    return lines.join('\n');
  }
  // Read only the bounded display fields from a saved ask_question result.
  /** @param {any} content @param {unknown} messageKey @param {number} messageIndex @returns {BuilderQuestion | null} */
  function builderQuestionFromEvidence(content, messageKey, messageIndex) {
    if (String((content && content.tool_name) || '') !== 'ask_question') return null;
    const result = content && content.result;
    if (!result || typeof result !== 'object' || result.success !== true) return null;
    const widget = result.widget;
    const data = widget && typeof widget === 'object' && widget.data;
    const type = String((widget && widget.type) || '');
    if (
      !data ||
      typeof data !== 'object' ||
      !['select', 'cascade', 'text', 'confirm'].includes(type) ||
      typeof data.id !== 'string' ||
      !data.id.trim() ||
      typeof data.question !== 'string' ||
      !data.question.trim()
    )
      return null;
    /** @type {QuestionOption[]} */
    let options = [];
    const normalizedOptions = (/** @type {any[]} */ rawOptions) =>
      /** @type {QuestionOption[]} */ (
        rawOptions
          .map((option) => {
            if (typeof option === 'string' && option.length) {
              return { value: option, label: option };
            }
            if (
              !option ||
              typeof option !== 'object' ||
              typeof option.value !== 'string' ||
              !option.value.length ||
              typeof option.label !== 'string' ||
              !option.label.length
            ) {
              return null;
            }
            return { value: option.value, label: option.label };
          })
          .filter(Boolean)
      );
    if (type === 'select' || type === 'cascade') {
      if (!Array.isArray(data.options)) return null;
      options = normalizedOptions(data.options);
      if (!options.length) return null;
    } else if (type === 'confirm') {
      options =
        Array.isArray(data.options) && data.options.length
          ? normalizedOptions(data.options)
          : [
              { value: 'Yes', label: 'Yes' },
              { value: 'No', label: 'No' },
            ];
      if (!options.length) return null;
    }
    return {
      id: data.id,
      question: data.question,
      type,
      options,
      awaiting: result.status === 'awaiting_answer',
      key: String(messageKey || content.tool_call_id || `${messageIndex}-${data.id}`),
      toolCallId: content.tool_call_id,
      index: messageIndex,
    };
  }
  /** @param {string | undefined} sessionId @param {string | undefined} questionKey */
  function builderQuestionDraft(sessionId, questionKey) {
    return state.builderQuestionDrafts.get(sessionId)?.get(questionKey) || {};
  }
  /**
   * @param {BuilderQuestion} question @param {string} key
   * @param {{ groupId: string, active: boolean, busy: boolean }} state
   */
  function builderQuestionCardMarkup(question, key, { groupId, active, busy }) {
    if (question.answer) {
      return (
        `<fieldset class="story-card builder-question-card"${key}>` +
        `<legend class="story-header">Builder question</legend>` +
        `<div class="builder-question-text">${escapeHtml(question.question)}</div>` +
        `<div class="story-text builder-question-answer" aria-label="Answer">` +
        `${escapeHtml(question.answer.label)}</div>` +
        `<div class="builder-question-note">Answered</div></fieldset>`
      );
    }
    const disabled = !active || busy;
    const controlId = `builder-question-${question.index}`;
    const labelId = `${controlId}-label`;
    const formAttribute = active ? ` form="${escapeHtml(groupId)}"` : '';
    const controlAttributes =
      ` data-builder-question-control data-builder-question-key="${escapeHtml(question.key)}"` +
      ` data-builder-question-type="${escapeHtml(question.type)}"` +
      ` data-builder-question-text="${escapeHtml(question.question)}"` +
      ` data-builder-question-order="${question.index}"` +
      `${formAttribute} aria-labelledby="${escapeHtml(labelId)}"` +
      (disabled ? ' disabled' : '');
    let controls;
    if (question.type === 'text') {
      controls =
        `<textarea id="${escapeHtml(controlId)}" rows="3"` +
        `${controlAttributes} placeholder="Write your answer"></textarea>`;
    } else {
      const options = question.options
        .map((option) => `<option value="${escapeHtml(option.value)}">` + `${escapeHtml(option.label)}</option>`)
        .join('');
      const customId = `${controlId}-custom`;
      controls =
        `<select id="${escapeHtml(controlId)}"${controlAttributes}>` +
        `<option value="">Choose an answer</option>${options}</select>` +
        `<label for="${escapeHtml(customId)}" class="builder-question-custom-label">` +
        `Or write your own answer</label>` +
        `<input id="${escapeHtml(customId)}" type="text" value=""` +
        ` data-builder-question-control data-builder-question-key="${escapeHtml(question.key)}"` +
        ` data-builder-question-type="custom"${formAttribute}` +
        ` aria-label="Your own answer for ${escapeHtml(question.question)}"` +
        (disabled ? ' disabled' : '') +
        `>`;
    }
    const note = active ? '' : '<div class="builder-question-note">A later reply closed these controls.</div>';
    return (
      `<fieldset class="story-card builder-question-card"${key}>` +
      `<legend class="story-header">Builder question</legend>` +
      `<div class="builder-question-text" id="${escapeHtml(labelId)}">` +
      `${escapeHtml(question.question)}</div><div class="builder-question-controls">` +
      `${controls}</div>${note}</fieldset>`
    );
  }
  /** @param {string} sessionId @param {string} groupId @param {boolean} busy */
  function builderQuestionFormMarkup(sessionId, groupId, busy) {
    return (
      `<form id="${escapeHtml(groupId)}" class="builder-question-submit"` +
      ` data-builder-question-form data-builder-question-session="${escapeHtml(sessionId)}">` +
      `<button type="submit" class="btn btn-primary btn-sm"${busy ? ' disabled' : ''}>` +
      `Submit answers</button></form>`
    );
  }
  /** @param {string | undefined} sessionId @param {any} control */
  function rememberBuilderQuestionControl(sessionId, control) {
    if (!sessionId || !control || !control.dataset.builderQuestionKey) return;
    let sessionDraft = state.builderQuestionDrafts.get(sessionId);
    if (!sessionDraft) {
      sessionDraft = new Map();
      state.builderQuestionDrafts.set(sessionId, sessionDraft);
    }
    const key = control.dataset.builderQuestionKey;
    const draft = { ...(sessionDraft.get(key) || {}) };
    if (control.dataset.builderQuestionType === 'custom') draft.custom = control.value;
    else if (control.dataset.builderQuestionType === 'text') draft.text = control.value;
    else draft.selection = control.value;
    sessionDraft.set(key, draft);
    state.desktopDrafts?.changed();
  }
  /** @param {string | undefined} sessionId @param {any} control */
  function restoreBuilderQuestionControl(sessionId, control) {
    const draft = builderQuestionDraft(sessionId, control.dataset.builderQuestionKey);
    const type = control.dataset.builderQuestionType;
    const value = type === 'custom' ? draft.custom : type === 'text' ? draft.text : draft.selection;
    if (typeof value === 'string' && control.value !== value) control.value = value;
  }
  /** @param {{ question: string, answer: string }[]} answers */
  function builderQuestionAnswerMessage(answers) {
    return (
      'Here are my answers:\n\n' +
      answers.map((answer, index) => `${index + 1}. ${answer.question}\nAnswer: ${answer.answer}`).join('\n\n')
    );
  }
  /** @param {any} control */
  function selectedBuilderQuestionAnswer(control) {
    const value = String(control.value || '');
    if (!value) return '';
    const selected = Array.from(control.selectedOptions || [])[0];
    const label = String(selected?.textContent || '') || value;
    const duplicateLabels = Array.from(control.options || []).filter(
      (option) => String(option.value || '').length && String(option.textContent || '') === label,
    ).length;
    return duplicateLabels > 1 && value && value !== label ? `${label} (${value})` : label;
  }
  // Keep genuine form input linked to the saved questions in this exact Builder session.
  /** @param {any} container */
  function wireBuilderQuestionForms(container) {
    const controls = Array.from(container.querySelectorAll('[data-builder-question-control]'));
    container.querySelectorAll('[data-builder-question-form]').forEach((/** @type {any} */ form) => {
      const sessionId = form.dataset.builderQuestionSession;
      const formControls = controls.filter((control) => control.getAttribute('form') === form.id);
      formControls.forEach((control) => {
        restoreBuilderQuestionControl(sessionId, control);
        const handler = () => rememberBuilderQuestionControl(sessionId, control);
        if (control.sylviaQuestionDraftHandler) {
          control.removeEventListener('input', control.sylviaQuestionDraftHandler);
          control.removeEventListener('change', control.sylviaQuestionDraftHandler);
        }
        control.sylviaQuestionDraftHandler = handler;
        control.addEventListener('input', handler);
        control.addEventListener('change', handler);
      });
      const submitHandler = (/** @type {Event} */ event) => {
        event.preventDefault();
        const activity = selectedActivity();
        const submitButton = form.querySelector('button[type="submit"]');
        if (
          !sessionId ||
          state.activeSessionId !== sessionId ||
          state.activeSessionRole !== 'builder' ||
          !selectedActivityMatches(activity) ||
          activityIsWorking(activity) ||
          state.deletingBuilderChats.has(sessionId) ||
          !state.bridge?.submit_session_input ||
          submitButton?.disabled
        )
          return;
        const primaryControls = formControls
          .filter((control) => control.dataset.builderQuestionType !== 'custom')
          .sort(
            (left, right) => Number(left.dataset.builderQuestionOrder) - Number(right.dataset.builderQuestionOrder),
          );
        const answers = [];
        for (const control of primaryControls) {
          const custom = formControls.find(
            (candidate) =>
              candidate.dataset.builderQuestionKey === control.dataset.builderQuestionKey &&
              candidate.dataset.builderQuestionType === 'custom',
          );
          const customAnswer = String(custom?.value || '');
          const isCustom = Boolean(customAnswer.trim());
          const value = isCustom ? customAnswer : String(control.value || '');
          const answer = isCustom
            ? customAnswer
            : control.dataset.builderQuestionType === 'text'
              ? value
              : selectedBuilderQuestionAnswer(control);
          if (!answer.trim()) {
            control.focus();
            selectedStatus(activity, 'Answer each question before submitting');
            return;
          }
          answers.push({
            question: control.dataset.builderQuestionText || 'Builder question',
            answer,
            question_message_id: control.dataset.builderQuestionKey,
            value,
            custom: isCustom,
          });
        }
        if (!answers.length) return;
        // Held while the answers are sent. Answered questions are drawn again without the form; a
        // form still on screen afterwards wasn't answered and gets its controls back.
        const held = [submitButton, ...formControls].filter((control) => control && !control.disabled);
        held.forEach((control) => {
          control.disabled = true;
        });
        void Promise.resolve(
          submitInput(builderQuestionAnswerMessage(answers), {
            builderQuestionAnswers: answers.map(({ question_message_id, value, custom }) => ({
              question_message_id,
              value,
              custom,
            })),
          }),
        ).finally(() => {
          held.forEach((control) => {
            control.disabled = false;
          });
        });
      };
      if (form.sylviaQuestionSubmitHandler) {
        form.removeEventListener('submit', form.sylviaQuestionSubmitHandler);
      }
      form.sylviaQuestionSubmitHandler = submitHandler;
      form.addEventListener('submit', submitHandler);
    });
  }
  /** @param {any} content @param {string} key */
  function builderQuestionFallbackMarkup(content, key) {
    const result = content && content.result && typeof content.result === 'object' ? content.result : {};
    const complete = result.status === 'completed' || result.widget?.type === 'complete';
    const awaiting = result.status === 'awaiting_answer';
    const question =
      result.widget?.data && typeof result.widget.data.question === 'string' ? result.widget.data.question : '';
    return applicationResultMarkup(
      {
        title: 'Builder question',
        summary:
          question ||
          (complete ? 'Question step completed' : awaiting ? 'Reply in the message field' : 'Question unavailable'),
        detail: complete ? 'No further answer is requested.' : 'You can continue with an ordinary message.',
      },
      key,
    );
  }

  // ---- Public API ----
  window.SylviaSessionView = {
    builderQuestionCardMarkup,
    builderQuestionFallbackMarkup,
    builderQuestionFormMarkup,
    builderQuestionFromEvidence,
    campaignDisplayPending,
    cancelCampaignOpening,
    chronologyKeyAttribute,
    clearCampaignFrame,
    followStoryLatest,
    readStoryFrom,
    forgetDrawnMarkup,
    openCampaign,
    panelsReadAgain,
    panelsUnread,
    participantRejectionDetail,
    readableToolName,
    renderSessionModelState,
    replaceClickHandler,
    selectedCampaignOpening,
    updateCampaignOpening,
    updateChronology,
    updateLifecycleControls,
    wireBuilderQuestionForms,
  };
})();
