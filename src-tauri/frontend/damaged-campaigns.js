// @ts-check
/* Sylvia GM — the card of a campaign whose saved data is damaged, on Home (window.SylviaDamagedCampaigns). */
(() => {
  'use strict';
  // ---- Imports ----
  const { state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError } = window.SylviaDom;
  const { refreshCampaignIndex, showHome } = window.SylviaCampaignIndex;
  const { askInApp } = window.SylviaGamePanels;
  // ---- End of imports ----

  /**
   * A campaign as the list gives it. `damage` is what its card says, and `damaged_packages` that
   * importing the packages it names puts it right.
   * @typedef {{ campaign_id: string, display_name?: string, revision?: number, availability?: string,
   *   damage?: string, damaged_packages?: boolean }} DamagedCampaign
   */

  /** Campaigns with one of these actions running, by id. @type {Set<string>} */
  const busy = new Set();
  /** What came of the last action on a card, by campaign id. @type {Map<string, string>} */
  const outcomes = new Map();

  /** @param {DamagedCampaign | null | undefined} campaign */
  function isDamaged(campaign) {
    return campaign?.availability === 'damaged';
  }
  /** @returns {DamagedCampaign[]} */
  function damagedCampaigns() {
    return state.campaigns.filter(isDamaged);
  }
  /** @param {string | undefined} campaignId */
  function findDamaged(campaignId) {
    return damagedCampaigns().find((campaign) => campaign.campaign_id === campaignId) || null;
  }

  // ---- The card ----
  /** @param {string} action @param {string} label @param {string} style @param {boolean} disabled */
  function button(action, label, style, disabled) {
    return (
      `<button class="btn btn-${style} btn-sm" type="button" data-damaged-action="${action}" ` +
      `${disabled ? 'disabled' : ''}>${escapeHtml(label)}</button>`
    );
  }
  /** @param {DamagedCampaign} campaign */
  function cardMarkup(campaign) {
    const working = busy.has(campaign.campaign_id);
    const outcome = outcomes.get(campaign.campaign_id);
    return (
      `<article class="damaged-campaign" tabindex="-1" data-damaged-campaign="${escapeHtml(campaign.campaign_id)}" ` +
      `aria-label="${escapeHtml(campaign.display_name)}">` +
      `<h2>${escapeHtml(campaign.display_name)}</h2><p>${escapeHtml(campaign.damage)}</p>` +
      '<div class="damaged-campaign-actions">' +
      (campaign.damaged_packages ? button('import', 'Import package…', 'primary', working) : '') +
      button('keep', 'Save a copy for safekeeping…', 'secondary', working) +
      button('delete', 'Delete permanently…', 'danger', working) +
      '</div><p class="damaged-campaign-note">A copy saved for safekeeping is as damaged as the campaign, ' +
      'so it can’t be imported.</p>' +
      `<p class="damaged-campaign-status" role="status" ${outcome ? '' : 'hidden'}>${escapeHtml(outcome || '')}</p>` +
      '</article>'
    );
  }
  /** @param {string | undefined} campaignId @returns {HTMLElement | null} */
  function cardElement(campaignId) {
    const cards = /** @type {NodeListOf<HTMLElement>} */ (
      $('home-damaged-list').querySelectorAll('[data-damaged-campaign]')
    );
    return [...cards].find((card) => card.dataset.damagedCampaign === campaignId) || null;
  }
  function renderDamagedCampaigns() {
    const host = $('home-damaged-list');
    const markup = damagedCampaigns().map(cardMarkup).join('');
    $('home-damaged').hidden = !markup && !$('home-damaged-status').textContent;
    if ((host.dataset.markup || '') === markup) return;
    // Replacing the cards would drop keyboard focus to the page; return it to the same control.
    const focused = /** @type {HTMLElement | null} */ (
      host.contains(document.activeElement) ? document.activeElement : null
    );
    const card = /** @type {HTMLElement | null} */ (focused?.closest('[data-damaged-campaign]') || null);
    host.dataset.markup = markup;
    host.innerHTML = markup;
    if (!card) return;
    const again = cardElement(card.dataset.damagedCampaign);
    const control = /** @type {HTMLButtonElement | null} */ (
      again?.querySelector(`[data-damaged-action="${focused?.dataset.damagedAction}"]:not([disabled])`) || null
    );
    (control || again)?.focus({ preventScroll: true });
  }
  /** Go to a damaged campaign's card on Home. @param {string} campaignId */
  function showDamagedCampaign(campaignId) {
    if (state.view !== 'home') showHome();
    const card = cardElement(campaignId);
    card?.scrollIntoView({ block: 'nearest' });
    card?.focus({ preventScroll: true });
  }

  // ---- What the card's buttons do ----
  /**
   * Run one action on a campaign, its buttons off until it ends.
   * @param {DamagedCampaign} campaign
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
      renderDamagedCampaigns();
    };
    busy.add(id);
    $('home-damaged-status').textContent = '';
    tell('');
    try {
      await action(tell);
    } catch (error) {
      tell(friendlyCommandError(failed, error));
    } finally {
      busy.delete(id);
      renderDamagedCampaigns();
    }
  }
  /** @type {Record<string, (campaign: DamagedCampaign) => Promise<void>>} */
  const ACTIONS = {
    import: (campaign) =>
      act(campaign, 'The package was not imported', async (tell) => {
        const result = await state.bridge.install_package_file(`install-file-${Date.now()}`);
        if (result.status === 'cancelled') return;
        if (result.status === 'repairable') {
          tell(result.message || 'That package needs corrections before it can be imported.');
          return;
        }
        await refreshCampaignIndex();
        if (findDamaged(campaign.campaign_id)) {
          tell('That package was imported, but it isn’t the one this campaign needs.');
          return;
        }
        $('home-damaged-status').textContent = `“${campaign.display_name}” can be opened again.`;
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
          tell(`Saved ${result.file_name || 'the copy'}. It is for safekeeping and can’t be imported.`);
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
        await state.bridge.purge_campaign(
          `purge-${crypto.randomUUID()}`,
          id,
          campaign.revision,
          `permanently purge ${id}`,
        );
        $('home-damaged-status').textContent = `“${campaign.display_name}” permanently deleted.`;
        await refreshCampaignIndex();
      }),
  };
  function wireDamagedCampaigns() {
    $('home-damaged-list').addEventListener('click', (/** @type {Event} */ event) => {
      const target = /** @type {HTMLElement | null} */ (
        /** @type {HTMLElement} */ (event.target).closest('[data-damaged-action]')
      );
      const card = /** @type {HTMLElement | null} */ (target?.closest('[data-damaged-campaign]') || null);
      const campaign = findDamaged(card?.dataset.damagedCampaign);
      if (campaign) void ACTIONS[target?.dataset.damagedAction || '']?.(campaign);
    });
  }

  // ---- Public API ----
  window.SylviaDamagedCampaigns = {
    isDamaged,
    renderDamagedCampaigns,
    showDamagedCampaign,
    wireDamagedCampaigns,
  };
})();
