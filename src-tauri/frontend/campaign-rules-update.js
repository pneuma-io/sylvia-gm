// @ts-check
/* Campaign-scoped review. The owner decides eligibility and compatibility. */
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  if (root) /** @type {any} */ (root).SylviaCampaignRulesUpdate = api;
})(typeof window !== 'undefined' ? window : globalThis, function () {
  'use strict';

  /**
   * @typedef {object} RulesCandidate
   * @property {string} candidate_id
   * @property {string} label
   * @property {string} closure_sha256
   */
  /**
   * @typedef {object} RulesOptions
   * @property {string} current_label
   * @property {RulesCandidate[]} [candidates]
   */
  /**
   * @typedef {object} RulesChange
   * @property {string} package_id
   * @property {string} from_version
   * @property {string} to_version
   * @property {string[]} changed_files
   */
  /**
   * The owner's preview of one candidate; `confirmation` hashes the rest.
   * @typedef {object} RulesPreview
   * @property {string} campaign_id
   * @property {string} campaign_name
   * @property {string} candidate_id
   * @property {number} expected_revision
   * @property {string} expected_lock_id
   * @property {string} current_label
   * @property {string} selected_label
   * @property {RulesChange[]} [changes]
   * @property {string[]} [added_panels]
   * @property {{ message: string, path: string }[]} [conflicts]
   * @property {boolean} compatible
   * @property {string} recovery
   * @property {string} confirmation
   */
  /**
   * @typedef {object} RulesUpdateMount
   * @property {HTMLElement} root
   * @property {() => any} bridge
   * @property {() => string | null} campaign  the campaign a review may act on, or null
   * @property {(campaignId: string) => Promise<void>} adopted
   * @property {HTMLElement} [line]  one line on the campaign that leads to this card
   * @property {Storage} [storage]  remembers the versions the player put the line away for
   * @property {() => void} [show]  opens the page this card is on
   */

  /** The newest version the player put the line away for, by campaign. */
  const DISMISSED_KEY = 'sylvia-rules-update-dismissed';

  /** @param {RulesUpdateMount} options */
  function mount({ root, bridge, campaign, adopted, line, storage, show }) {
    /** @type {RulesPreview | null} */
    let reviewed = null;
    /** @type {string | null} */
    let operationId = null;
    let generation = 0;
    const doc = root.ownerDocument;
    root.innerHTML =
      '<h3>Update campaign rules</h3>' +
      '<p>Choose a version of the rules, review the update, then apply it to this campaign. ' +
      'Use Stop Session before updating. Saved progress stays unchanged.</p>' +
      '<button type="button" class="btn btn-secondary" data-rules="load">Choose a version</button>' +
      '<label hidden data-rules="selection">Rules version ' +
      '<select data-rules="versions" aria-label="Rules version"></select></label>' +
      '<button type="button" class="btn btn-secondary" data-rules="preview" hidden>Review update</button>' +
      '<div data-rules="review" hidden></div>' +
      '<button type="button" class="btn btn-primary" data-rules="adopt" hidden>Apply update</button>' +
      '<button type="button" class="btn btn-secondary" data-rules="cancel" hidden>Cancel</button>' +
      '<p data-rules="status" role="status" aria-live="polite"></p>';
    /** @param {string} name */
    const el = (name) => /** @type {HTMLElement} */ (root.querySelector(`[data-rules="${name}"]`));
    /** @param {string} text */
    const status = (text) => {
      el('status').textContent = text;
    };
    // The desktop host rejects with "owner_code: message"; show only the owner's words.
    const words = (/** @type {any} */ error) =>
      String(error?.message || error || '')
        .replace(/^Error:\s*/, '')
        .replace(/^[a-z]+(?:_[a-z]+)+:\s+/, '')
        .trim();
    /**
     * @param {HTMLElement} parent
     * @param {string} tag
     * @param {string} value
     */
    const text = (parent, tag, value) => {
      const node = doc.createElement(tag);
      node.textContent = value;
      parent.append(node);
      return node;
    };
    function clear() {
      reviewed = null;
      operationId = null;
      ['review', 'adopt', 'cancel'].forEach((name) => {
        el(name).hidden = true;
      });
      el('review').replaceChildren();
    }
    function context() {
      const id = campaign();
      if (!id) throw new Error('Select an active campaign first.');
      return id;
    }
    /**
     * @param {string} id
     * @param {number} request
     */
    function current(id, request) {
      return campaign() === id && request === generation;
    }
    async function load(reading = 'Reading installed versions…') {
      const request = ++generation;
      clear();
      el('selection').hidden = true;
      el('preview').hidden = true;
      try {
        const id = context();
        status(reading);
        const result = /** @type {RulesOptions} */ (await bridge().campaign_rules_update_options(id));
        if (!current(id, request)) return;
        el('versions').replaceChildren();
        (result.candidates || []).forEach((item) => {
          const option = text(el('versions'), 'option', `${item.label} · ${item.closure_sha256.slice(0, 12)}`);
          option.value = item.candidate_id;
        });
        const available = Boolean(result.candidates?.length);
        el('selection').hidden = !available;
        el('preview').hidden = !available;
        status(
          `Current: ${result.current_label}. ` +
            (available ? 'Choose one, then press Review update.' : 'There is no other version for this campaign.'),
        );
      } catch (error) {
        if (request === generation) status(words(error));
      }
    }
    el('load').addEventListener('click', () => void load());
    el('versions').addEventListener('change', () => {
      ++generation;
      clear();
      status('Press Review update before applying this version.');
    });
    /**
     * Show what the selected version changes. `led` is a player the campaign's line brought here:
     * what to do before updating is one sentence for them, not a conflict.
     */
    async function preview(led = false) {
      const request = ++generation;
      clear();
      try {
        const id = context(),
          selected = el('versions').value;
        status('Checking the update…');
        const result = /** @type {RulesPreview} */ (await bridge().preview_campaign_rules_update(id, selected));
        if (!current(id, request) || el('versions').value !== selected) return;
        reviewed = result;
        operationId = `rules-update-${crypto.randomUUID()}`;
        const box = el('review');
        box.hidden = false;
        text(box, 'h4', `${result.campaign_name}: ${result.current_label} → ${result.selected_label}`);
        for (const change of result.changes || []) {
          text(box, 'p', `${change.package_id}: ${change.from_version} → ${change.to_version}`);
          const details = doc.createElement('details');
          box.append(details);
          text(
            details,
            'summary',
            `${change.changed_files.length} changed file${change.changed_files.length === 1 ? '' : 's'}`,
          );
          const list = doc.createElement('ul');
          details.append(list);
          change.changed_files.forEach((path) => text(list, 'li', path));
        }
        if (result.added_panels?.length) text(box, 'p', `New sidebar panels: ${result.added_panels.join(', ')}.`);
        text(box, 'p', 'Your progress, existing windows, arrangement and applicable views stay in place.');
        text(box, 'p', result.recovery);
        const first = led && result.conflicts?.some((conflict) => conflict.path === 'session');
        const conflicts = (result.conflicts || []).filter((conflict) => !first || conflict.path !== 'session');
        if (conflicts.length) {
          text(box, 'h4', 'Update blocked');
          const list = doc.createElement('ul');
          box.append(list);
          conflicts.forEach((conflict) => text(list, 'li', `${conflict.message} (${conflict.path})`));
        }
        el('adopt').hidden = !result.compatible;
        el('cancel').hidden = false;
        status(
          result.compatible
            ? 'This update fits the campaign, and saved values stay unchanged. To go ahead, press Apply update.'
            : first && !conflicts.length
              ? 'To update, press Stop Session first, then Review update.'
              : 'Nothing was changed. Resolve these conflicts, then press Review update again.',
        );
      } catch (error) {
        if (request !== generation) return;
        const working =
          led && String(/** @type {any} */ (error)?.message || error).includes('campaign_work_in_progress');
        status(working ? 'Sylvia is responding. When the reply ends, press Review update.' : words(error));
      }
    }
    el('preview').addEventListener('click', () => void preview());
    el('cancel').addEventListener('click', () => {
      ++generation;
      clear();
      status('Cancelled. Nothing was changed.');
    });
    el('adopt').addEventListener('click', async () => {
      const preview = reviewed,
        request = generation;
      if (!preview || !preview.compatible || campaign() !== preview.campaign_id) {
        clear();
        status('Campaign selection changed. Choose a version and review the update again.');
        return;
      }
      ['load', 'versions', 'preview', 'adopt', 'cancel'].forEach((name) => {
        el(name).disabled = true;
      });
      try {
        const receipt = await bridge().adopt_campaign_rules_update({
          campaign_id: preview.campaign_id,
          candidate_id: preview.candidate_id,
          activation_id: operationId,
          expected_revision: preview.expected_revision,
          expected_lock_id: preview.expected_lock_id,
          confirmation: preview.confirmation,
        });
        if (!current(preview.campaign_id, request)) return;
        clear();
        try {
          await adopted(preview.campaign_id);
          if (campaign() === preview.campaign_id)
            status(
              `Rules updated. Campaign revision ${receipt.resulting_revision}. Previous versions remain retained.`,
            );
        } catch {
          if (campaign() === preview.campaign_id)
            status('Rules updated. Reopen this campaign to refresh its display. Previous versions remain retained.');
        }
      } catch (error) {
        // Keep the exact operation identity for an acknowledgement-loss retry.
        if (current(preview.campaign_id, request))
          status(`${words(error)} Press Apply update to try again, or Review update if the campaign has changed.`);
      } finally {
        ['load', 'versions', 'preview', 'adopt', 'cancel'].forEach((name) => {
          el(name).disabled = false;
        });
      }
    });
    /** @type {Record<string, string>} */
    let dismissed = {};
    try {
      dismissed = JSON.parse(storage?.getItem(DISMISSED_KEY) || '{}') || {};
    } catch {
      // Nothing was put away.
    }
    /**
     * The update the line spoke of, on arrival.
     * @param {string} version
     */
    async function seeChanges(version) {
      await load('Checking the update…');
      const versions = /** @type {HTMLSelectElement} */ (el('versions'));
      if (el('preview').hidden) return;
      // A label joins `name version` of the Ruleset and its snapshots with " / ".
      const newest = [...versions.options].find((option) =>
        option.text.split(/ [/·] /).some((part) => part.endsWith(` ${version}`)),
      );
      if (newest) versions.value = newest.value;
      await preview(true);
      // The review made the card taller.
      root.scrollIntoView({ block: 'start' });
    }
    /**
     * Say that the campaign could take newer rules, unless the player put that away.
     * @param {string} id @param {string | null | undefined} version
     */
    function offer(id, version) {
      if (!line) return;
      // A host that can't update a campaign, such as the Combat Lab, has nothing to lead to.
      const updates = !!bridge()?.campaign_rules_update_options;
      line.hidden = !version || !updates || campaign() !== id || dismissed[id] === version;
      if (line.hidden) {
        line.replaceChildren();
        return;
      }
      if (line.dataset.version === version && line.childElementCount) return;
      line.dataset.version = version || '';
      line.replaceChildren();
      text(line, 'span', 'Newer rules are available for this campaign.');
      const open = text(line, 'button', 'See the update');
      open.className = 'btn btn-secondary btn-sm';
      open.dataset.rulesLine = 'open';
      open.addEventListener('click', () => {
        show?.();
        root.scrollIntoView({ block: 'start' });
        el('load').focus({ preventScroll: true });
        void seeChanges(version || '');
      });
      const dismiss = text(line, 'button', 'Dismiss');
      dismiss.className = 'btn btn-secondary btn-sm';
      dismiss.dataset.rulesLine = 'dismiss';
      dismiss.addEventListener('click', () => {
        line.hidden = true;
        dismissed = { ...dismissed, [id]: version || '' };
        try {
          storage?.setItem(DISMISSED_KEY, JSON.stringify(dismissed));
        } catch {
          // Put away until the app restarts.
        }
      });
    }
    return {
      offer,
      reset() {
        offer('', null);
        ++generation;
        clear();
        el('selection').hidden = true;
        el('preview').hidden = true;
        status('Choose a version for the selected campaign.');
      },
    };
  }
  return { mount };
});
