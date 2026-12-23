// @ts-check
/* Sylvia GM — the Party and World panels of a No Ruleset campaign: player-known Campaign State
   records and their notes, from the owner's `campaign_records` surfaces (window.SylviaCampaignRecords). */
(() => {
  'use strict';
  // ---- Imports ----
  const { escapeHtml } = window.SylviaDom;
  // ---- End of imports ----
  /** @typedef {{ category: string, text: string }} RecordNote */
  /**
   * @typedef {{ id: string, name?: string, kind?: string, attributes?: Record<string, unknown>,
   *   notes?: RecordNote[] }} CampaignRecord
   */
  /** @typedef {{ id: string, title: string, records?: CampaignRecord[], notes?: RecordNote[] }} RecordSection */

  // Expanded records and the World filter survive the panel being drawn again on a new revision.
  /** @type {Set<string>} */
  const expanded = new Set();
  let filterText = '';

  /** @param {string} key */
  function attributeLabel(key) {
    const words = String(key).replace(/[_-]+/g, ' ').trim();
    return words ? words[0].toUpperCase() + words.slice(1) : '';
  }
  /** @param {unknown} value @returns {string} */
  function attributeValue(value) {
    if (value == null || value === '') return '';
    if (Array.isArray(value))
      return value
        .map((item) => attributeValue(item))
        .filter(Boolean)
        .join(', ');
    if (typeof value === 'boolean') return value ? 'Yes' : 'No';
    if (typeof value === 'object') {
      return Object.entries(/** @type {Record<string, unknown>} */ (value))
        .map(([key, item]) => `${attributeLabel(key)}: ${attributeValue(item)}`)
        .join('; ');
    }
    return String(value);
  }
  /**
   * One line under a record's name: its summary, else the start of its description.
   * @param {CampaignRecord} record
   */
  function recordLine(record) {
    const attributes = record.attributes || {};
    const text = attributeValue(attributes.summary) || attributeValue(attributes.description);
    return text.length > 160 ? `${text.slice(0, 157)}…` : text;
  }
  /**
   * The attribute the summary line shows in full, so the opened record doesn't repeat it.
   * @param {CampaignRecord} record
   */
  function lineKey(record) {
    const attributes = record.attributes || {};
    if (attributeValue(attributes.summary)) return 'summary';
    const description = attributeValue(attributes.description);
    return description && description.length <= 160 ? 'description' : null;
  }
  /** @param {RecordNote[] | undefined} notes */
  function notesMarkup(notes) {
    if (!Array.isArray(notes) || !notes.length) return '';
    return (
      '<ul class="records-notes">' +
      notes
        .map(
          (note) =>
            `<li><span class="records-note-category">${escapeHtml(attributeLabel(note.category))}</span> ` +
            `${escapeHtml(note.text)}</li>`,
        )
        .join('') +
      '</ul>'
    );
  }
  /**
   * The text the World filter matches: name, summary line and notes.
   * @param {CampaignRecord} record
   */
  function recordSearch(record) {
    return [record.name, recordLine(record), ...(record.notes || []).map((note) => note.text)].join(' ').toLowerCase();
  }
  /**
   * Whether the World filter hides `record`.
   * @param {CampaignRecord} record
   */
  function filteredOut(record) {
    const wanted = filterText.trim().toLowerCase();
    return Boolean(wanted) && !recordSearch(record).includes(wanted);
  }
  /**
   * One record. The Party's are never filtered; the World's follow the filter.
   * @param {CampaignRecord} record
   * @param {boolean} filterable
   */
  function recordMarkup(record, filterable) {
    const shownInLine = lineKey(record);
    const rows = Object.entries(record.attributes || {})
      .map(([key, value]) => [key, attributeValue(value)])
      .filter(([key, value]) => value && key !== shownInLine)
      .map(
        ([key, value]) =>
          `<div class="records-attribute"><span>${escapeHtml(attributeLabel(key))}</span>` +
          `<span>${escapeHtml(value)}</span></div>`,
      )
      .join('');
    const line = recordLine(record);
    // The Party's own pictures (portraits.js); without one the slot takes no space.
    const face = filterable
      ? ''
      : `<span class="character-face" data-portrait-actor="${escapeHtml(record.id)}" aria-hidden="true"></span>`;
    return (
      `<details class="panel-unit records-record" data-record-id="${escapeHtml(record.id)}" ` +
      `data-record-search="${escapeHtml(recordSearch(record))}"${expanded.has(record.id) ? ' open' : ''}` +
      `${filterable && filteredOut(record) ? ' hidden' : ''}>` +
      `<summary class="records-summary">${face}<span class="records-name"><strong>${escapeHtml(record.name || record.id)}</strong>` +
      `${record.kind === 'player_character' ? '<span>You</span>' : ''}</span>` +
      (line ? `<span class="panel-unit-meta records-line">${escapeHtml(line)}</span>` : '') +
      `</summary><div class="records-detail">${rows}${notesMarkup(record.notes)}</div></details>`
    );
  }
  /** @param {{ data?: any }} surface */
  function renderCampaignRecordsPanel(surface) {
    const data = surface.data || {};
    if (data.view === 'party') {
      /** @type {CampaignRecord[]} */
      const records = Array.isArray(data.records) ? data.records : [];
      return records.length
        ? records.map((record) => recordMarkup(record, false)).join('')
        : `<div class="panel-empty">${escapeHtml(data.empty || 'No party recorded yet.')}</div>`;
    }
    /** @type {RecordSection[]} */
    const sections = Array.isArray(data.sections) ? data.sections : [];
    const body = sections
      .map((section) => {
        const records = Array.isArray(section.records) ? section.records : [];
        const items = section.notes
          ? notesMarkup(section.notes)
          : records.map((record) => recordMarkup(record, true)).join('');
        const hidden = !section.notes && records.every((record) => filteredOut(record));
        return items
          ? `<section class="records-section" data-records-section="${escapeHtml(section.id)}"` +
              `${hidden ? ' hidden' : ''}><h4>${escapeHtml(section.title)}</h4>${items}</section>`
          : '';
      })
      .join('');
    if (!body) return `<div class="panel-empty">${escapeHtml(data.empty || 'Nothing recorded yet.')}</div>`;
    // A large researched world lists only some of its records; say so, filtered or not.
    const omitted = Number.isInteger(data.omitted) && data.omitted > 0 ? data.omitted : 0;
    const more = omitted
      ? `<p class="records-omitted" data-records-omitted>${omitted} more ` +
        `${omitted === 1 ? 'person, place or thing' : 'people, places and things'} your character ` +
        'knows about aren’t listed here; ask the Game Master about them.</p>'
      : '';
    return (
      `<input class="records-filter" type="search" data-records-filter placeholder="Filter" ` +
      `aria-label="Filter the world" value="${escapeHtml(filterText)}">` +
      more +
      body
    );
  }
  /**
   * Hide the World records that don't match the filter, and sections left empty.
   * @param {ParentNode} root
   */
  function applyFilter(root) {
    const wanted = filterText.trim().toLowerCase();
    root.querySelectorAll('[data-record-search]').forEach((element) => {
      /** @type {HTMLElement} */ (element).hidden =
        Boolean(wanted) && !String(element.getAttribute('data-record-search')).includes(wanted);
    });
    root.querySelectorAll('[data-records-section]').forEach((section) => {
      const records = section.querySelectorAll('[data-record-search]');
      /** @type {HTMLElement} */ (section).hidden =
        Boolean(wanted) &&
        (records.length === 0 || [...records].every((element) => /** @type {HTMLElement} */ (element).hidden));
    });
  }
  document.addEventListener('input', (event) => {
    const target = /** @type {HTMLInputElement | null} */ (event.target);
    if (!target?.matches?.('[data-records-filter]')) return;
    filterText = target.value;
    applyFilter(target.parentElement || document);
  });
  document.addEventListener(
    'toggle',
    (event) => {
      const target = /** @type {HTMLDetailsElement | null} */ (event.target);
      const id = target?.getAttribute?.('data-record-id');
      if (!target || !id) return;
      if (target.open) expanded.add(id);
      else expanded.delete(id);
    },
    true,
  );

  // ---- Public API ----
  window.SylviaCampaignRecords = { applyFilter, renderCampaignRecordsPanel };
})();
