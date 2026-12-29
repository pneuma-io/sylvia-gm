// @ts-check
/* Campaign-scoped review. The owner decides eligibility and compatibility. */
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  if (root) /** @type {any} */ (root).SylviaCampaignRulesUpdate = api;
})(typeof window !== 'undefined' ? window : globalThis, function () {
  'use strict';

  /** A changed character marks all of the player's saved data as a newer version's. */
  const NEEDS_THIS_VERSION = "After this update, your saved campaigns can't be opened in Sylvia 0.4.2.";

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
   * A correction to one character, in the version that brings it; `why` says why it isn't applied.
   * @typedef {object} CharacterCorrection
   * @property {string} name
   * @property {string} version
   * @property {string} reason
   * @property {boolean} applied
   * @property {string} [why]
   */
  /**
   * Who the new rules bring up to date, and who is left as they are.
   * @typedef {object} SavedValues
   * @property {string[]} updated
   * @property {{ name: string }[]} left
   * @property {boolean} [came_with_sylvia]  the rules are the ones Sylvia ships, so no Builder can fix them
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
   * @property {CharacterCorrection[]} [corrections]
   * @property {SavedValues} [saved_values]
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
   */

  /** @param {RulesUpdateMount} options */
  function mount({ root, bridge, campaign, adopted }) {
    /** @type {RulesPreview | null} */
    let reviewed = null;
    /** @type {string | null} */
    let operationId = null;
    let generation = 0;
    const doc = root.ownerDocument;
    const { fitOpenQuestion } = window.SylviaDom;
    root.innerHTML =
      '<h3>Update campaign rules</h3>' +
      '<p>Choose an installed snapshot, review its changes, then adopt it for this campaign. ' +
      'Use Stop Session before adopting. <span data-rules="saved"></span></p>' +
      '<button type="button" class="btn btn-secondary" data-rules="load">Choose a version</button>' +
      '<label hidden data-rules="selection">Installed snapshot ' +
      '<select data-rules="versions" aria-label="Installed rules snapshot"></select></label>' +
      '<button type="button" class="btn btn-secondary" data-rules="preview" hidden>Preview changes</button>' +
      '<div data-rules="review" hidden></div>' +
      '<button type="button" class="btn btn-primary" data-rules="adopt" hidden>Adopt reviewed version</button>' +
      '<button type="button" class="btn btn-secondary" data-rules="cancel" hidden>Cancel review</button>' +
      '<p data-rules="status" role="status" aria-live="polite"></p>' +
      '<div data-rules="done" hidden></div>';
    /** @param {string} name */
    const el = (name) => /** @type {HTMLElement} */ (root.querySelector(`[data-rules="${name}"]`));
    /** @param {string} text */
    const status = (text) => {
      el('status').textContent = text;
    };
    // The desktop host rejects with "owner_code: message"; show only the owner's words.
    const words = (/** @type {any} */ error) =>
      fitOpenQuestion(
        String(error?.message || error || '')
          .replace(/^Error:\s*/, '')
          .replace(/^[a-z]+(?:_[a-z]+)+:\s+/, '')
          .trim(),
      );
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
    /** @param {RulesPreview | null} preview */
    const corrects = (preview) => Boolean(preview?.corrections?.some((item) => item.applied));
    /** @param {RulesPreview | null} preview */
    const changesValues = (preview) => corrects(preview) || Boolean(preview?.saved_values?.updated.length);
    /** @param {RulesPreview | null} preview */
    const saved = (preview) => {
      el('saved').textContent = changesValues(preview)
        ? 'Saved progress stays unchanged, apart from the changes listed.'
        : 'Saved progress stays unchanged.';
    };
    saved(null);
    /**
     * Each correction to a character, in its author's words, and who the new rules bring up to date.
     * @param {HTMLElement} box
     * @param {RulesPreview} preview
     * @param {boolean} done  the update has been taken
     */
    function listCorrections(box, preview, done) {
      const corrections = preview.corrections || [];
      const { updated = [], left = [], came_with_sylvia: shipped = false } = preview.saved_values || {};
      if (updated.length)
        text(box, 'p', `The new rules also bring these characters up to date: ${updated.join(', ')}.`);
      /** @type {[string, string[]][]} */
      const lists = [
        [
          done ? 'Corrected on your characters' : 'Will be corrected on your characters',
          corrections.filter((item) => item.applied).map((item) => `${item.name}: ${item.reason}`),
        ],
        [
          'Left as it is',
          [
            ...corrections.filter((item) => !item.applied).map((item) => `${item.name}: ${item.reason} ${item.why}`),
            ...left.map(
              ({ name }) =>
                `${name}: The new rules couldn't bring this character up to date. ${name} plays on as before. ` +
                (shipped
                  ? 'Use Report a problem.'
                  : 'Ask the Builder to fix the ruleset; taking its next version tries again.'),
            ),
          ],
        ],
      ];
      for (const [heading, items] of lists) {
        if (!items.length) continue;
        text(box, 'h4', heading);
        const list = doc.createElement('ul');
        box.append(list);
        items.forEach((item) => text(list, 'li', item));
      }
    }
    function clear() {
      reviewed = null;
      operationId = null;
      ['review', 'adopt', 'cancel', 'done'].forEach((name) => {
        el(name).hidden = true;
      });
      el('review').replaceChildren();
      el('done').replaceChildren();
      saved(null);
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
    el('load').addEventListener('click', async () => {
      const request = ++generation;
      clear();
      el('selection').hidden = true;
      el('preview').hidden = true;
      try {
        const id = context();
        status('Reading installed versions…');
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
            (available
              ? 'Select a snapshot to check against your saved campaign.'
              : 'No other eligible snapshot is installed for this Ruleset and Setting.'),
        );
      } catch (error) {
        if (request === generation) status(words(error));
      }
    });
    el('versions').addEventListener('change', () => {
      ++generation;
      clear();
      status('Preview this selection before adopting.');
    });
    el('preview').addEventListener('click', async () => {
      const request = ++generation;
      clear();
      try {
        const id = context(),
          selected = el('versions').value;
        status('Checking compatibility…');
        const result = /** @type {RulesPreview} */ (await bridge().preview_campaign_rules_update(id, selected));
        if (!current(id, request) || el('versions').value !== selected) return;
        reviewed = result;
        saved(result);
        operationId = `rules-update-${crypto.randomUUID()}`;
        const box = el('review');
        box.hidden = false;
        text(box, 'h4', `${result.campaign_name}: ${result.current_label} → ${result.selected_label}`);
        listCorrections(box, result, false);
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
        if (changesValues(result)) text(box, 'p', NEEDS_THIS_VERSION);
        if (result.conflicts?.length) {
          text(box, 'h4', 'Update blocked');
          const list = doc.createElement('ul');
          box.append(list);
          result.conflicts.forEach((conflict) =>
            text(list, 'li', `${fitOpenQuestion(conflict.message)} (${conflict.path})`),
          );
        }
        el('adopt').hidden = !result.compatible;
        el('cancel').hidden = false;
        status(
          result.compatible
            ? changesValues(result)
              ? 'This update fits the campaign. Saved values stay as they are, apart from the changes listed. To go ahead, press Adopt reviewed version.'
              : 'Compatible with unchanged saved values. Review, then choose Adopt.'
            : 'No changes applied. Resolve these conflicts before previewing again.',
        );
      } catch (error) {
        if (request === generation) status(words(error));
      }
    });
    el('cancel').addEventListener('click', () => {
      ++generation;
      clear();
      status('Review cancelled. No changes applied.');
    });
    el('adopt').addEventListener('click', async () => {
      const preview = reviewed,
        request = generation;
      if (!preview || !preview.compatible || campaign() !== preview.campaign_id) {
        clear();
        status('Campaign selection changed. Choose a version and preview again.');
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
          if (campaign() === preview.campaign_id) {
            status(
              `Rules updated. Campaign revision ${receipt.resulting_revision}. Previous versions remain retained.`,
            );
          }
        } catch {
          if (campaign() === preview.campaign_id)
            status('Rules updated. Reopen this campaign to refresh its display. Previous versions remain retained.');
        }
        if (campaign() !== preview.campaign_id) return;
        saved(preview);
        listCorrections(el('done'), preview, true);
        el('done').hidden = !el('done').childElementCount;
      } catch (error) {
        // Keep the exact operation identity for an acknowledgement-loss retry.
        if (current(preview.campaign_id, request))
          status(`${words(error)} Review again if the campaign changed; retry uses the same adoption request.`);
      } finally {
        ['load', 'versions', 'preview', 'adopt', 'cancel'].forEach((name) => {
          el(name).disabled = false;
        });
      }
    });
    return {
      reset() {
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
