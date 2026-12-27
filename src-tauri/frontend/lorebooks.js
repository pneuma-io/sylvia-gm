// @ts-check
/* Sylvia GM — lorebooks from another app: the player's library, and the choice for a new campaign (window.SylviaLorebooks). */
(() => {
  'use strict';
  // ---- Imports ----
  const { lateBound, state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError } = window.SylviaDom;
  // Defined in scripts that load after this one: looked up when called.
  const { askInApp } = lateBound('SylviaGamePanels', ['askInApp']);
  const { updateCampaignLorebooks } = lateBound('SylviaCampaignConstruction', ['updateCampaignLorebooks']);
  // ---- End of imports ----

  /** @typedef {{ title: string, on: boolean, always_on: boolean, text?: string, keywords?: string[] }} LoreEntry */
  /** A lorebook a Start names: one from the library, or a saved character's own.
   * @typedef {{ lorebook_id?: string, character_id?: string, content_sha256: string }} ChosenLorebook */
  /** @typedef {{ key: string, name: string, detail: string, chosen: ChosenLorebook }} OfferedLorebook */

  /** @param {number} count */
  function entryCount(count) {
    return `${count.toLocaleString('en-US')} ${count === 1 ? 'entry' : 'entries'}`;
  }
  /** "12 entries · 3 always on · 1 off". @param {number} entries @param {number} alwaysOn @param {number} off */
  function entryCounts(entries, alwaysOn, off) {
    return [
      entryCount(entries),
      alwaysOn ? `${alwaysOn.toLocaleString('en-US')} always on` : '',
      off ? `${off.toLocaleString('en-US')} off` : '',
    ]
      .filter(Boolean)
      .join(' · ');
  }
  /** @param {LoreEntry} entry */
  function entryMark(entry) {
    if (!entry.on) return 'Off';
    return entry.always_on ? 'Always on' : '';
  }
  /** @returns {JsonRecord[]} */
  function savedLorebooks() {
    return (state.campaignCreationCatalog || []).filter((/** @type {JsonRecord} */ item) => item.kind === 'lorebook');
  }

  // ---- The player's library ----
  /** @param {string} message */
  function setLibraryStatus(message) {
    $('lorebook-library-status').textContent = message;
  }
  async function refreshLorebookLibrary() {
    if (!state.bridge?.campaign_creation_catalog) return;
    state.campaignCreationCatalog = (await state.bridge.campaign_creation_catalog()) || [];
    renderLorebookLibrary();
    updateCampaignLorebooks();
  }
  function renderLorebookLibrary() {
    const books = savedLorebooks();
    $('lorebook-library').hidden = !books.length;
    $('lorebook-library-list').innerHTML = books
      .map(
        (book) =>
          `<li data-lorebook="${escapeHtml(book.id)}"><div class="lorebook-row"><div>` +
          `<strong>${escapeHtml(book.name)}</strong>` +
          `<small>${escapeHtml(entryCounts(book.entry_count, book.always_on_count, book.off_count))}</small></div>` +
          `<button type="button" class="btn btn-secondary btn-sm" data-lorebook-open aria-expanded="false">Open</button>` +
          `<button type="button" class="btn btn-secondary btn-sm" data-lorebook-delete>Delete</button></div>` +
          `<div class="lorebook-entries" hidden></div></li>`,
      )
      .join('');
  }
  /** Open or close one saved lorebook's entries. @param {HTMLElement} row @param {JsonRecord} book */
  async function toggleLorebook(row, book) {
    const list = /** @type {HTMLElement} */ (row.querySelector('.lorebook-entries'));
    const button = /** @type {HTMLElement} */ (row.querySelector('[data-lorebook-open]'));
    const show = (/** @type {boolean} */ open) => {
      list.hidden = !open;
      button.textContent = open ? 'Close' : 'Open';
      button.setAttribute('aria-expanded', String(open));
    };
    if (!list.hidden) {
      show(false);
      return;
    }
    if (!list.childElementCount) {
      try {
        const saved = await state.bridge.saved_lorebook(book.id, book.content_sha256);
        list.replaceChildren(...(saved.entries || []).map(entryDetails));
      } catch (error) {
        setLibraryStatus(friendlyCommandError('This lorebook could not be opened', error));
        return;
      }
    }
    show(true);
  }
  /** One entry, its text put in the page only once it is opened. @param {LoreEntry} entry */
  function entryDetails(entry) {
    const details = document.createElement('details');
    const summary = document.createElement('summary');
    summary.textContent = [entry.title, entryMark(entry)].filter(Boolean).join(' · ');
    details.append(summary);
    details.addEventListener(
      'toggle',
      () => {
        const text = document.createElement('p');
        text.textContent = entry.text || '';
        details.append(text);
        if (!entry.keywords?.length) return;
        const keywords = document.createElement('small');
        keywords.textContent = `Keywords: ${entry.keywords.join(', ')}`;
        details.append(keywords);
      },
      { once: true },
    );
    return details;
  }
  /** @param {JsonRecord} book */
  async function deleteLorebook(book) {
    const confirmed = await askInApp({
      title: 'Delete Lorebook',
      message: `Permanently delete “${book.name}” from your library? Campaigns that already use it keep its entries.`,
      confirmLabel: 'Delete',
      danger: true,
    });
    if (!confirmed) return;
    try {
      await state.bridge.delete_reusable_library_entry({
        kind: 'lorebook',
        artifact_id: book.id,
        expected_content_sha256: book.content_sha256,
        confirmation: `permanently delete ${book.id}`,
      });
      await refreshLorebookLibrary();
      setLibraryStatus(`Deleted ${book.name}.`);
    } catch (error) {
      setLibraryStatus(friendlyCommandError('This lorebook could not be deleted', error));
    }
  }

  // ---- The choice for a new campaign ----
  /** What the player ticked or unticked, by lorebook. A character's own is ticked until they say otherwise. */
  /** @type {Map<string, boolean>} */
  const ticks = new Map();
  /** The lorebooks on offer for the party chosen so far. @type {OfferedLorebook[]} */
  let offered = [];
  /** @param {OfferedLorebook} book */
  function isTicked(book) {
    return ticks.get(book.key) ?? Boolean(book.chosen.character_id);
  }
  /** @param {string[]} names */
  function listed(names) {
    return names.length < 2 ? names.join('') : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;
  }
  /**
   * Offer the party's own lorebooks, then the library's, first those a party member was linked to.
   * @param {JsonRecord[]} characters  the party members' saved character cards
   */
  function renderCampaignLorebooks(characters) {
    const same = (/** @type {string} */ left, /** @type {string} */ right) =>
      left.trim().toLowerCase() === right.trim().toLowerCase();
    const books = savedLorebooks();
    const usedBy = (/** @type {JsonRecord} */ book) =>
      characters
        .filter((card) => card.linked_lorebook && same(card.linked_lorebook, book.name))
        .map((card) => card.name);
    offered = [
      ...characters
        .filter((card) => card.lorebook_entry_count)
        .map((card) => ({
          key: `own:${card.id}`,
          name: `${card.name}’s lorebook`,
          detail: `${entryCount(card.lorebook_entry_count)} · Came with this character card`,
          chosen: { character_id: card.id, content_sha256: card.content_sha256 },
        })),
      ...[...books.filter((book) => usedBy(book).length), ...books.filter((book) => !usedBy(book).length)].map(
        (book) => {
          const users = usedBy(book);
          return {
            key: `book:${book.id}`,
            name: book.name,
            detail: [
              entryCounts(book.entry_count, book.always_on_count, book.off_count),
              users.length ? `${listed(users)} ${users.length === 1 ? 'uses' : 'use'} this lorebook` : '',
            ]
              .filter(Boolean)
              .join(' · '),
            chosen: { lorebook_id: book.id, content_sha256: book.content_sha256 },
          };
        },
      ),
    ];
    const missing = characters.filter(
      (card) => card.linked_lorebook && !books.some((book) => same(card.linked_lorebook, book.name)),
    );
    $('campaign-lorebooks').hidden = !offered.length && !missing.length;
    $('campaign-lorebook-choices').innerHTML = offered
      .map(
        (book) =>
          `<label class="companion-choice"><input type="checkbox" value="${escapeHtml(book.key)}"` +
          `${isTicked(book) ? ' checked' : ''}><strong>${escapeHtml(book.name)}</strong>` +
          `<small>${escapeHtml(book.detail)}</small></label>`,
      )
      .join('');
    $('campaign-lorebooks-missing').textContent = missing
      .map((card) => `${card.name} uses “${card.linked_lorebook}”. Import that lorebook to choose it here.`)
      .join(' ');
    $('campaign-lorebooks-missing').hidden = !missing.length;
  }
  /** The ticked lorebooks, as the Start and the saved party answer name them. */
  function tickedLorebooks() {
    return offered.filter(isTicked).map((book) => book.chosen);
  }
  /** The choice for the Start: none ticked is a choice too. Null when there was nothing to offer. */
  function campaignLorebooks() {
    return offered.length ? tickedLorebooks() : null;
  }
  function campaignLorebookNames() {
    return offered.filter(isTicked).map((book) => book.name);
  }
  /**
   * What the party answer keeps of the choice, and nothing when there is none to keep.
   * @returns {{ lorebooks?: ChosenLorebook[], unticked_lorebooks?: string[] }}
   */
  function campaignLorebookAnswer() {
    const chosen = tickedLorebooks();
    const unticked = offered.filter((book) => book.chosen.character_id && !isTicked(book)).map((book) => book.key);
    return {
      ...(chosen.length ? { lorebooks: chosen } : {}),
      ...(unticked.length ? { unticked_lorebooks: unticked } : {}),
    };
  }
  /** Take up a saved party answer's choice, or start with none. @param {JsonRecord} [answer] */
  function restoreCampaignLorebooks(answer = {}) {
    ticks.clear();
    for (const book of /** @type {ChosenLorebook[]} */ (answer.lorebooks || [])) {
      ticks.set(book.character_id ? `own:${book.character_id}` : `book:${book.lorebook_id}`, true);
    }
    for (const key of /** @type {string[]} */ (answer.unticked_lorebooks || [])) ticks.set(key, false);
  }

  function initLorebookControls() {
    $('lorebook-library-list').addEventListener('click', (/** @type {Event} */ event) => {
      const target = /** @type {Element} */ (event.target);
      const row = /** @type {HTMLElement | null} */ (target.closest('[data-lorebook]'));
      const book = savedLorebooks().find((item) => item.id === row?.dataset.lorebook);
      if (!row || !book) return;
      if (target.closest('[data-lorebook-open]')) void toggleLorebook(row, book);
      if (target.closest('[data-lorebook-delete]')) void deleteLorebook(book);
    });
    $('campaign-lorebook-choices').addEventListener('change', (/** @type {Event} */ event) => {
      const input = /** @type {HTMLInputElement} */ (event.target);
      ticks.set(input.value, input.checked);
    });
  }

  // ---- Public API ----
  window.SylviaLorebooks = {
    campaignLorebookAnswer,
    campaignLorebookNames,
    campaignLorebooks,
    entryCount,
    entryCounts,
    entryMark,
    initLorebookControls,
    listed,
    refreshLorebookLibrary,
    renderCampaignLorebooks,
    renderLorebookLibrary,
    setLibraryStatus,
    restoreCampaignLorebooks,
  };
})();
