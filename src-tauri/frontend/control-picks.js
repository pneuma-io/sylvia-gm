// @ts-check
/* Sylvia GM — what a panel control asks the player to pick, from the owner's answer (window.SylviaControlPicks). */
(() => {
  'use strict';
  // ---- Imports ----
  const { state } = window.SylviaState;
  const { escapeHtml } = window.SylviaDom;
  const { optionActorId, ownerOption, panelIdentifierLabel, panelPlayerReason } = window.SylviaGamePanels;
  // ---- End of imports ----

  /**
   * One input as it stands: the choice the owner offers for it, the value a press sends, and why there
   * is none yet. `asks` is false for an input with one value, which is sent without asking.
   * @typedef {{ input: string, offer: JsonRecord, chosen: unknown, value: unknown, reason: string, asks: boolean }} Pick
   */
  const NOTHING = 'There is nothing to choose now.';
  const same = (/** @type {unknown} */ a, /** @type {unknown} */ b) => JSON.stringify(a) === JSON.stringify(b);
  // An input, or a value the rules give no name, reads as words; a written name stays as it is.
  const named = (/** @type {string} */ name) => panelIdentifierLabel(name);
  // What an input asks for: `selected_flag` asks for the flag.
  const asked = (/** @type {string} */ input) => named(input.replace(/^selected[_-]/, ''));

  /** @param {JsonRecord} offer @param {unknown} chosen @param {string} input @returns {Omit<Pick, 'input' | 'offer' | 'chosen'>} */
  function settled(offer, chosen, input) {
    const wanted = `Choose the ${asked(input).toLowerCase()} first.`;
    if (offer.text) {
      const words = typeof chosen === 'string' ? chosen.trim() : '';
      return {
        asks: true,
        value: words || undefined,
        reason: words ? '' : `Write the ${asked(input).toLowerCase()} first.`,
      };
    }
    if (offer.range) {
      const { min, max } = offer.range;
      if (!Number.isInteger(min) || !Number.isInteger(max) || min > max)
        return { asks: false, value: undefined, reason: NOTHING };
      if (min === max) return { asks: false, value: min, reason: '' };
      const value = chosen === undefined ? min : chosen;
      const within = Number.isInteger(value) && Number(value) >= min && Number(value) <= max;
      return { asks: true, value: within ? value : undefined, reason: within ? '' : `Choose from ${min} to ${max}.` };
    }
    /** @type {JsonRecord[]} */
    const values = offer.values || [];
    const open = values.filter((item) => item.available !== false);
    const asks = values.length > 1;
    if (!open.length) return { asks, value: undefined, reason: panelPlayerReason(values[0]?.reason) || NOTHING };
    const found = asks ? open.find((item) => same(item.value, chosen)) : open[0];
    return { asks, value: found?.value, reason: found ? '' : wanted };
  }

  /**
   * What the owner's `choices` come to, given the inputs already known (a map's readied spell) and
   * what the player has chosen. An input that depends on another is read for that one's value, and a
   * value it isn't offered for asks nothing.
   * @param {JsonRecord} choices @param {JsonRecord} known @param {JsonRecord} chosen
   * @returns {{ picks: Pick[], values: JsonRecord, reason: string }}
   */
  function pickedValues(choices, known, chosen) {
    const inputs = Object.keys(choices);
    const values = /** @type {JsonRecord} */ ({});
    /** @type {Pick[]} */
    const picks = [];
    for (const input of [...inputs.filter((id) => !choices[id].per), ...inputs.filter((id) => choices[id].per)]) {
      const { per } = choices[input];
      const other = per ? { ...known, ...values }[per.input] : null;
      const offer = per ? per.values[String(other)] : choices[input];
      if (!offer) continue;
      const pick = { input, offer, chosen: chosen[input], ...settled(offer, chosen[input], input) };
      picks.push(pick);
      if (pick.value !== undefined) values[input] = pick.value;
    }
    return { picks, values, reason: picks.find((pick) => pick.reason)?.reason || '' };
  }

  /**
   * The rows that ask for the inputs, each with the owner's labels, answers and reasons. `id` tells one
   * control's rows from another's.
   * @param {Pick[]} picks @param {string} id
   */
  function pickRowsMarkup(picks, id) {
    const rows = picks.filter((pick) => pick.asks);
    if (!rows.length) return '';
    const field = (/** @type {Pick} */ { input, offer, chosen, value }) => {
      const at = `data-control-pick="${escapeHtml(JSON.stringify([id, input]))}"`;
      if (offer.text)
        return `<input type="text" ${at} maxlength="${escapeHtml(offer.text.max)}" value="${escapeHtml(chosen ?? '')}" />`;
      if (offer.range)
        return (
          `<input type="number" ${at} step="1" min="${escapeHtml(offer.range.min)}" max="${escapeHtml(offer.range.max)}" ` +
          `value="${escapeHtml(chosen === undefined ? offer.range.min : (chosen ?? ''))}" />`
        );
      const option = (/** @type {JsonRecord} */ item, /** @type {number} */ index) => {
        const off = item.available === false;
        const more = off ? panelPlayerReason(item.reason) : item.cost?.text;
        return (
          `<option value="${index}"${off ? ' disabled' : ''}${!off && same(item.value, value) ? ' selected' : ''}>` +
          `${escapeHtml(named(item.label))}${more ? ` · ${escapeHtml(more)}` : ''}</option>`
        );
      };
      return (
        `<select ${at}><option value="" disabled${value === undefined ? ' selected' : ''}>Choose…</option>` +
        `${offer.values.map(option).join('')}</select>`
      );
    };
    return (
      '<div class="control-picks">' +
      rows
        .map(
          (pick) => `<label class="control-pick"><span>${escapeHtml(asked(pick.input))}</span>${field(pick)}</label>`,
        )
        .join('') +
      '</div>'
    );
  }

  // What the player has chosen for each control, by its id, while the page is open.
  /** @type {Map<string, JsonRecord>} */
  const chosenByControl = new Map();
  /** @param {JsonRecord} surface @param {JsonRecord} action @param {string | null} actorId */
  function controlId(surface, action, actorId) {
    return JSON.stringify([state.activeCampaignId, state.activeSessionId, surface.id, action.id, actorId]);
  }

  /**
   * What a panel control asks now, or null when it asks nothing.
   * @param {JsonRecord} surface @param {JsonRecord} action @param {string | null | undefined} partyActorId
   * @param {JsonRecord | null} selection  what the panel itself gives the control
   */
  function controlPicks(surface, action, partyActorId, selection) {
    const actorId = optionActorId(surface, partyActorId);
    const { choices } = ownerOption(surface, action, actorId);
    if (!choices || !Object.keys(choices).length) return null;
    const known = Object.fromEntries(
      Object.entries(action.bindings || {}).map(([input, source]) => [input, selection?.[source]]),
    );
    const id = controlId(surface, action, actorId);
    return { id, ...pickedValues(choices, known, chosenByControl.get(id) || {}) };
  }

  /**
   * Keeps what a row's field holds. A list's field gives a place in the list it was drawn from.
   * @param {{ id: string, picks: Pick[] }} control @param {string} input @param {string} written
   */
  function keepPick(control, input, written) {
    const offer = control.picks.find((pick) => pick.input === input)?.offer;
    if (!offer) return;
    const value = offer.text
      ? written
      : offer.range
        ? written.trim() === ''
          ? null
          : Number(written)
        : offer.values[Number(written)]?.value;
    chosenByControl.set(control.id, { ...chosenByControl.get(control.id), [input]: value });
  }

  // ---- Public API ----
  window.SylviaControlPicks = { controlPicks, keepPick, pickedValues, pickRowsMarkup };
})();
