// @ts-check
/* Sylvia GM — a damaged campaign's card, Fix with Builder, and the versions its repairs kept (window.SylviaCampaignRepair). */
(() => {
  'use strict';
  // ---- Imports ----
  const { state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError } = window.SylviaDom;
  const { setInlineStatus } = window.SylviaSessionActivity;
  const { openSettings, closeSettings } = window.SylviaSettingsProviders;
  const { chooseChatStart, newChatModelChoice } = window.SylviaSettingsModels;
  const { openBuilderChat, refreshBuilderChats, refreshCampaignIndex, showHome } = window.SylviaCampaignIndex;
  const { askInApp } = window.SylviaGamePanels;
  const { openCampaign } = window.SylviaSessionView;
  // Defined in scripts that load after this one: looked up when called.
  const { submitInput } = window.SylviaState.lateBound('SylviaPlayLoop', ['submitInput']);
  // ---- End of imports ----

  /**
   * A campaign as the list gives it. `damage` is what its card says when its saved data is damaged,
   * and `repair` is Builder's open repair of it.
   * @typedef {{ campaign_id: string, display_name?: string, revision?: number, availability?: string,
   *   damage?: string, damaged_packages?: boolean, repair_backups?: boolean,
   *   repair?: { session_id: string | null, state: string | null, proposed: boolean } }} RepairCampaign
   * @typedef {{ backup_id: string, made_at: string, byte_count: number, state: 'ready' | 'damaged' | 'unchecked',
   *   replaced_by: { kind: 'repair', summary: string } | { kind: 'restore', restored_made_at: string },
   *   note: string | null }} RepairBackup
   */

  /** Campaigns with one of these actions running, by id. @type {Set<string>} */
  const busy = new Set();
  /** What came of the last action on a card, by campaign id. @type {Map<string, string>} */
  const outcomes = new Map();
  /** Damaged campaigns the player has already been shown. @type {Set<string> | null} */
  let known = null;

  /** @returns {RepairCampaign[]} */
  function campaigns() {
    return state.campaigns;
  }
  /** @param {string | null | undefined} campaignId */
  function findCampaign(campaignId) {
    return campaigns().find((campaign) => campaign.campaign_id === campaignId) || null;
  }
  /** @param {RepairCampaign | null | undefined} campaign */
  function isDamaged(campaign) {
    return campaign?.availability === 'damaged';
  }

  // ---- The card ----
  /** @param {string} action @param {string} label @param {string} style @param {boolean} disabled */
  function button(action, label, style, disabled) {
    return (
      `<button class="btn btn-${style} btn-sm" type="button" data-repair-action="${action}" ` +
      `${disabled ? 'disabled' : ''}>${escapeHtml(label)}</button>`
    );
  }
  /** @param {RepairCampaign} campaign */
  function cardMarkup(campaign) {
    const working = busy.has(campaign.campaign_id);
    const repair = campaign.repair;
    const lines = [];
    const buttons = [];
    if (isDamaged(campaign)) lines.push(`<p>${escapeHtml(campaign.damage)}</p>`);
    if (repair) {
      lines.push(
        '<p>Builder is repairing this campaign on a copy. ' +
          (repair.proposed ? 'A repaired version is waiting for you in the repair chat. ' : '') +
          'Nothing changes until you apply the repair, and you can play again when you apply or cancel it.</p>',
      );
      if (repair.session_id) buttons.push(button('open-chat', 'Open repair chat', 'primary', working));
      buttons.push(button('cancel', 'Cancel repair', 'secondary', working));
    } else {
      if (campaign.damaged_packages) buttons.push(button('import', 'Import package…', 'primary', working));
      buttons.push(button('fix', 'Fix with Builder', campaign.damaged_packages ? 'secondary' : 'primary', working));
      lines.push(
        '<p class="damaged-campaign-note">Builder works on a copy, and nothing changes until you apply the repair. ' +
          'It reads the whole campaign, so the repair chat may show the campaign’s secrets.</p>',
      );
    }
    if (campaign.repair_backups && !repair) buttons.push(button('backups', 'Repair backups…', 'secondary', working));
    if (isDamaged(campaign)) {
      buttons.push(button('keep', 'Save a copy for safekeeping…', 'secondary', working));
      if (!repair) buttons.push(button('delete', 'Delete permanently…', 'danger', working));
      lines.push(
        '<p class="damaged-campaign-note">A copy saved for safekeeping is as damaged as the campaign: ' +
          'it can’t be imported until Builder has repaired it.</p>',
      );
    }
    const outcome = outcomes.get(campaign.campaign_id);
    return (
      `<article class="damaged-campaign" tabindex="-1" data-repair-campaign="${escapeHtml(campaign.campaign_id)}" ` +
      `aria-label="${escapeHtml(campaign.display_name)}">` +
      `<h2>${escapeHtml(campaign.display_name)}</h2>${lines.join('')}` +
      `<div class="damaged-campaign-actions">${buttons.join('')}</div>` +
      `<p class="damaged-campaign-status" role="status" ${outcome ? '' : 'hidden'}>${escapeHtml(outcome || '')}</p>` +
      '</article>'
    );
  }
  /** @param {HTMLElement} host @param {RepairCampaign[]} shown */
  function renderCards(host, shown) {
    const markup = shown.map(cardMarkup).join('');
    if ((host.dataset.markup || '') === markup) return;
    // Replacing the cards would drop keyboard focus to the page; return it to the same control.
    const focused = document.activeElement && host.contains(document.activeElement) ? document.activeElement : null;
    const card = /** @type {HTMLElement | null} */ (focused?.closest('[data-repair-campaign]') || null);
    const action = /** @type {HTMLElement | null} */ (focused)?.dataset.repairAction;
    host.dataset.markup = markup;
    host.innerHTML = markup;
    if (!card) return;
    const again = cardElement(host, card.dataset.repairCampaign);
    const control = /** @type {HTMLButtonElement | null} */ (
      again?.querySelector(`[data-repair-action="${action}"]:not([disabled])`) || null
    );
    (control || again)?.focus({ preventScroll: true });
  }
  /** @param {HTMLElement} host @param {string | undefined} campaignId @returns {HTMLElement | null} */
  function cardElement(host, campaignId) {
    const cards = /** @type {NodeListOf<HTMLElement>} */ (host.querySelectorAll('[data-repair-campaign]'));
    return [...cards].find((card) => card.dataset.repairCampaign === campaignId) || null;
  }
  // Home lists every campaign that is damaged or being repaired; the one on screen has its card
  // above the message box, with the story as it was.
  function renderRepairCards() {
    if (window.__sylviaPanelContext) return;
    const listed = campaigns().filter((campaign) => isDamaged(campaign) || campaign.repair);
    if (!known && state.campaignIndexStatus === 'ready') known = new Set(damagedIds());
    $('home-damaged').hidden = !listed.length && !$('home-damaged-status').textContent;
    renderCards($('home-damaged-list'), listed);
    const active = state.view === 'session' ? findCampaign(state.activeCampaignId) : null;
    const shown = active && (isDamaged(active) || active.repair) ? [active] : [];
    $('session-damaged').hidden = !shown.length;
    renderRepairReview();
    renderCards($('session-damaged'), shown);
    for (const [id, wanted] of /** @type {[string, boolean][]} */ ([
      ['repair-campaign-btn', Boolean(active && !isDamaged(active) && !active.repair)],
      ['repair-backups-btn', Boolean(active?.repair_backups && !active.repair)],
    ]))
      $(id).hidden = !wanted;
  }
  function damagedIds() {
    return campaigns()
      .filter(isDamaged)
      .map((campaign) => campaign.campaign_id);
  }
  /** Go to a damaged campaign's card on Home. @param {string} campaignId */
  function showDamagedCampaign(campaignId) {
    if (state.view !== 'home') showHome();
    const card = cardElement($('home-damaged-list'), campaignId);
    card?.scrollIntoView({ block: 'nearest' });
    card?.focus({ preventScroll: true });
  }
  // The owner found damage while Sylvia ran, put the campaign to one side and carried on. One line
  // says why there was a pause and which campaign it was.
  async function campaignsPutToOneSide() {
    const before = known || new Set();
    await refreshCampaignIndex();
    const found = campaigns().filter((campaign) => isDamaged(campaign) && !before.has(campaign.campaign_id));
    known = new Set([...before, ...damagedIds()]);
    if (!found.length) return;
    const names = found.map((campaign) => `“${campaign.display_name}”`).join(' and ');
    const message =
      `Sylvia paused to check your saved campaigns. ${names} ${found.length === 1 ? 'is' : 'are'} damaged and ` +
      `${found.length === 1 ? 'was' : 'were'} put to one side. Your other campaigns are fine.`;
    $('home-damaged-status').textContent = message;
    if (state.view === 'session') setInlineStatus(message);
    renderRepairCards();
  }

  // ---- Fix with Builder ----
  /**
   * The model, effort and speed of a repair chat, whose first call starts by itself. `null` when
   * there is none to use or the player cancelled; `tell` has then said why.
   * @param {(message: string) => void} tell
   */
  async function repairChatStart(tell) {
    const selected = newChatModelChoice();
    if (!selected) {
      tell('Configure a provider before starting Builder.');
      openSettings('models');
      return null;
    }
    const start = await chooseChatStart({
      role: 'builder',
      title: 'Start repair Builder',
      action: 'Start repair',
      model: selected,
    });
    if (!start) tell('Repair not started. Nothing was sent to the model.');
    return start;
  }
  /** Open the repair's chat, and start Builder in a new one. @param {string} sessionId @param {boolean} start */
  async function openRepairChat(sessionId, start) {
    closeSettings();
    await refreshBuilderChats();
    await openBuilderChat(sessionId);
    if (start) await submitInput('', { builderStart: true, builderSessionId: sessionId });
  }
  /**
   * @param {RepairCampaign} campaign
   * @param {Record<string, unknown>} entry  where the player asked, as the owner's RepairEntry
   * @param {(message: string) => void} tell
   */
  async function startCampaignRepair(campaign, entry, tell) {
    const start = await repairChatStart(tell);
    if (!start) return;
    tell('Copying the campaign for Builder…');
    const chat = await state.bridge.start_campaign_repair({
      campaign_id: campaign.campaign_id,
      operation_id: `repair-${crypto.randomUUID()}`,
      entry,
      provider_id: start.provider_id,
      model_id: start.model_id,
      reasoning_effort: start.reasoning_effort,
      speed: start.speed,
    });
    tell('');
    await refreshCampaignIndex();
    await openRepairChat(chat.session.session_id, !chat.already_open);
  }
  /** The campaign menu's own entry, for one that opens with something wrong in it. */
  async function repairOpenCampaign() {
    const campaign = findCampaign(state.activeCampaignId);
    if (!campaign || busy.has(campaign.campaign_id)) return;
    const description = await askInApp({
      title: 'Fix with Builder',
      message:
        'Say what is wrong with this campaign. Builder looks for the cause and repairs a copy; you can’t play it ' +
        'until you apply or cancel the repair. The repair chat may show the campaign’s secrets.',
      field: { label: 'What is wrong?' },
      confirmLabel: 'Continue',
    });
    if (!description?.trim()) return;
    await act(campaign, 'The repair could not start. Your campaign is unchanged', (tell) =>
      startCampaignRepair(campaign, { kind: 'menu', description: description.trim() }, tell),
    );
  }

  /** The rules update to `snapshot` refused this campaign. @param {string} campaignId @param {string} snapshot */
  function repairRefusedUpdate(campaignId, snapshot) {
    const campaign = findCampaign(campaignId);
    if (!campaign) return;
    // What comes of it is said in the chat, which Settings covers.
    closeSettings();
    void act(campaign, 'The repair could not start. Your campaign is unchanged', (tell) =>
      startCampaignRepair(campaign, { kind: 'rules_update', snapshot }, tell),
    );
  }

  // ---- What the card's buttons do ----
  /**
   * Run one action on a campaign, its buttons off until it ends.
   * @param {RepairCampaign} campaign
   * @param {string} failed  what a refusal's message follows
   * @param {(tell: (message: string) => void) => Promise<unknown>} action
   */
  async function act(campaign, failed, action) {
    const id = campaign.campaign_id;
    if (!state.bridge || busy.has(id)) return;
    /** @param {string} message */
    const tell = (message) => {
      if (message) outcomes.set(id, message);
      else outcomes.delete(id);
      renderRepairCards();
      // A campaign with nothing wrong has no card to say it on.
      if (!isDamaged(findCampaign(id)) && !findCampaign(id)?.repair && state.view === 'session')
        setInlineStatus(message);
    };
    busy.add(id);
    tell('');
    try {
      await action(tell);
    } catch (error) {
      tell(friendlyCommandError(failed, error));
    } finally {
      busy.delete(id);
      renderRepairCards();
    }
  }
  /** @type {Record<string, (campaign: RepairCampaign) => unknown>} */
  const ACTIONS = {
    fix: (campaign) =>
      act(campaign, 'The repair could not start. Your campaign is unchanged', (tell) =>
        startCampaignRepair(campaign, { kind: 'open_failed' }, tell),
      ),
    'open-chat': (campaign) =>
      act(campaign, 'The repair chat could not open', async () => {
        if (campaign.repair?.session_id) await openRepairChat(campaign.repair.session_id, false);
      }),
    cancel: (campaign) =>
      act(campaign, 'The repair could not be cancelled', async (tell) => {
        const agreed = await askInApp({
          title: 'Cancel repair',
          message: `Builder’s work on the copy is discarded. “${campaign.display_name}” stays as it is.`,
          confirmLabel: 'Cancel repair',
          cancelLabel: 'Keep repairing',
          danger: true,
        });
        if (!agreed) return;
        const ended = await state.bridge.cancel_campaign_repair(campaign.campaign_id);
        await refreshCampaignIndex();
        await refreshBuilderChats();
        if (ended.already_applied) tell('This repair had already been applied, so the campaign is the repaired one.');
      }),
    import: (campaign) =>
      act(campaign, 'The package was not imported', async (tell) => {
        const result = await state.bridge.install_package_file(`install-file-${Date.now()}`);
        if (result.status === 'cancelled') return;
        if (result.status === 'repairable') {
          tell(result.message || 'That package needs corrections before it can be imported.');
          return;
        }
        await refreshCampaignIndex();
        if (!isDamaged(findCampaign(campaign.campaign_id))) {
          outcomes.delete(campaign.campaign_id);
          $('home-damaged-status').textContent = `“${campaign.display_name}” can be opened again.`;
        } else tell('That package was imported, but it isn’t the one this campaign needs.');
      }),
    keep: (campaign) =>
      act(campaign, 'The copy was not saved', async (tell) => {
        const nonce = crypto.randomUUID();
        const result = await state.bridge.export_campaign_file(
          `kept-${nonce}`,
          `kept-operation-${nonce}`,
          campaign.campaign_id,
          false,
        );
        if (result.status !== 'cancelled')
          tell(
            `Saved ${result.file_name || 'the copy'}. It is for safekeeping: it can’t be imported until it is repaired.`,
          );
      }),
    delete: (campaign) =>
      act(campaign, 'Delete failed. The campaign is still here', async () => {
        const confirmation = await askInApp({
          title: 'Delete permanently',
          message:
            `Permanently delete “${campaign.display_name}” and all its saved play? ` +
            'This cannot be undone. Type DELETE to continue.',
          field: { match: 'DELETE' },
          confirmLabel: 'Delete permanently',
          danger: true,
        });
        if (confirmation !== 'DELETE') return;
        const id = campaign.campaign_id;
        await state.bridge.purge_campaign(`purge-${crypto.randomUUID()}`, id, campaign.revision, `permanently purge ${id}`);
        if (state.activeCampaignId === id) showHome();
        await refreshCampaignIndex();
        $('home-damaged-status').textContent = `“${campaign.display_name}” permanently deleted.`;
      }),
    backups: (campaign) => openRepairBackups(campaign),
  };
  /** @param {Event} event */
  function pressed(event) {
    const target = /** @type {HTMLElement} */ (event.target).closest('[data-repair-action]');
    const card = target?.closest('[data-repair-campaign]');
    const campaign = findCampaign(/** @type {HTMLElement | null} */ (card)?.dataset.repairCampaign);
    if (campaign) void ACTIONS[/** @type {HTMLElement} */ (target).dataset.repairAction || '']?.(campaign);
  }

  // ---- The review in the repair chat ----
  /**
   * @typedef {{ campaign_id: string | null, open: boolean, state: string | null, proposal: null | {
   *   summary: string, changes: { what: string, details: string[] }[], notes: string[] } }} RepairReview
   */
  /** Each Builder chat's repair as last read, `null` for a chat that isn't a repair's. @type {Map<string, RepairReview | null>} */
  const reviews = new Map();
  /** Proposals the player folded away with Not yet. @type {Set<string>} */
  const folded = new Set();
  /** What came of the last press in a repair chat. @type {Map<string, string>} */
  const reviewOutcomes = new Map();
  /** Read what a Builder chat repairs, once it opens and whenever its history is drawn again. @param {string} sessionId */
  async function refreshRepairReview(sessionId) {
    // Whether a chat is a repair's never changes.
    if (state.activeCampaignId || !state.bridge?.campaign_repair_review || reviews.get(sessionId) === null) return;
    try {
      const review = await state.bridge.campaign_repair_review(sessionId);
      const last = reviews.get(sessionId);
      // A new proposal opens again.
      if (JSON.stringify(last?.proposal) !== JSON.stringify(review?.proposal)) folded.delete(sessionId);
      reviews.set(sessionId, review || null);
      reviewOutcomes.delete(sessionId);
    } catch (error) {
      reviewOutcomes.set(sessionId, friendlyCommandError('What this repair changes could not be read', error));
    }
    renderRepairReview();
  }
  /** @param {string} sessionId @param {RepairReview} review */
  function reviewMarkup(sessionId, review) {
    const campaign = findCampaign(review.campaign_id);
    const name = campaign ? ` “${escapeHtml(campaign.display_name)}”` : '';
    const working = busy.has(sessionId);
    const { proposal } = review;
    const buttons = [];
    const lines = [];
    if (review.state === 'apply_interrupted')
      lines.push('<p>Sylvia closed before this repair finished. Your campaign is unchanged until you finish it here.</p>');
    if (!proposal) {
      lines.push(
        '<p>Builder is working on a copy. When it has a version that opens, it shows you here what would change. ' +
          'Nothing changes before you agree.</p>',
      );
    } else if (folded.has(sessionId)) {
      buttons.push(button('unfold', 'Show the repaired version', 'primary', working));
    } else {
      const count = proposal.changes.length;
      const changes = proposal.changes
        .map(
          ({ what, details }) =>
            `<li><strong>${escapeHtml(what)}</strong> ${details.map((line) => escapeHtml(line)).join('; ')}</li>`,
        )
        .join('');
      lines.push(
        `<p>${escapeHtml(proposal.summary)}</p>`,
        `<details open><summary>What changes (${count})</summary><ul>${changes}</ul></details>`,
        ...proposal.notes.map((note) => `<p>${escapeHtml(note)}</p>`),
        review.campaign_id
          ? '<p class="damaged-campaign-note">The campaign as it was is kept under Repair backups.</p>'
          : '<p class="damaged-campaign-note">It is added as a campaign. Your file isn’t changed.</p>',
      );
      buttons.push(
        button('apply', review.campaign_id ? 'Repair campaign' : 'Import repaired campaign', 'primary', working),
        button('fold', 'Not yet', 'secondary', working),
      );
    }
    if (review.campaign_id) buttons.push(button('cancel-here', 'Cancel repair', 'secondary', working));
    const outcome = reviewOutcomes.get(sessionId);
    return (
      '<article class="damaged-campaign">' +
      `<h2>${proposal ? 'Repaired version of' : 'Repairing'}${name || ' the campaign file'}</h2>${lines.join('')}` +
      `<div class="damaged-campaign-actions">${buttons.join('')}</div>` +
      `<p class="damaged-campaign-status" role="status" ${outcome ? '' : 'hidden'}>${escapeHtml(outcome || '')}</p>` +
      '</article>'
    );
  }
  function renderRepairReview() {
    const host = $('repair-review');
    const sessionId = state.view === 'session' && !state.activeCampaignId ? state.activeSessionId : null;
    const review = sessionId && reviews.get(sessionId);
    host.hidden = !review?.open;
    const markup = review?.open ? reviewMarkup(sessionId, review) : '';
    if ((host.dataset.markup || '') === markup) return;
    host.dataset.markup = markup;
    host.innerHTML = markup;
  }
  /** @type {Record<string, (sessionId: string, review: RepairReview) => Promise<void>>} */
  const REVIEW_ACTIONS = {
    fold: async (sessionId) => void folded.add(sessionId),
    unfold: async (sessionId) => void folded.delete(sessionId),
    apply: async (sessionId, review) => {
      reviewOutcomes.set(sessionId, 'Checking the repaired version once more, then putting it in place…');
      renderRepairReview();
      const applied = review.campaign_id
        ? await state.bridge.apply_campaign_repair(review.campaign_id)
        : await state.bridge.apply_campaign_file_repair(sessionId);
      reviews.set(sessionId, { ...review, open: false });
      await refreshBuilderChats();
      await openAfresh(
        applied.campaign_id,
        review.campaign_id
          ? 'Repaired with Builder. The version it replaced is in the session menu, under Repair backups.'
          : 'Repaired with Builder and added to your campaigns.',
      );
    },
    'cancel-here': async (_sessionId, review) => {
      const campaign = findCampaign(review.campaign_id);
      if (!campaign) return;
      await ACTIONS.cancel(campaign);
      if (!findCampaign(campaign.campaign_id)?.repair) showDamagedCampaign(campaign.campaign_id);
    },
  };
  /** @param {Event} event */
  async function reviewPressed(event) {
    const target = /** @type {HTMLElement | null} */ (
      /** @type {HTMLElement} */ (event.target).closest('[data-repair-action]')
    );
    const sessionId = state.activeSessionId;
    const review = reviews.get(sessionId);
    const action = REVIEW_ACTIONS[target?.dataset.repairAction || ''];
    if (!review || !action || busy.has(sessionId)) return;
    busy.add(sessionId);
    reviewOutcomes.delete(sessionId);
    renderRepairReview();
    try {
      await action(sessionId, review);
    } catch (error) {
      reviewOutcomes.set(sessionId, friendlyCommandError('The repair was not applied', error));
    } finally {
      busy.delete(sessionId);
      renderRepairReview();
    }
  }

  // ---- The versions repairs kept ----
  /** @param {string} instant */
  function when(instant) {
    const date = new Date(instant);
    return Number.isNaN(date.getTime())
      ? 'an earlier time'
      : date.toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
  }
  /** @param {number} bytes */
  function fileSize(bytes) {
    return bytes < 1024 * 1024
      ? `${Math.max(1, Math.round(bytes / 1024))} KB`
      : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
  }
  /** @param {RepairBackup} backup */
  function backupMarkup(backup) {
    const made =
      backup.replaced_by.kind === 'repair'
        ? `Before the repair: ${backup.replaced_by.summary}`
        : `Before you went back to the version of ${when(backup.replaced_by.restored_made_at)}`;
    return (
      `<li class="repair-backup" data-backup="${escapeHtml(backup.backup_id)}">` +
      `<div><strong>${escapeHtml(when(backup.made_at))}</strong><p>${escapeHtml(made)}</p>` +
      `<small>${fileSize(backup.byte_count)}</small>${backup.note ? `<p class="repair-backup-note">${escapeHtml(backup.note)}</p>` : ''}</div>` +
      '<div class="repair-backup-actions">' +
      (backup.state === 'ready' ? button('restore', 'Restore', 'primary', false) : '') +
      (backup.state === 'damaged' ? button('repair-again', 'Repair this version again', 'primary', false) : '') +
      `${button('delete-backup', 'Delete…', 'danger', false)}</div></li>`
    );
  }
  /** @param {RepairCampaign} campaign */
  async function openRepairBackups(campaign) {
    const id = campaign.campaign_id;
    if (!state.bridge?.list_repair_backups) return;
    const dialog = document.createElement('dialog');
    dialog.className = 'app-dialog repair-backups-dialog';
    dialog.setAttribute('aria-labelledby', 'repair-backups-title');
    dialog.innerHTML =
      '<h2 id="repair-backups-title">Repair backups</h2>' +
      `<p>The versions of “${escapeHtml(campaign.display_name)}” that repairs replaced. ` +
      'They stay here until you delete them.</p>' +
      '<p class="repair-backups-status" role="status"></p><ul class="repair-backups-list"></ul>' +
      '<form method="dialog" class="app-dialog-actions"><button class="btn btn-secondary">Close</button></form>';
    const status = /** @type {HTMLElement} */ (dialog.querySelector('.repair-backups-status'));
    const list = /** @type {HTMLElement} */ (dialog.querySelector('.repair-backups-list'));
    /** @type {RepairBackup[]} */
    let backups = [];
    /** @param {boolean} off */
    const hold = (off) =>
      list.querySelectorAll('button').forEach((item) => {
        /** @type {HTMLButtonElement} */ (item).disabled = off;
      });
    // Each version is checked every time the list is shown, which can take a moment.
    const read = async () => {
      backups = (await state.bridge.list_repair_backups(id)).backups;
      list.innerHTML = backups.map(backupMarkup).join('');
    };
    /** @type {Record<string, (backup: RepairBackup) => Promise<void>>} */
    const actions = {
      restore: async (backup) => {
        const agreed = await askInApp({
          title: 'Restore this version',
          message:
            `“${campaign.display_name}” goes back to the version of ${when(backup.made_at)}. ` +
            'The campaign as it is now is kept in this list.',
          confirmLabel: 'Restore',
        });
        if (!agreed) return;
        status.textContent = 'Restoring…';
        await state.bridge.restore_repair_backup(id, backup.backup_id, `restore-${crypto.randomUUID()}`);
        dialog.close();
        await openAfresh(id, `Restored the version of ${when(backup.made_at)}.`);
      },
      'repair-again': async (backup) => {
        dialog.close();
        await act(campaign, 'The repair could not start. Your campaign is unchanged', (tell) =>
          startCampaignRepair(campaign, { kind: 'backup', backup_id: backup.backup_id }, tell),
        );
      },
      'delete-backup': async (backup) => {
        const agreed = await askInApp({
          title: 'Delete this version',
          message:
            `Delete the version of ${when(backup.made_at)}? This cannot be undone. ` +
            'The campaign and its other versions stay as they are.',
          confirmLabel: 'Delete',
          danger: true,
        });
        if (!agreed) return;
        await state.bridge.delete_repair_backup(id, backup.backup_id);
        await read();
        status.textContent = backups.length ? 'Version deleted.' : 'Version deleted. No other versions are kept.';
        await refreshCampaignIndex();
      },
    };
    list.addEventListener('click', async (event) => {
      const target = /** @type {HTMLElement} */ (event.target).closest('[data-repair-action]');
      const row = /** @type {HTMLElement | null} */ (target?.closest('[data-backup]') || null);
      const backup = backups.find((entry) => entry.backup_id === row?.dataset.backup);
      const action = actions[/** @type {HTMLElement | null} */ (target)?.dataset.repairAction || ''];
      if (!backup || !action) return;
      hold(true);
      try {
        await action(backup);
      } catch (error) {
        const message = friendlyCommandError('Nothing was changed', error);
        // What can be done with a version may have changed since the list was read.
        await read().catch(() => {});
        status.textContent = message;
      } finally {
        hold(false);
      }
    });
    dialog.addEventListener('close', () => dialog.remove(), { once: true });
    document.body.appendChild(dialog);
    dialog.showModal();
    status.textContent = 'Checking the saved versions…';
    try {
      await read();
      status.textContent = backups.length ? '' : 'No earlier versions are kept.';
    } catch (error) {
      status.textContent = friendlyCommandError('The versions could not be read', error);
    }
  }
  /**
   * Open a campaign whose saved version was just replaced. Its revision can be lower than the one on
   * screen, whose panels would then be kept as the newer ones, so it opens as if from Home.
   * @param {string} campaignId
   * @param {string} message
   */
  async function openAfresh(campaignId, message) {
    showHome();
    await refreshCampaignIndex();
    await openCampaign(campaignId);
    setInlineStatus(message);
  }

  // ---- A campaign file that wouldn't import ----
  /** @type {{ recovery_id: string, file_name: string } | null} */
  let refusedFile = null;
  /** Offer the repair of the file an import refused, when Builder can work on it. @param {string | null} recoveryId */
  async function offerFileRepair(recoveryId) {
    refusedFile = null;
    $('repair-campaign-file').hidden = true;
    if (!recoveryId || !state.bridge?.campaign_file_repair_offer) return;
    // Without an answer there is no offer; what the import said stands.
    refusedFile = await state.bridge.campaign_file_repair_offer(recoveryId).catch(() => null);
    $('repair-campaign-file').hidden = !refusedFile;
  }
  async function startFileRepair() {
    const file = refusedFile;
    if (!file || !state.bridge?.start_campaign_file_repair) return;
    /** @param {string} message */
    const tell = (message) => setInlineStatus(message, 'campaign-data');
    $('repair-campaign-file-btn').disabled = true;
    try {
      const start = await repairChatStart(tell);
      if (!start) return;
      const chat = await state.bridge.start_campaign_file_repair({
        recovery_id: file.recovery_id,
        operation_id: `repair-${crypto.randomUUID()}`,
        provider_id: start.provider_id,
        model_id: start.model_id,
        reasoning_effort: start.reasoning_effort,
        speed: start.speed,
      });
      await offerFileRepair(null);
      tell('');
      await openRepairChat(chat.session.session_id, true);
    } catch (error) {
      tell(friendlyCommandError('The repair could not start. Your file is unchanged', error));
    } finally {
      $('repair-campaign-file-btn').disabled = false;
    }
  }

  function wireCampaignRepair() {
    $('home-damaged-list').addEventListener('click', pressed);
    $('session-damaged').addEventListener('click', pressed);
    $('repair-review').addEventListener('click', (event) => void reviewPressed(event));
    $('repair-campaign-file-btn').addEventListener('click', () => void startFileRepair());
    $('repair-campaign-btn').addEventListener('click', () => {
      $('session-menu').open = false;
      void repairOpenCampaign();
    });
    $('repair-backups-btn').addEventListener('click', () => {
      $('session-menu').open = false;
      const campaign = findCampaign(state.activeCampaignId);
      if (campaign) void openRepairBackups(campaign);
    });
    // The browser host's bridge tells the window; the desktop host emits an event.
    window.addEventListener('campaigns-set-aside', () => void campaignsPutToOneSide());
    const listen = window.__TAURI__?.event?.listen;
    if (listen) void Promise.resolve(listen('campaigns-set-aside', () => void campaignsPutToOneSide())).catch(() => {});
  }

  // ---- Public API ----
  window.SylviaCampaignRepair = {
    isDamaged,
    offerFileRepair,
    refreshRepairReview,
    renderRepairCards,
    repairRefusedUpdate,
    showDamagedCampaign,
    wireCampaignRepair,
  };
})();
