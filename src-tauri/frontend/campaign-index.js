// @ts-check
/* Sylvia GM — Home, the campaign index and the Builder chat rail (window.SylviaCampaignIndex). */
(() => {
  'use strict';
  // ---- Imports ----
  const { controllers, lateBound, state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError } = window.SylviaDom;
  const {
    activityForSession,
    activityIsWorking,
    activityStatusLabel,
    ensureSessionActivity,
    selectedSessionIsWorking,
    setInlineStatus,
    setWebResearchPermission,
  } = window.SylviaSessionActivity;
  const { currentDictation } = window.SylviaDictationControls;
  const { closeSettings } = window.SylviaSettingsProviders;
  const { updateModelSwitchButtons } = window.SylviaSettingsModels;
  // Defined in scripts that load after this one: looked up when called.
  const { askInApp, gamePanels, panelIdentifierLabel, renderRulesetPanelProjection } = lateBound('SylviaGamePanels', [
    'askInApp',
    'gamePanels',
    'panelIdentifierLabel',
    'renderRulesetPanelProjection',
  ]);
  const { cancelCampaignOpening, openCampaign, updateChronology, updateLifecycleControls } = lateBound(
    'SylviaSessionView',
    ['cancelCampaignOpening', 'openCampaign', 'updateChronology', 'updateLifecycleControls'],
  );
  const { renderBuilderSession } = lateBound('SylviaSessionRender', ['renderBuilderSession']);
  /**
   * @typedef {{ session_id: string, role?: string, status?: string }} IndexSession
   * @typedef {{ campaign_id: string, display_name?: string, sessions?: IndexSession[], lifecycle?: string,
   *   availability?: string, revision?: number, session_activity_ordinal?: number, ruleset_label?: string,
   *   ruleset_id?: string, campaign_setting_label?: string, campaign_setting_id?: string }} IndexCampaign
   * @typedef {{ display_name?: string, session?: IndexSession }} BuilderChat
   * @typedef {HTMLElement & { dataset: Record<string, string> }} DataButton
   */
  const {
    forgetUnsavedConstructions,
    hideConstructionPanel,
    keepUnsavedConstruction,
    unsavedConstructions,
    updateCampaignReturnControl,
  } = lateBound('SylviaCampaignConstruction', [
    'forgetUnsavedConstructions',
    'hideConstructionPanel',
    'keepUnsavedConstruction',
    'unsavedConstructions',
    'updateCampaignReturnControl',
  ]);
  const { refreshSessionInputAdmission } = lateBound('SylviaCampaignActions', ['refreshSessionInputAdmission']);
  const {
    persistDisconnectedActivities,
    renderResponseBlocks,
    restoreSelectedSessionDraft,
    saveSelectedSessionDraft,
    stopProjectionPolling,
    stopStreamHeartbeat,
  } = lateBound('SylviaPlayLoop', [
    'persistDisconnectedActivities',
    'renderResponseBlocks',
    'restoreSelectedSessionDraft',
    'saveSelectedSessionDraft',
    'stopProjectionPolling',
    'stopStreamHeartbeat',
  ]);
  const { renderSidebarState } = lateBound('SylviaShell', ['renderSidebarState']);
  const { isDamaged, renderDamagedCampaigns } = lateBound('SylviaDamagedCampaigns', [
    'isDamaged',
    'renderDamagedCampaigns',
  ]);
  // ---- End of imports ----

  function showSessionView() {
    state.view = 'session';
    for (const id of ['session-status-text', 'construction-status', 'panel-action-status']) {
      $(id).textContent = '';
      $(id).hidden = true;
    }
    $('session-frame').classList.remove('home-active');
    $('home-view').hidden = true;
  }
  function showHome() {
    currentDictation()?.cancel('', { announce: false });
    state.displayHistory = null;
    cancelCampaignOpening();
    gamePanels().leave();
    hideConstructionPanel(false);
    saveSelectedSessionDraft();
    state.view = 'home';
    setInlineStatus('');
    state.activeCampaignId = null;
    state.activeSessionId = null;
    state.activeSessionRole = null;
    state.activeSnapshot = null;
    state.campaignOpening = null;
    state.sessionReasoning = null;
    updateModelSwitchButtons();
    // Settings' campaign actions follow the open campaign, and Home has none.
    $('export-campaign-btn').disabled = true;
    updateLifecycleControls(null, null);
    $('campaign-loading-status').hidden = true;
    $('session-frame').classList.add('home-active');
    $('home-view').hidden = false;
    renderBuilderChatRail();
    renderSidebarState();
    renderHome();
    controllers.tutorials?.maybeWelcome();
  }
  /** @param {IndexCampaign[]} campaigns */
  function recentCampaign(campaigns) {
    return (
      [...campaigns].sort(
        (left, right) =>
          Number(right.session_activity_ordinal || 0) - Number(left.session_activity_ordinal || 0) ||
          Number(right.revision || 0) - Number(left.revision || 0) ||
          String(left.display_name || '').localeCompare(String(right.display_name || '')),
      )[0] || null
    );
  }
  /** @param {string | null | undefined} label @param {string} kind */
  function concisePackageLabel(label, kind) {
    let value = String(label || '').trim();
    if (!value) return kind === 'setting' ? 'No campaign setting' : 'No rules';
    if (kind === 'setting' && value.toLowerCase() === 'no campaign setting') return value;
    if (kind === 'setting') value = value.replace(/\s+Campaign Setting$/i, '');
    value = value.replace(/\s+Alpha[-\s].*$/i, '').replace(/\s+Package$/i, '');
    return value.trim() || String(label);
  }
  /** @param {IndexCampaign | null | undefined} campaign @returns {IndexSession | null} */
  function preferredCampaignSession(campaign) {
    const listed = campaign?.sessions;
    const sessions = Array.isArray(listed) ? listed : [];
    return (
      sessions.find((session) => session.role === 'dm' && session.status === 'active') ||
      sessions.find((session) => session.role === 'builder' && session.status === 'active') ||
      sessions.find((session) => session.role === 'dm') ||
      sessions[0] ||
      null
    );
  }
  // Opening a campaign returns to its Game Master. A stopped Game Master (Stop Session, as
  // Update campaign rules asks) comes before an active Builder so Resume Session stays reachable.
  /** @param {IndexCampaign | null | undefined} campaign @returns {IndexSession | null} */
  function campaignOpenSession(campaign) {
    const listed = campaign?.sessions;
    const sessions = Array.isArray(listed) ? listed : [];
    return (
      sessions.find((session) => session.role === 'dm' && session.status === 'active') ||
      sessions.find((session) => session.role === 'dm' && session.status === 'stopped') ||
      preferredCampaignSession(campaign)
    );
  }
  // Plain session wording for Home; a non-active status stays visible.
  /** @param {IndexSession | null} session */
  function sessionSummary(session) {
    if (!session) return 'No saved session';
    const label = `${session.role === 'builder' ? 'Builder' : 'Game Master'} session`;
    return session.status === 'active' ? label : `${label} · ${session.status}`;
  }
  /**
   * Where the most recent campaign left off: its player character and the first sentence of the
   * Game Master's latest narration, read once per campaign revision and only while Home shows.
   * @typedef {{ character: string, scene: string }} HomeRecap
   * @type {Map<string, { key: string, recap: HomeRecap | null, reading: boolean }>}
   */
  const homeRecaps = new Map();
  /** @param {IndexCampaign} campaign */
  function homeRecapKey(campaign) {
    return `${campaign.revision ?? ''}:${campaign.session_activity_ordinal ?? ''}`;
  }
  /** @param {unknown} value */
  function homeClassLabel(value) {
    const text = String(panelIdentifierLabel(value));
    return text === text.toLowerCase() || text === text.toUpperCase()
      ? text.toLowerCase().replace(/(^|\s)(\p{L})/gu, (_match, space, letter) => space + letter.toUpperCase())
      : text;
  }
  /**
   * The player's character from the campaign's panels, the one the player controls first:
   * "Name · Class · Level N", or "" when the party names none.
   * @param {JsonRecord | null} projection
   */
  function homeCharacter(projection) {
    const controlled = new Set(
      (projection?.player_control?.actors || []).map((/** @type {JsonRecord} */ actor) => actor.id),
    );
    const surfaces = Array.isArray(projection?.surfaces) ? projection.surfaces : [];
    const players = surfaces.flatMap((/** @type {JsonRecord} */ surface) =>
      (Array.isArray(surface.data?.participants) ? surface.data.participants : [])
        .filter((/** @type {JsonRecord} */ member) => (member.data?.party_role || member.kind) === 'player_character')
        .map((/** @type {JsonRecord} */ member) => ({ member, entity: surface.data?.entities?.[member.id] || {} })),
    );
    const chosen = players.find(({ member }) => controlled.has(member.id)) || players[0];
    if (!chosen) return '';
    const details = chosen.member.data || {};
    const name = String(details.name || chosen.entity.name || '').trim();
    if (!name) return '';
    const classId = details.class_id || details.class || chosen.entity.class_id;
    const level = details.level ?? chosen.entity.level;
    return [name, classId ? homeClassLabel(classId) : '', Number.isFinite(level) ? `Level ${level}` : '']
      .filter(Boolean)
      .join(' · ');
  }
  /**
   * The opening sentence of narration as the story renders it, shortened to a few words.
   * @param {string} text
   */
  function homeSceneSentence(text) {
    const match = /^.*?[.!?…]["'”’)\]]*(?=\s|$)/u.exec(text);
    const sentence = (match ? match[0] : text).trim();
    if (sentence.length <= 140) return sentence;
    const cut = sentence.slice(0, 140);
    return `${cut.slice(0, Math.max(cut.lastIndexOf(' '), 80)).replace(/[\s,;:—–-]+$/u, '')}…`;
  }
  /**
   * The newest Game Master narration the player has seen, rendered by the story's own blocks so
   * the words (and any speaker label) are the ones the story showed; dialogue and OOC are skipped.
   * @param {string} campaignId
   * @param {string} sessionId
   */
  async function readLatestScene(campaignId, sessionId) {
    const page = await state.bridge.session_history_page(sessionId);
    const sequences = (page?.messages || [])
      .map((/** @type {JsonRecord} */ message) => message.canonical_sequence)
      .filter(Number.isInteger);
    if (!sequences.length) return '';
    const items = await state.bridge.player_projection_page(campaignId, Math.min(...sequences) - 1);
    const talk = (Array.isArray(items) ? items : []).filter(
      (/** @type {JsonRecord} */ item) => item.kind === 'talk' && !item.provisional && Number.isInteger(item.sequence),
    );
    const holder = document.createElement('template');
    for (const item of talk.reverse()) {
      holder.innerHTML = renderResponseBlocks(item.safe_payload?.response_blocks, item.text || '');
      const narration = [...holder.content.querySelectorAll('.story-text')].filter(
        (block) => !block.closest('.npc-dialogue, .ooc-message'),
      );
      // The first paragraph, list item or quote with words; line breaks read as spaces.
      for (const block of narration.flatMap((part) => [...part.querySelectorAll('p, li, blockquote'), part])) {
        block.querySelectorAll('br').forEach((line) => line.replaceWith(' '));
        const text = (block.textContent || '').replace(/\s+/g, ' ').trim();
        if (text) return homeSceneSentence(text);
      }
    }
    return '';
  }
  /**
   * The recap for the Continue card, reading it when the campaign has changed. A failed read
   * leaves the card as it is: the recap is a reminder, not something Continue needs.
   * @param {IndexCampaign} campaign
   * @param {IndexSession | null} session
   * @returns {HomeRecap | null}
   */
  function homeRecap(campaign, session) {
    if (campaign.availability === 'draft' || state.view !== 'home' || !state.bridge) return null;
    const key = homeRecapKey(campaign);
    const known = homeRecaps.get(campaign.campaign_id);
    if (known && (known.key === key || known.reading)) return known.recap;
    const entry = { key, recap: known?.recap || null, reading: true };
    homeRecaps.set(campaign.campaign_id, entry);
    const bridge = state.bridge;
    void (async () => {
      const [character, scene] = await Promise.all([
        (async () =>
          bridge.campaign_panels ? homeCharacter(await bridge.campaign_panels(campaign.campaign_id)) : '')().catch(
          () => '',
        ),
        (async () =>
          session?.role === 'dm' && bridge.session_history_page && bridge.player_projection_page
            ? readLatestScene(campaign.campaign_id, session.session_id)
            : '')().catch(() => ''),
      ]);
      entry.reading = false;
      if (homeRecaps.get(campaign.campaign_id) !== entry) return;
      entry.recap = character || scene ? { character, scene } : null;
      if (state.view === 'home') renderHome();
    })();
    return entry.recap;
  }
  /** @param {HomeRecap | null} recap */
  function homeRecapMarkup(recap) {
    if (!recap) return '';
    return (
      '<div class="home-recent-recap">' +
      (recap.character ? `<div class="home-recent-character">${escapeHtml(recap.character)}</div>` : '') +
      (recap.scene ? `<p class="home-recent-scene">${escapeHtml(recap.scene)}</p>` : '') +
      '</div>'
    );
  }
  const HOME_WORKING_MARKUP =
    '<span class="home-working"><span class="builder-stream-spinner" ' + 'aria-hidden="true"></span>Working…</span>';
  function wireHomeCampaignLinks() {
    if (state.campaignIndexStatus === 'error') {
      $('campaign-index-retry-btn')?.addEventListener(
        'click',
        () => {
          void refreshCampaignIndex();
        },
        { once: true },
      );
    }
    document.querySelectorAll('[data-home-campaign-id]').forEach((button) => {
      button.addEventListener('click', () => {
        void openCampaign(button.dataset.homeCampaignId, button.dataset.homeSessionId || null);
      });
    });
    document.querySelectorAll('[data-archive-campaign]').forEach((button) => {
      button.addEventListener('click', () => {
        void setCampaignArchived(/** @type {string} */ (button.dataset.archiveCampaign), true);
      });
    });
  }
  // Keep keyboard navigation on the same Home control when the live index replaces its markup.
  function renderHome() {
    const focused = document.activeElement;
    const controlClass = ['home-continue', 'campaign-shelf-item', 'campaign-archive-link'].find((name) =>
      focused?.classList?.contains(name),
    );
    const campaignId = focused?.dataset?.homeCampaignId || focused?.dataset?.archiveCampaign;
    const sessionId = focused?.dataset?.homeSessionId;
    renderHomeContents();
    if (
      !controlClass ||
      !campaignId ||
      focused.isConnected ||
      document.activeElement !== document.body ||
      state.view !== 'home'
    )
      return;
    [...$('home-view').querySelectorAll(`.${controlClass}`)]
      .find(
        (button) =>
          (button.dataset.homeCampaignId || button.dataset.archiveCampaign) === campaignId &&
          button.dataset.homeSessionId === sessionId,
      )
      ?.focus({ preventScroll: true });
  }
  function renderHomeContents() {
    renderArchivedItems();
    renderTrash();
    renderDamagedCampaigns();
    const campaigns = state.campaigns.filter(
      // A damaged campaign has its own card above.
      (/** @type {IndexCampaign} */ campaign) => campaign.lifecycle === 'active' && !isDamaged(campaign),
    );
    const count = campaigns.length;
    $('home-campaign-count').textContent = `${count} ongoing campaign${count === 1 ? '' : 's'}`;

    // The index can still be loading or have failed; campaigns already shown stay listed, and an empty
    // list then does not mean no campaigns.
    const indexNote =
      state.campaignIndexStatus === 'error'
        ? '<p class="settings-note settings-note-warn" role="status"><strong>Campaign list could not be loaded.</strong> ' +
          'Sylvia couldn’t load your campaign list just now and will try again shortly. ' +
          '<button class="btn btn-secondary btn-sm" type="button" id="campaign-index-retry-btn">Retry</button></p>'
        : state.campaignIndexStatus === 'loading'
          ? '<p class="settings-note" role="status">Loading campaigns…</p>'
          : '';

    const recent = recentCampaign(campaigns);
    // With nothing to continue, the campaign list below explains the empty or loading state.
    $('home-recent').hidden = !recent;
    if (!recent) {
      $('home-recent').innerHTML =
        '<h2 class="visually-hidden" id="home-recent-title">Most recently updated campaign</h2>';
    } else {
      const session = campaignOpenSession(recent);
      const isDraft = recent.availability === 'draft';
      const ruleset = isDraft ? 'Campaign Draft' : concisePackageLabel(recent.ruleset_label, 'ruleset');
      const setting = isDraft ? 'Under construction' : concisePackageLabel(recent.campaign_setting_label, 'setting');
      const streaming = Boolean(session && activityIsWorking(activityForSession(session.session_id)));
      $('home-recent').innerHTML =
        '<div class="home-recent-copy"><div class="home-recent-kicker">Continue where you left off</div>' +
        `<h2 id="home-recent-title">${escapeHtml(recent.display_name)}</h2>` +
        `<div class="home-recent-path">${escapeHtml(ruleset)}` +
        '<span aria-hidden="true">·</span>' +
        `${escapeHtml(setting)}</div>` +
        homeRecapMarkup(homeRecap(recent, session)) +
        '<div class="home-recent-meta">' +
        `<span${session ? '' : ' class="home-missing-session"'}>${escapeHtml(sessionSummary(session))}</span>` +
        `${streaming ? HOME_WORKING_MARKUP : ''}` +
        '</div>' +
        `${session ? '' : '<p class="settings-note settings-note-warn">This campaign has no saved session to continue.</p>'}` +
        '</div>' +
        `<button class="btn btn-primary home-continue" type="button" ` +
        `data-home-campaign-id="${escapeHtml(recent.campaign_id)}" ` +
        `data-home-session-id="${escapeHtml(session && session.session_id)}" ` +
        `${session ? '' : 'disabled'}><svg viewBox="0 0 24 24" aria-hidden="true">` +
        '<path d="M7 4.5v15l12-7.5z"/></svg>Continue</button>';
    }

    if (!campaigns.length) {
      $('campaign-shelves').innerHTML =
        indexNote +
        (!indexNote
          ? '<div class="home-empty-copy home-empty-card">No ongoing campaigns yet. ' +
            'Start a New Campaign, or choose a Ready campaign to play with a premade party.</div>'
          : '');
      wireHomeCampaignLinks();
      return;
    }

    const rulesets = new Map();
    campaigns.forEach((/** @type {IndexCampaign} */ campaign) => {
      const isDraft = campaign.availability === 'draft';
      const rulesetLabel = isDraft ? 'Campaign Drafts' : concisePackageLabel(campaign.ruleset_label, 'ruleset');
      const settingLabel = isDraft
        ? 'Under construction'
        : concisePackageLabel(campaign.campaign_setting_label, 'setting');
      const rulesetKey = `${campaign.ruleset_id || 'none'}:${rulesetLabel}`;
      const settingKey = `${campaign.campaign_setting_id || 'none'}:${settingLabel}`;
      if (!rulesets.has(rulesetKey)) {
        rulesets.set(rulesetKey, { label: rulesetLabel, settings: new Map() });
      }
      const ruleset = rulesets.get(rulesetKey);
      if (!ruleset.settings.has(settingKey)) {
        ruleset.settings.set(settingKey, { label: settingLabel, campaigns: [] });
      }
      ruleset.settings.get(settingKey).campaigns.push(campaign);
    });

    $('campaign-shelves').innerHTML =
      indexNote +
      [...rulesets.values()]
        .map((ruleset) => {
          const rulesetCount = [...ruleset.settings.values()].reduce(
            (total, setting) => total + setting.campaigns.length,
            0,
          );
          const settings = [...ruleset.settings.values()]
            .map((setting) => {
              const tiles = setting.campaigns
                .sort((/** @type {IndexCampaign} */ left, /** @type {IndexCampaign} */ right) =>
                  String(left.display_name).localeCompare(String(right.display_name)),
                )
                .map((/** @type {IndexCampaign} */ campaign) => {
                  const session = campaignOpenSession(campaign);
                  const streaming = Boolean(session && activityIsWorking(activityForSession(session.session_id)));
                  return (
                    `<div class="campaign-shelf-entry"><button class="campaign-shelf-item" type="button" ` +
                    `data-home-campaign-id="${escapeHtml(campaign.campaign_id)}" ` +
                    `data-home-session-id="${escapeHtml(session && session.session_id)}" ` +
                    `title="${escapeHtml(campaign.display_name)}">` +
                    `<span class="campaign-shelf-name">${escapeHtml(campaign.display_name)}</span>` +
                    `<span class="campaign-shelf-meta${session ? '' : ' home-missing-session'}">` +
                    `${escapeHtml(sessionSummary(session))}</span>` +
                    `${streaming ? HOME_WORKING_MARKUP : ''}` +
                    '</button>' +
                    `<button class="archive-link campaign-archive-link" type="button" ` +
                    `data-archive-campaign="${escapeHtml(campaign.campaign_id)}" ` +
                    `aria-label="Archive campaign ${escapeHtml(campaign.display_name)}" ` +
                    `${state.archivingItems.has(campaign.campaign_id) ? 'disabled' : ''}>Archive</button></div>`
                  );
                })
                .join('');
              return (
                `<section class="setting-shelf"><h4>${escapeHtml(setting.label)}</h4>` +
                `<div class="campaign-shelf-items">${tiles}</div></section>`
              );
            })
            .join('');
          return (
            '<section class="ruleset-shelf">' +
            `<div class="ruleset-shelf-heading"><h3>${escapeHtml(ruleset.label)}</h3>` +
            `<span>${rulesetCount} campaign${rulesetCount === 1 ? '' : 's'}</span></div>` +
            settings +
            '</section>'
          );
        })
        .join('');
    wireHomeCampaignLinks();
  }
  // ---- Campaign index and Builder chat navigation ----
  async function refreshBuilderChats() {
    if (!state.bridge || !state.bridge.builder_chat_index) return;
    try {
      state.builderChats = (await state.bridge.builder_chat_index()) || [];
      // Publication can rename a saved chat while it remains open.
      if (!state.activeCampaignId && state.activeSessionRole === 'builder') {
        const selected = state.builderChats.find(
          (/** @type {BuilderChat} */ chat) => chat.session?.session_id === state.activeSessionId,
        );
        if (selected) $('session-title').textContent = selected.display_name || 'Builder Chat';
      }
    } catch {
      state.builderChats = [];
    }
    renderBuilderChatRail();
    renderArchivedItems();
  }
  async function refreshNavigationIndexes() {
    // A large local index can take longer than the timer interval. Keep at most one
    // paired refresh in flight so periodic reads never form an unbounded owner queue.
    if (state.navigationRefreshBusy) return;
    state.navigationRefreshBusy = true;
    try {
      await refreshCampaignIndex();
      await refreshBuilderChats();
    } finally {
      state.navigationRefreshBusy = false;
    }
  }
  function renderBuilderChatRail() {
    const rail = $('builder-chat-rail');
    const chats = [
      ...state.builderChats
        .filter((/** @type {BuilderChat} */ chat) => chat.session?.status !== 'stopped')
        .map((/** @type {BuilderChat} */ chat) => ({
          campaignId: null,
          displayName: chat.display_name || 'New chat',
          session: chat.session || {},
          context: 'Independent Builder',
        })),
      ...state.campaigns
        .filter((/** @type {IndexCampaign} */ campaign) => campaign.lifecycle === 'active')
        .flatMap((/** @type {IndexCampaign} */ campaign) =>
          (Array.isArray(campaign.sessions) ? campaign.sessions : [])
            .filter((/** @type {IndexSession} */ session) => session.role === 'builder' && session.status !== 'stopped')
            .map((/** @type {IndexSession} */ session) => ({
              campaignId: campaign.campaign_id,
              displayName: campaign.display_name,
              session,
              context: campaign.availability === 'draft' ? 'Campaign Interview' : 'Campaign Builder',
            })),
        ),
    ];
    if (!chats.length) {
      rail.dataset.markup = '';
      rail.innerHTML = '<div class="builder-chat-empty">No Builder sessions yet.</div>';
      return;
    }
    const markup = chats
      .map((chat) => {
        const session = chat.session;
        const active = session.session_id === state.activeSessionId ? ' active' : '';
        const streaming = activityIsWorking(activityForSession(session.session_id));
        const activityLabel = activityStatusLabel(session.session_id, session.status || 'active');
        const description = `${chat.displayName} · ${activityLabel} · ${chat.context}`;
        return (
          `<div class="builder-chat-row"><button type="button" class="builder-chat-item${active}" ` +
          `title="${escapeHtml(description)}" aria-label="${escapeHtml(description)}" ` +
          `aria-current="${active ? 'true' : 'false'}" ` +
          `data-builder-session-id="${escapeHtml(session.session_id || '')}" ` +
          `data-builder-campaign-id="${escapeHtml(chat.campaignId)}">` +
          `<div class="builder-chat-title">${streaming ? '<span class="builder-stream-spinner" aria-hidden="true"></span>' : ''}` +
          `<span class="builder-chat-name">${escapeHtml(chat.displayName)}</span></div></button>` +
          (chat.campaignId
            ? ''
            : `<details class="builder-chat-controls"><summary aria-label="Actions for ${escapeHtml(chat.displayName)}">···</summary><div>` +
              `<button type="button" data-archive-builder="${escapeHtml(session.session_id)}" ` +
              `${state.archivingItems.has(session.session_id) ? 'disabled' : ''}>Archive</button>` +
              `<button type="button" class="builder-chat-rename" ` +
              `data-rename-builder="${escapeHtml(session.session_id)}" ` +
              `aria-label="Rename ${escapeHtml(chat.displayName)}">Rename</button>` +
              `<button type="button" class="builder-chat-delete" ` +
              `data-delete-builder="${escapeHtml(session.session_id)}" ` +
              `aria-label="Delete ${escapeHtml(chat.displayName)}" ` +
              `${streaming || state.deletingBuilderChats.has(session.session_id) ? 'disabled' : ''}>` +
              `Delete</button></div></details>`) +
          '</div>'
        );
      })
      .join('');
    if (rail.dataset.markup === markup) return;
    // Replacing the rows would drop keyboard focus to the page; return it to the same session's control.
    const focused = document.activeElement && rail.contains(document.activeElement) ? document.activeElement : null;
    const focusedId = focused?.closest('.builder-chat-row')?.querySelector('[data-builder-session-id]')
      ?.dataset.builderSessionId;
    const focusedSummary = focused?.tagName === 'SUMMARY';
    rail.dataset.markup = markup;
    rail.innerHTML = markup;
    if (focusedId) {
      const row = [...rail.querySelectorAll('[data-builder-session-id]')]
        .find((button) => button.dataset.builderSessionId === focusedId)
        ?.closest('.builder-chat-row');
      (focusedSummary ? row?.querySelector('summary') : row?.querySelector('[data-builder-session-id]'))?.focus({
        preventScroll: true,
      });
    }
    rail.querySelectorAll('[data-builder-session-id]').forEach((/** @type {DataButton} */ button) => {
      button.addEventListener('click', () => {
        if (button.dataset.builderCampaignId) {
          void openCampaign(button.dataset.builderCampaignId, button.dataset.builderSessionId);
        } else {
          void openBuilderChat(button.dataset.builderSessionId);
        }
      });
    });
    rail.querySelectorAll('[data-rename-builder]').forEach((/** @type {DataButton} */ button) => {
      button.addEventListener('click', () => {
        void renameBuilderChat(button.dataset.renameBuilder);
      });
    });
    rail.querySelectorAll('[data-delete-builder]').forEach((/** @type {DataButton} */ button) => {
      button.addEventListener('click', () => {
        void deleteBuilderChat(button.dataset.deleteBuilder);
      });
    });
    rail.querySelectorAll('[data-archive-builder]').forEach((/** @type {DataButton} */ button) => {
      button.addEventListener('click', () => {
        void setBuilderArchived(button.dataset.archiveBuilder, true);
      });
    });
  }
  /** @param {string} id @param {string} message */
  function archiveStatus(id, message) {
    $(id).textContent = message;
    $(id).hidden = !message;
  }
  // Stopped independent chats use the existing durable inactive lifecycle; stopping generation
  // alone leaves the saved session active. Campaign-owned sessions follow their campaign instead.
  function renderArchivedItems() {
    const chats = state.builderChats.filter((/** @type {BuilderChat} */ chat) => chat.session?.status === 'stopped');
    const campaigns = state.campaigns.filter(
      (/** @type {IndexCampaign} */ campaign) => campaign.lifecycle === 'archived',
    );
    $('archived-items-count').textContent = `(${chats.length + campaigns.length})`;
    const markup =
      [
        ...chats.map((/** @type {BuilderChat} */ chat) => ({
          id: /** @type {IndexSession} */ (chat.session).session_id,
          name: chat.display_name,
          type: 'Builder chat',
          action: 'builder',
        })),
        ...campaigns.map((/** @type {IndexCampaign} */ campaign) => ({
          id: campaign.campaign_id,
          name: campaign.display_name,
          type:
            campaign.availability === 'draft'
              ? 'Campaign draft · includes Interview'
              : 'Campaign · includes saved sessions',
          action: 'campaign',
        })),
      ]
        .map(
          (item) =>
            `<div class="archived-item"><div><strong>${escapeHtml(item.name)}</strong>` +
            `<small>${escapeHtml(item.type)}</small></div><button class="btn btn-secondary btn-sm" type="button" ` +
            `aria-label="Restore ${escapeHtml(item.name)}" ` +
            `data-restore-${item.action}="${escapeHtml(item.id)}" ` +
            `${state.archivingItems.has(item.id) ? 'disabled' : ''}>Restore</button></div>`,
        )
        .join('') || '<p class="home-empty-copy">No archived items.</p>';
    const list = $('archived-items-list');
    if (list.dataset.markup === markup) return;
    list.dataset.markup = markup;
    list.innerHTML = markup;
    for (const type of ['builder', 'campaign'])
      list.querySelectorAll(`[data-restore-${type}]`).forEach((/** @type {DataButton} */ button) => {
        button.addEventListener('click', () => {
          if (type === 'builder') void setBuilderArchived(button.dataset.restoreBuilder, false);
          else void setCampaignArchived(button.dataset.restoreCampaign, false);
        });
      });
  }
  // The campaigns in the Trash, whichever campaign is open or none: nothing else leads back to them.
  function renderTrash() {
    const campaigns = state.campaigns.filter(
      (/** @type {IndexCampaign} */ campaign) => campaign.lifecycle === 'tombstoned',
    );
    $('trash-items-count').textContent = `(${campaigns.length})`;
    const markup =
      campaigns
        .map((/** @type {IndexCampaign} */ campaign) => {
          const [id, name] = [escapeHtml(campaign.campaign_id), escapeHtml(campaign.display_name)];
          const disabled = state.archivingItems.has(campaign.campaign_id) ? 'disabled' : '';
          const type = campaign.availability === 'draft' ? 'Campaign draft' : 'Campaign';
          return (
            `<div class="archived-item"><div><strong>${name}</strong><small>${type}</small></div>` +
            '<div class="archived-item-actions">' +
            `<button class="btn btn-secondary btn-sm" type="button" aria-label="Restore ${name}" ` +
            `data-restore-trashed="${id}" ${disabled}>Restore</button>` +
            `<button class="btn btn-danger btn-sm" type="button" aria-label="Delete ${name} permanently" ` +
            `data-delete-trashed="${id}" ${disabled}>Delete permanently</button></div></div>`
          );
        })
        .join('') || '<p class="home-empty-copy">The Trash is empty.</p>';
    const list = $('trash-items-list');
    if (list.dataset.markup === markup) return;
    list.dataset.markup = markup;
    list.innerHTML = markup;
    list.querySelectorAll('[data-restore-trashed]').forEach((/** @type {DataButton} */ button) => {
      button.addEventListener('click', () => {
        void restoreTrashedCampaign(button.dataset.restoreTrashed);
      });
    });
    list.querySelectorAll('[data-delete-trashed]').forEach((/** @type {DataButton} */ button) => {
      button.addEventListener('click', () => {
        void deleteTrashedCampaign(button.dataset.deleteTrashed);
      });
    });
  }
  /**
   * Run one action on a campaign in the Trash, with its buttons off until the list is read again.
   * @param {string} campaignId
   * @param {(campaign: IndexCampaign) => Promise<string | null>} action  what to tell the player
   * @param {string} failed
   */
  async function changeTrashedCampaign(campaignId, action, failed) {
    const campaign = state.campaigns.find((/** @type {IndexCampaign} */ entry) => entry.campaign_id === campaignId);
    if (!campaign || !state.bridge || state.archivingItems.has(campaignId)) return;
    state.archivingItems.add(campaignId);
    renderHome();
    try {
      const message = await action(campaign);
      if (message) archiveStatus('archive-action-status', message);
    } catch (error) {
      archiveStatus('archive-action-status', friendlyCommandError(failed, error));
    } finally {
      state.archivingItems.delete(campaignId);
      renderHome();
    }
  }
  /** @param {string} campaignId */
  function restoreTrashedCampaign(campaignId) {
    return changeTrashedCampaign(
      campaignId,
      async (campaign) => {
        await state.bridge.restore_trashed_campaign(`restore-${crypto.randomUUID()}`, campaignId, campaign.revision);
        await refreshCampaignIndex();
        const restored = state.campaigns.find((/** @type {IndexCampaign} */ entry) => entry.campaign_id === campaignId);
        const place = restored?.lifecycle === 'archived' ? ' It is back under Archived.' : '';
        return `“${campaign.display_name}” restored.${place}`;
      },
      'Restore failed. The campaign is still in the Trash',
    );
  }
  /** @param {string} campaignId */
  function deleteTrashedCampaign(campaignId) {
    return changeTrashedCampaign(
      campaignId,
      async (campaign) => {
        const confirmation = await askInApp({
          title: 'Delete permanently',
          message:
            `Permanently delete “${campaign.display_name}” and all its saved play? ` +
            'This cannot be undone. Type DELETE to continue.',
          field: { match: 'DELETE' },
          confirmLabel: 'Delete permanently',
          danger: true,
        });
        if (confirmation !== 'DELETE') return null;
        archiveStatus('archive-action-status', `Deleting “${campaign.display_name}”…`);
        await state.bridge.purge_campaign(
          `purge-${crypto.randomUUID()}`,
          campaignId,
          campaign.revision,
          `permanently purge ${campaignId}`,
        );
        await refreshCampaignIndex();
        return `“${campaign.display_name}” permanently deleted.`;
      },
      'Delete failed. The campaign is still in the Trash',
    );
  }
  /** @param {string} sessionId @param {boolean} archived */
  async function setBuilderArchived(sessionId, archived) {
    const chat = state.builderChats.find((/** @type {BuilderChat} */ entry) => entry.session?.session_id === sessionId);
    const method = archived ? 'archive_builder_chat' : 'restore_builder_chat';
    const statusId = archived ? 'builder-archive-status' : 'archive-action-status';
    if (!chat || !state.bridge?.[method] || state.archivingItems.has(sessionId)) return;
    if (activityIsWorking(activityForSession(sessionId)) || state.deletingBuilderChats.has(sessionId)) {
      archiveStatus(statusId, 'Finish or stop this Builder’s work before archiving it.');
      return;
    }
    state.archivingItems.add(sessionId);
    renderBuilderChatRail();
    renderArchivedItems();
    refreshSessionInputAdmission();
    try {
      const saved = await state.bridge[method](sessionId);
      state.builderChats = state.builderChats.map((/** @type {BuilderChat} */ entry) =>
        entry.session?.session_id === sessionId ? saved : entry,
      );
      if (archived && state.activeSessionId === sessionId) showHome();
      archiveStatus(statusId, `“${chat.display_name}” ${archived ? 'archived' : 'restored'}.`);
    } catch {
      archiveStatus(
        statusId,
        `${archived ? 'Archive' : 'Restore'} failed. Finish or stop any work in this chat, then try again. Your saved chat is kept.`,
      );
    } finally {
      state.archivingItems.delete(sessionId);
      renderBuilderChatRail();
      renderArchivedItems();
      refreshSessionInputAdmission();
    }
  }
  // New Campaign's two ways out: keep the draft, or archive it, which the Archived list can undo.
  async function keepConstructionDraft() {
    if (!keepUnsavedConstruction()) {
      setInlineStatus(
        'What you typed on this page couldn’t be kept, so the page is still open. Press Continue to save it.',
        'construction',
      );
      return;
    }
    showHome();
    // The draft's name may have been given since the list was last read.
    await refreshCampaignIndex();
  }
  async function discardConstructionDraft() {
    const campaignId = state.activeCampaignId;
    if (!campaignId || state.archivingItems.has(campaignId)) return;
    const buttons = [$('discard-construction-btn'), $('cancel-construction-btn')];
    buttons.forEach((button) => (button.disabled = true));
    try {
      // Each finished step moved the draft on, so the list is read again before the draft is archived.
      await refreshCampaignIndex();
      await setCampaignArchived(campaignId, true);
      if (state.activeCampaignId === campaignId) {
        // Said here, where the player is, and not again on Home later.
        archiveStatus('archive-action-status', '');
        setInlineStatus(
          'The draft wasn’t discarded and is still saved. If Builder is working on it, wait or stop it, ' +
            'then press Discard draft again.',
          'construction',
        );
      }
    } finally {
      buttons.forEach((button) => (button.disabled = false));
    }
  }
  /** @param {string} campaignId @param {boolean} archived */
  async function setCampaignArchived(campaignId, archived) {
    const campaign = state.campaigns.find((/** @type {IndexCampaign} */ entry) => entry.campaign_id === campaignId);
    const method = archived ? 'archive_campaign' : 'restore_archived_campaign';
    if (!campaign || !state.bridge?.[method] || state.archivingItems.has(campaignId)) return;
    if (
      archived &&
      [...state.sessionActivities.values()].some(
        (activity) => activity.campaignId === campaignId && activityIsWorking(activity),
      )
    ) {
      archiveStatus('archive-action-status', 'Finish or stop this campaign’s work before archiving it.');
      return;
    }
    state.archivingItems.add(campaignId);
    renderHome();
    try {
      const session = preferredCampaignSession(campaign);
      await state.bridge[method](
        `${archived ? 'archive' : 'restore'}-${crypto.randomUUID()}`,
        campaignId,
        campaign.revision,
        session?.session_id || null,
      );
      if (archived && state.activeCampaignId === campaignId) {
        closeSettings();
        showHome();
      }
      await refreshCampaignIndex();
      archiveStatus('archive-action-status', `“${campaign.display_name}” ${archived ? 'archived' : 'restored'}.`);
    } catch {
      archiveStatus(
        'archive-action-status',
        `${archived ? 'Archive' : 'Restore'} failed. Finish any outstanding campaign turn or Interview work, then try again. Your campaign is kept.`,
      );
    } finally {
      state.archivingItems.delete(campaignId);
      renderHome();
      renderBuilderChatRail();
    }
  }
  // Delete one explicitly confirmed independent chat; late completion keeps the selected chat intact.
  /** @param {string} sessionId */
  async function deleteBuilderChat(sessionId) {
    const chat = state.builderChats.find((/** @type {BuilderChat} */ entry) => entry.session?.session_id === sessionId);
    if (
      !chat ||
      !state.bridge?.delete_builder_chat ||
      state.deletingBuilderChats.has(sessionId) ||
      activityIsWorking(activityForSession(sessionId))
    )
      return;
    const confirmation = await askInApp({
      title: 'Delete',
      message:
        `Permanently delete “${chat.display_name}” and its unfinished files? ` +
        `Saved library content will remain. Type DELETE to continue.`,
      field: { match: 'DELETE' },
      confirmLabel: 'Delete',
      danger: true,
    });
    if (confirmation !== 'DELETE') return;
    state.deletingBuilderChats.add(sessionId);
    renderBuilderChatRail();
    refreshSessionInputAdmission();
    let deleted = false;
    try {
      await state.bridge.delete_builder_chat(sessionId, `permanently delete ${sessionId}`);
      deleted = true;
      const activity = activityForSession(sessionId);
      if (activity) {
        stopStreamHeartbeat(activity);
        stopProjectionPolling(activity);
      }
      state.sessionActivities.delete(sessionId);
      state.builderChats = state.builderChats.filter(
        (/** @type {BuilderChat} */ item) => item.session?.session_id !== sessionId,
      );
      state.sessionDrafts.delete(sessionId);
      state.builderQuestionDrafts.delete(sessionId);
      state.desktopDrafts?.changed();
      if (state.activeSessionId === sessionId) {
        state.activeSessionId = null;
        $('player-input').value = '';
        showHome();
      }
      persistDisconnectedActivities();
      await refreshCampaignIndex();
    } catch (error) {
      const message = friendlyCommandError(
        deleted ? 'Chat deleted; the display could not refresh' : 'Chat deletion failed',
        error,
      );
      if (state.activeSessionId === sessionId) setInlineStatus(message);
      else void askInApp({ message, cancelLabel: '' });
    } finally {
      state.deletingBuilderChats.delete(sessionId);
      renderBuilderChatRail();
      refreshSessionInputAdmission();
    }
  }
  /** @param {string} sessionId */
  async function renameBuilderChat(sessionId) {
    const chat = state.builderChats.find((/** @type {BuilderChat} */ entry) => entry.session?.session_id === sessionId);
    if (!chat || !state.bridge?.rename_builder_chat) return;
    const displayName = await askInApp({
      title: 'Rename',
      field: { label: 'Chat name', value: chat.display_name || '' },
      confirmLabel: 'Rename',
    });
    if (displayName == null || !displayName.trim()) return;
    try {
      const renamed = await state.bridge.rename_builder_chat(sessionId, displayName.trim());
      await refreshCampaignIndex();
      if (state.activeSessionId === sessionId) {
        $('session-title').textContent = renamed.display_name;
      }
    } catch (error) {
      if (state.activeSessionId === sessionId) {
        setInlineStatus(friendlyCommandError('Rename rejected', error));
      }
    }
  }
  /** @param {string} sessionId */
  async function openBuilderChat(sessionId) {
    state.displayHistory = null;
    const chat = state.builderChats.find(
      (/** @type {BuilderChat} */ entry) => entry.session && entry.session.session_id === sessionId,
    );
    if (!chat) return;
    if (chat.session.status === 'stopped') {
      showHome();
      $('archived-items').open = true;
      archiveStatus('archive-action-status', 'Restore this archived Builder chat to continue.');
      return;
    }
    cancelCampaignOpening();
    gamePanels().leave();
    saveSelectedSessionDraft();
    hideConstructionPanel(false);
    showSessionView();
    state.activeCampaignId = null;
    state.activeSessionId = sessionId;
    state.activeSessionRole = 'builder';
    state.campaignOpening = null;
    $('campaign-loading-status').hidden = true;
    const activity = ensureSessionActivity({
      sessionId,
      sessionRole: 'builder',
      campaignId: null,
      ownerId: sessionId,
    });
    restoreSelectedSessionDraft();
    state.activeSnapshot = null;
    state.panelProjectionKey = null;
    renderRulesetPanelProjection(null);
    renderBuilderChatRail();
    renderSidebarState();
    const isCampaignSetup = chat.display_name === 'New Campaign';
    $('session-title').textContent = chat.display_name || 'Builder Chat';
    updateChronology(
      $('chronology'),
      '<div class="empty-state" data-chronology-key="opening-builder">' +
        '<div class="empty-icon">◇</div>' +
        `<div>Opening ${escapeHtml(chat.display_name || 'Builder Chat')}…</div>` +
        '<div class="muted">Saved history is loading.</div>' +
        '</div>',
      () => {},
    );
    setInlineStatus(
      activityIsWorking(activity)
        ? 'Builder is working…'
        : activity && ['interrupted', 'stopped'].includes(activity.phase)
          ? activity.terminalLabel || 'Builder generation was interrupted'
          : isCampaignSetup
            ? 'Choose content with Builder, then Configure Campaign'
            : '',
    );
    $('export-campaign-btn').disabled = true;
    updateLifecycleControls(null, null);
    const canSubmit = refreshSessionInputAdmission();
    $('builder-input-options').hidden = false;
    updateCampaignSetupControl();
    $('attach-builder-sources-btn').disabled = !canSubmit || selectedSessionIsWorking();
    $('allow-public-web').disabled = !canSubmit || selectedSessionIsWorking();
    setWebResearchPermission(false);
    updateModelSwitchButtons();
    const loaded = await renderBuilderSession();
    if (loaded === false && state.activeSessionId === sessionId && state.activeSessionRole === 'builder') {
      updateChronology(
        $('chronology'),
        '<div class="empty-state" data-chronology-key="builder-history-error">' +
          '<div>Saved history could not be loaded.</div>' +
          '<button class="btn-ghost" data-retry-builder-history>Retry loading</button>' +
          '</div>',
        () =>
          $('chronology')
            .querySelector('[data-retry-builder-history]')
            ?.addEventListener('click', () => {
              void openBuilderChat(sessionId);
            }),
      );
    }
  }
  function updateCampaignSetupControl() {
    const chat = state.builderChats.find(
      (/** @type {BuilderChat} */ entry) => entry.session && entry.session.session_id === state.activeSessionId,
    );
    const available =
      !state.activeCampaignId && state.activeSessionRole === 'builder' && chat && chat.display_name === 'New Campaign';
    const button = $('open-campaign-setup-btn');
    button.hidden = !available;
    button.disabled = !available || selectedSessionIsWorking();
    updateCampaignReturnControl();
  }
  // Callers that need the saved list must also wait for a newer refresh that supersedes theirs.
  async function refreshCampaignIndex() {
    if (!state.bridge || !state.bridge.campaign_index) return;
    const requestId = ++state.campaignIndexRequestId;
    state.campaignIndexStatus = 'loading';
    state.campaignIndexError = null;
    renderSidebarState();
    renderHome();
    let pending = (state.campaignIndexRefresh = (async () => {
      try {
        // Kept before the list was asked for, so a draft made meanwhile is never taken for a deleted one.
        const kept = Object.keys(unsavedConstructions());
        const projection = await state.bridge.campaign_index();
        if (requestId !== state.campaignIndexRequestId) return;
        state.campaigns = Array.isArray(projection) ? projection : [];
        state.campaignIndexStatus = 'ready';
        // A draft deleted for good, or begun, has no form for its words to come back to.
        const drafts = state.campaigns.filter(
          (/** @type {IndexCampaign} */ campaign) => campaign.availability !== 'available',
        );
        const ids = drafts.map((/** @type {IndexCampaign} */ campaign) => campaign.campaign_id);
        if (Array.isArray(projection)) forgetUnsavedConstructions(kept.filter((id) => !ids.includes(id)));
      } catch (e) {
        if (requestId !== state.campaignIndexRequestId) return;
        state.campaignIndexStatus = 'error';
        state.campaignIndexError = e;
      }
      renderSidebarState();
      renderBuilderChatRail();
      renderHome();
    })());
    await pending;
    while (pending !== state.campaignIndexRefresh) {
      pending = state.campaignIndexRefresh;
      await pending;
    }
  }

  // ---- Public API ----
  window.SylviaCampaignIndex = {
    campaignOpenSession,
    concisePackageLabel,
    discardConstructionDraft,
    keepConstructionDraft,
    openBuilderChat,
    recentCampaign,
    refreshBuilderChats,
    refreshCampaignIndex,
    refreshNavigationIndexes,
    renderBuilderChatRail,
    renderHome,
    showHome,
    showSessionView,
    updateCampaignSetupControl,
  };
})();
