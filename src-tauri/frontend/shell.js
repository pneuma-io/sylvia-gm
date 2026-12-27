// @ts-check
/* Sylvia GM — the shell: navigation, the side panels and the Story split, and resizing (window.SylviaShell). */
(() => {
  'use strict';
  // ---- Imports ----
  const { state } = window.SylviaState;
  const { $ } = window.SylviaDom;
  const { campaignOpenSession, concisePackageLabel, recentCampaign, renderBuilderChatRail, showHome } =
    window.SylviaCampaignIndex;
  const { ACTION_QUEUE_PANEL_ID, gamePanels, panelLayout, savePanelLayout } = window.SylviaGamePanels;
  const { decisionPause } = window.SylviaActionQueue;
  const { openCampaign } = window.SylviaSessionView;
  const { startBuilderChat } = window.SylviaCampaignActions;
  // ---- End of imports ----

  // ---- Shell navigation and the game panels / Story split ----
  // Navigation and widths are host presentation; hiding or resizing never changes a saved session.
  const SHELL_LAYOUT_KEY = 'sylvia-gm-sidebar-visibility';
  const STORY_MINIMUM_WIDTH = 320;
  const PANELS_MINIMUM_WIDTH = 220;
  const RESIZE_HANDLE_WIDTH = 14;
  const narrowShell = () => Boolean(window.matchMedia?.('(max-width: 760px)').matches);
  /** @param {string} id */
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
  /** @param {string} mode  'story', 'balanced' or 'board' */
  function presetSidebarWidth(mode) {
    const available = playColumnsWidth() - RESIZE_HANDLE_WIDTH;
    const story =
      mode === 'story'
        ? Math.round(available * 0.58)
        : Math.max(STORY_MINIMUM_WIDTH + 20, Math.min(560, Math.round(available * 0.3)));
    return Math.max(PANELS_MINIMUM_WIDTH, available - story);
  }
  function currentViewMode() {
    if (narrowShell()) return $('session-frame').dataset.browserPane === 'chat' ? 'story' : 'board';
    if (state.sidebarCollapsed.right) return null;
    if (state.sidebarCollapsed.story) return 'board';
    return savedSidebarView().mode;
  }
  /** The view a width dragged to is nearer to, in the window as it is now. @param {number} width */
  function nearerView(width) {
    const away = (/** @type {string} */ mode) => Math.abs(width - presetSidebarWidth(mode));
    return away('story') < away('balanced') ? 'story' : 'balanced';
  }
  // The view found for a width an older version saved without one.
  /** @type {{ campaign: string | null, width: number, mode: string } | null} */
  let foundView = null;
  /**
   * The view the player last chose, and whether they dragged the divider since. Only a choice changes it: a
   * window that changes size does not. Balanced until they choose.
   * @returns {{ mode: string, dragged: boolean }}
   */
  function savedSidebarView() {
    const { sidebar_width: width, sidebar_view: view } = panelLayout();
    if (width == null) return { mode: 'balanced', dragged: false };
    if (view) return view;
    const campaign = state.activeCampaignId;
    if (!foundView || foundView.campaign !== campaign || foundView.width !== width)
      foundView = { campaign, width, mode: nearerView(Number(width)) };
    return { mode: foundView.mode, dragged: true };
  }
  /** Save the panels' width and the view it belongs to. @param {number} width @param {boolean} dragged @param {string} [mode] */
  function saveSidebar(width, dragged, mode = nearerView(width)) {
    const pixels = Math.round(width);
    const view = { mode, dragged };
    if (gamePanels().snapshot()) void gamePanels().changed({ type: 'sidebar-width', width: pixels, view });
    else savePanelLayout({ sidebar_width: pixels, sidebar_view: view });
  }
  function persistShellLayout() {
    try {
      localStorage.setItem(SHELL_LAYOUT_KEY, JSON.stringify(state.sidebarCollapsed));
    } catch {
      /* Keep the controls usable when local preferences cannot be saved. */
    }
  }
  /**
   * The header's "Ruleset · Setting" line. A Draft has no packages yet, so the open Interview's
   * saved answers name them: nothing before the Ruleset is chosen, then the chosen Ruleset and
   * Setting, or No Ruleset as the play view will say it.
   */
  /**
   * @param {{ campaign_id: string, availability?: string, ruleset_label?: string,
   *   campaign_setting_id?: string | null, campaign_setting_label?: string }} campaign
   */
  function campaignSubtitle(campaign) {
    const answers = state.constructionDraftId === campaign.campaign_id ? state.constructionAnswers || {} : null;
    const ruleset = answers?.ruleset?.value;
    if (campaign.availability === 'draft' && answers) {
      if (!ruleset) return '';
      if (ruleset.candidate_id !== null) {
        return [answers.ruleset.visible, answers.setting?.visible].filter(Boolean).join(' · ');
      }
    }
    const noRuleset = campaign.availability === 'draft' && Boolean(ruleset) && ruleset.candidate_id === null;
    // A campaign in play names its world, and one without a world says nothing here; the rules
    // configuration is setup detail, kept for drafts.
    if (campaign.availability !== 'draft') {
      const world = campaign.campaign_setting_id === null ? '' : campaign.campaign_setting_label;
      return world ? concisePackageLabel(world, 'setting') : '';
    }
    return [
      concisePackageLabel(noRuleset ? '' : campaign.ruleset_label, 'ruleset'),
      concisePackageLabel(noRuleset ? '' : campaign.campaign_setting_label, 'setting'),
    ].join(' · ');
  }
  function renderShellNavigation() {
    const frame = $('session-frame');
    const panels = hasGamePanels();
    const storyFolded = panels && state.sidebarCollapsed.story && !state.sidebarCollapsed.right && !narrowShell();
    for (const [name, active] of [
      ['has-panels', panels],
      ['story-collapsed', storyFolded],
    ]) {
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
    const campaign =
      state.view === 'session' && state.activeCampaignId
        ? state.campaigns.find(
            (/** @type {{ campaign_id: string }} */ item) => item.campaign_id === state.activeCampaignId,
          )
        : null;
    const subtitle = campaign
      ? campaignSubtitle(campaign)
      : state.view === 'session' && state.activeSessionRole === 'builder'
        ? 'Builder session'
        : '';
    if ($('session-subtitle')) {
      $('session-subtitle').textContent = subtitle;
      $('session-subtitle').hidden = !subtitle;
    }
    const current =
      state.view === 'home'
        ? 'home-btn'
        : state.activeSessionRole === 'builder'
          ? 'rail-builder-btn'
          : state.view === 'session' && state.activeCampaignId
            ? 'rail-play-btn'
            : null;
    for (const id of ['home-btn', 'rail-play-btn', 'rail-builder-btn'])
      $(id)?.setAttribute?.('aria-current', id === current ? 'page' : 'false');
  }
  function renderSidebarState() {
    const campaign = state.view === 'session' && Boolean(state.activeCampaignId);
    $('campaign-sequel-btn').hidden = !campaign || state.activeSessionRole !== 'dm';
    const names = { left: 'sessions sidebar', right: 'game panels' };
    for (const side of /** @type {const} */ (['left', 'right'])) {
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
  /**
   * @param {string} side  'left', 'right' or 'story'
   * @param {boolean} collapsed
   */
  function setSidebarCollapsed(side, collapsed) {
    if (!['left', 'right', 'story'].includes(side)) return;
    state.sidebarCollapsed[side] = collapsed === true;
    persistShellLayout();
    renderSidebarState();
    applySidebarWidth();
  }
  // Apply a named view. Narrow windows show one pane at a time through the shared browser-pane state.
  /** @param {string} mode  'story', 'balanced' or 'board' */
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
    saveSidebar(width, false, mode);
    renderShellNavigation();
  }
  /** Bring the story back beside the panels, or in front of them in a narrow window. */
  function revealStory() {
    if (currentViewMode() === 'board') selectViewMode('balanced');
  }
  // Open the most recently active campaign, or Home when there is nothing to continue.
  function playLatestCampaign() {
    if (state.view === 'session' && state.activeCampaignId && state.activeSessionRole === 'dm') return;
    const campaign = recentCampaign(
      state.campaigns.filter((/** @type {{ lifecycle?: string }} */ item) => item.lifecycle === 'active'),
    );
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
  /** @param {{ surfaces?: { id: string, data?: any }[] } | null | undefined} projection */
  function renderQueueBadge(projection) {
    const badge = $('queue-badge');
    if (!badge) return;
    const view = projection?.surfaces?.find((surface) => surface.id === ACTION_QUEUE_PANEL_ID)?.data;
    /** @type {{ session_id?: string, status?: string, steps?: { status: string }[] } | undefined} */
    const queue = view?.queue;
    const steps = queue?.session_id === state.activeSessionId ? queue?.steps || [] : [];
    const count = (/** @type {string} */ status) => steps.filter((step) => step.status === status).length;
    const queued = count('pending'),
      sending = count('executing'),
      choosing = count('awaiting_choice');
    // While Sylvia settles what the rules left to her, the player has nothing to review.
    const waiting = queued && view?.busy && decisionPause(queue);
    const review = queued && !waiting && ['failed', 'paused', 'stale'].includes(queue?.status ?? '');
    const queuedLabel = waiting
      ? 'queued · waiting for the GM'
      : review
        ? 'queued · needs review'
        : view?.running
          ? 'queued · running'
          : 'queued';
    const parts = /** @type {[number, string][]} */ (
      [
        queued ? [queued, queuedLabel] : null,
        sending ? [sending, 'sending · unconfirmed'] : null,
        choosing ? [choosing, 'awaiting choice'] : null,
      ].filter(Boolean)
    );
    badge.hidden = !parts.length;
    badge.dataset.queueState = sending ? 'sending' : choosing || review ? 'attention' : 'queued';
    badge.innerHTML = `<span>≡ ${parts
      .map(([value, label]) => `<b>${value}</b><span class="queue-badge-label"> ${label}</span>`)
      .join(' ')}</span>`;
    badge.setAttribute('aria-label', parts.map(([value, label]) => `${value} ${label}`).join(', ') + ' · show queue');
  }
  function sidebarMaximumWidth() {
    return Math.max(260, playColumnsWidth() - RESIZE_HANDLE_WIDTH - STORY_MINIMUM_WIDTH);
  }
  /** @param {number} pixels */
  function renderResizeReadout(pixels) {
    const available = playColumnsWidth() - RESIZE_HANDLE_WIDTH;
    const share = Math.round(Math.max(0, Math.min(1, (available - pixels) / available)) * 100);
    if ($('resize-readout')) $('resize-readout').textContent = `Story ${share}%`;
    $('sidebar-resize-handle').setAttribute(
      'aria-valuetext',
      `Game panels ${Math.round(pixels)} pixels · Story ${share}%`,
    );
  }
  // The game panels own an explicit width; Story takes the remainder beside the divider.
  /** @param {number} width */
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
    const { sidebar_width: saved, sidebar_view: view } = panelLayout();
    // A chosen view takes its share of the window at any size, and a dragged width stays as dragged. Until the
    // player chooses, Balanced, with a map or without: a fight's start and end change no view.
    const chosen = saved == null ? 'balanced' : view && !view.dragged ? view.mode : null;
    const width = chosen ? presetSidebarWidth(chosen) : Number(saved);
    setSidebarWidth(Number.isFinite(width) ? width : presetSidebarWidth('balanced'));
    renderShellNavigation();
  }
  // Keep the footer anchored while the message box grows upward, without touching its draft.
  function initComposerResize() {
    const handle = /** @type {HTMLElement | null} */ ($('composer-resize-handle'));
    const input = $('player-input');
    if (!handle || !input) return;
    /** @type {{ pointerId: number, y: number, height: number, userSelect: string } | null} */
    let drag = null;
    const maximum = () => {
      const column = input.closest('.chronology-col');
      const footer = input.closest('.input-composer').querySelector('.composer-footer');
      const feedback = $('session-status-text');
      const available =
        (column?.clientHeight || window.innerHeight) -
        footer.offsetHeight -
        feedback.offsetHeight -
        ($('dictation-feedback')?.offsetHeight || 0) -
        160;
      return Math.max(58, Math.min(200, available));
    };
    const resize = (/** @type {number} */ requested) => {
      const limit = maximum();
      const height = Math.round(Math.max(58, Math.min(limit, requested)));
      input.style.height = `${height}px`;
      handle.setAttribute('aria-valuemax', String(Math.floor(limit)));
      handle.setAttribute('aria-valuenow', String(height));
      handle.setAttribute('aria-valuetext', `${height} pixels high`);
    };
    /** @param {PointerEvent} [event] */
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
      drag = {
        pointerId: event.pointerId,
        y: event.clientY,
        height: input.getBoundingClientRect().height,
        userSelect: document.body.style.userSelect,
      };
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
      resize(
        event.key === 'Home' ? 58 : event.key === 'End' ? maximum() : height + (event.key === 'ArrowUp' ? 16 : -16),
      );
    });
    window.addEventListener('resize', () => resize(input.getBoundingClientRect().height));
    resize(input.getBoundingClientRect().height || 58);
  }
  // Restore shell preferences and wire the divider. Story is to the right of the game panels.
  function initSidebarResize() {
    try {
      const saved = JSON.parse(localStorage.getItem(SHELL_LAYOUT_KEY) || '{}');
      // The left rail is thin until expanded; only an explicit saved choice keeps it open.
      state.sidebarCollapsed = {
        left: saved?.left !== false,
        right: saved?.right === true,
        story: saved?.story === true,
      };
    } catch {
      state.sidebarCollapsed = { left: true, right: false, story: false };
    }
    renderSidebarState();
    /** @type {{ startX: number, startW: number } | null} */
    let dragInfo = null;
    const handle = /** @type {HTMLElement | null} */ ($('sidebar-resize-handle'));
    const sidebar = $('right-sidebar');
    if (!handle || !sidebar) return;
    applySidebarWidth();
    window.addEventListener('resize', applySidebarWidth);
    handle.addEventListener('keydown', (event) => {
      if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
      event.preventDefault();
      const width = sidebar.getBoundingClientRect().width;
      setSidebarWidth(
        event.key === 'Home'
          ? PANELS_MINIMUM_WIDTH
          : event.key === 'End'
            ? sidebarMaximumWidth()
            : width + (event.key === 'ArrowRight' ? 16 : -16),
      );
      saveSidebar(sidebar.getBoundingClientRect().width, true);
      renderShellNavigation();
    });
    document.addEventListener('mousedown', (/** @type {any} */ e) => {
      if (e.button !== 0 || e.target?.closest?.('#sidebar-resize-handle') !== handle || state.sidebarCollapsed.right)
        return;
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
      saveSidebar(sidebar.getBoundingClientRect().width, true);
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
        state.storyUnread = records.some((record) =>
          Array.from(record.addedNodes).some(
            (/** @type {any} */ node) => node.nodeType === 1 && node.classList.contains('story-card'),
          ),
        );
        if (state.storyUnread) renderShellNavigation();
      }).observe(chronology, { childList: true });
    }
  }

  // ---- Public API ----
  window.SylviaShell = {
    applySidebarWidth,
    initComposerResize,
    initSidebarResize,
    narrowShell,
    openBuilderMode,
    playLatestCampaign,
    renderSidebarState,
    revealQueuedActions,
    revealStory,
    selectViewMode,
    setSidebarCollapsed,
    toggleNarrowDrawer,
  };
})();
