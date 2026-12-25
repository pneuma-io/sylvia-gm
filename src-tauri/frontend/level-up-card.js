// @ts-check
/* Sylvia GM — the level-up card: a party member's earned level, chosen in the story
   (window.SylviaLevelUpCard). */
(() => {
  'use strict';
  // The card draws what the Ruleset's `character_building` offers and holds only the player's answers.
  // After each answer it asks the owner again (`character_offer`), so which choices follow, what is
  // allowed and whether the level is ready are never worked out here. Its button is a player action:
  // the level is taken at once, and nothing is sent to the Game Master. Its look lives in app.css
  // under "The level-up card", in one place.

  // ---- Imports ----
  const { lateBound, state } = window.SylviaState;
  const { $, escapeHtml, friendlyCommandError } = window.SylviaDom;
  const { selectedActivity, selectedActivityMatches, selectedSessionIsWorking, selectedStatus } =
    window.SylviaSessionActivity;
  const { openSettings } = window.SylviaSettingsProviders;
  const { confirmPlayerAction } = window.SylviaGamePanels;
  const { projectedSpellSummaries } = window.SylviaPanelCards;
  const { forgetDrawnMarkup, replaceClickHandler } = window.SylviaSessionView;
  // Defined in scripts that load after this one: looked up when called.
  const { pendingCampaignStart, refreshSelectedCampaign } = lateBound('SylviaCampaignActions', [
    'pendingCampaignStart',
    'refreshSelectedCampaign',
  ]);
  const { respondToPlayerAction } = lateBound('SylviaPlayLoop', ['respondToPlayerAction']);
  // ---- End of imports ----

  /**
   * An element of the card, with the data attributes its markup writes.
   * @typedef {{ dataset: Record<string, string>, open: boolean,
   *   querySelector(selectors: string): CardElement | null,
   *   querySelectorAll(selectors: string): NodeListOf<CardElement> } & HTMLElement} CardElement
   */
  /**
   * One card's answers on this page. `card` is the owner's last word on them; `asked` counts the
   * questions, so an answer to an older one is dropped.
   * @typedef {{ picks: JsonRecord, card: JsonRecord, asked: number, waiting: boolean, taking: boolean, error: string }} Draft
   */

  // More options than this, with nothing to say about each, read better as chips than as rows.
  const LONG_LIST = 8;
  // Typing settles for this long before the card asks again.
  const TYPING_PAUSE_MS = 300;

  /** @param {unknown} value @returns {JsonRecord[]} */
  function records(value) {
    return Array.isArray(value) ? value.filter((item) => item && typeof item === 'object') : [];
  }
  /** @param {unknown} value @returns {JsonRecord} */
  function record(value) {
    return value && typeof value === 'object' && !Array.isArray(value) ? value : {};
  }
  /** @param {string} sessionId @param {JsonRecord} offer */
  function draftKey(sessionId, offer) {
    return JSON.stringify([sessionId, offer.character, offer.next_level]);
  }
  /** The page's answers for this card, kept while the session is open. @param {string} sessionId @param {JsonRecord} offer @returns {Draft} */
  function draftOf(sessionId, offer) {
    const key = draftKey(sessionId, offer);
    /** @type {Draft | undefined} */
    let draft = state.levelUpDrafts.get(key);
    if (!draft) {
      draft = { picks: record(offer.picks), card: offer, asked: 0, waiting: false, taking: false, error: '' };
      state.levelUpDrafts.set(key, draft);
    } else if (!draft.asked) {
      // No answer yet: the offer that came with the story is the card.
      draft.picks = record(offer.picks);
      draft.card = offer;
    }
    return draft;
  }

  // ---- Answers ----
  /** Where a choice's answer goes: its id, or its row under the id. @param {JsonRecord} choice */
  function choiceKey(choice) {
    return choice.row == null ? String(choice.id) : `${choice.id}.${choice.row}`;
  }
  /** @param {JsonRecord} picks @param {JsonRecord} choice @returns {unknown} */
  function answerOf(picks, choice) {
    return choice.row == null ? picks[choice.id] : record(picks[choice.id])[choice.row];
  }
  /** @param {JsonRecord} picks @param {JsonRecord} choice @param {unknown} answer @returns {JsonRecord} */
  function withAnswer(picks, choice, answer) {
    return {
      ...picks,
      [choice.id]: choice.row == null ? answer : { ...record(picks[choice.id]), [choice.row]: answer },
    };
  }
  /** @param {unknown} answer @returns {string[]} */
  function chosenIds(answer) {
    if (typeof answer === 'string') return [answer];
    return Array.isArray(answer) ? answer.map(String) : [];
  }
  /** @param {JsonRecord} answer @param {string} id @returns {JsonRecord} */
  function without(answer, id) {
    return Object.fromEntries(Object.entries(answer).filter(([key]) => key !== id));
  }
  /** @param {JsonRecord} choice @returns {[number, number]} the fewest and the most to take */
  function countOf(choice) {
    return Array.isArray(choice.count) ? [Number(choice.count[0]) || 0, Number(choice.count[1]) || 0] : [1, 1];
  }
  /** Whether the character already has everything on this list. @param {JsonRecord} choice */
  function nothingLeft(choice) {
    return choice.pick === 'many' && countOf(choice)[1] === 0;
  }
  /**
   * The answer after pressing option `id`. A full list keeps what it has, except that a choice of
   * one moves to the option pressed.
   * @param {JsonRecord} choice @param {unknown} answer @param {string} id @returns {unknown}
   */
  function pressed(choice, answer, id) {
    if (choice.pick === 'many') {
      const [, most] = countOf(choice);
      const ids = chosenIds(answer);
      if (ids.includes(id)) return ids.filter((item) => item !== id);
      if (most === 1) return [id];
      return ids.length < most ? [...ids, id] : ids;
    }
    if (choice.pick === 'allocate') {
      const points = record(answer);
      const held = Number(points[id] || 0);
      const option = records(choice.options).find((item) => item.id === id);
      const placed = Object.values(points).reduce((sum, value) => sum + Number(value || 0), 0);
      if (placed < Number(choice.points) && held < Number(option?.max ?? choice.points))
        return { ...points, [id]: held + 1 };
      // Every point is placed: pressing a raised option clears it, another starts over there.
      return held ? without(points, id) : { [id]: 1 };
    }
    return id;
  }

  // ---- Markup ----
  /** @param {string} name @param {JsonRecord} choice @param {string} [value] */
  function control(name, choice, value) {
    return (
      ` data-lu-${name}="${escapeHtml(choiceKey(choice))}"` +
      (value === undefined ? '' : ` data-lu-value="${escapeHtml(value)}"`)
    );
  }
  /** The options that can't be taken now, folded away with the Ruleset's reasons. @param {JsonRecord} card @param {JsonRecord} choice */
  function lockedMarkup(card, choice) {
    const locked = records(choice.options).filter((option) => option.available === false);
    if (!locked.length) return '';
    const what = locked.length === 1 ? '1 option' : `${locked.length} options`;
    return (
      `<details class="lu-locked" data-disclosure-key="${escapeHtml(`level-up-locked-${card.character}-${choiceKey(choice)}`)}">` +
      `<summary>${escapeHtml(`${what} ${card.name} can't take now`)}</summary><ul>` +
      locked
        .map(
          (option) =>
            `<li>${escapeHtml(option.label)}: <span>${escapeHtml(option.reason || 'Not available')}</span></li>`,
        )
        .join('') +
      '</ul></details>'
    );
  }
  /** @param {JsonRecord} choice @param {JsonRecord[]} options @param {unknown} answer */
  function rowsMarkup(choice, options, answer) {
    return (
      '<div class="lu-options">' +
      options
        .map((option) => {
          const selected = chosenIds(answer).includes(String(option.id));
          return (
            `<button type="button" class="lu-option${selected ? ' selected' : ''}" aria-pressed="${selected}"` +
            `${control('pick', choice, String(option.id))}><span class="dot" aria-hidden="true"></span>` +
            `<span>${escapeHtml(option.label)}${option.detail ? `<small>${escapeHtml(option.detail)}</small>` : ''}</span>` +
            (option.aside ? `<span class="lu-num">${escapeHtml(option.aside)}</span>` : '') +
            '</button>'
          );
        })
        .join('') +
      '</div>'
    );
  }
  /** @param {JsonRecord} choice @param {JsonRecord[]} options @param {unknown} answer */
  function chipsMarkup(choice, options, answer) {
    // A spell's one line, as the character panel gives it, when the Ruleset says nothing here.
    const spells = record(projectedSpellSummaries(null));
    /** The options this one is picked with, by name. @param {JsonRecord} option */
    const pickedWith = (option) =>
      (Array.isArray(option.needs) ? option.needs : [])
        .map((id) => options.find((other) => other.id === id)?.label || id)
        .join(' and ');
    const line = (/** @type {JsonRecord} */ option) =>
      String(option.detail || (pickedWith(option) && `With ${pickedWith(option)}`) || spells[option.id] || '').trim();
    const points = choice.pick === 'allocate' ? record(answer) : {};
    return (
      `<div class="lu-chips${options.some(line) ? ' lu-described' : ''}">` +
      options
        .map((option) => {
          const placed = Number(points[option.id] || 0);
          const selected = placed > 0 || chosenIds(answer).includes(String(option.id));
          return (
            `<button type="button" class="lu-chip${selected ? ' selected' : ''}" aria-pressed="${selected}"` +
            `${control('pick', choice, String(option.id))}>${escapeHtml(option.label)}` +
            (option.aside ? ` ${escapeHtml(option.aside)}` : '') +
            (placed ? ` +${placed}` : '') +
            (line(option) ? `<small>${escapeHtml(line(option))}</small>` : '') +
            '</button>'
          );
        })
        .join('') +
      '</div>'
    );
  }
  /** @param {JsonRecord} choice @param {JsonRecord[]} options @param {unknown} answer */
  function slotsMarkup(choice, options, answer) {
    const values = Array.isArray(choice.values) ? choice.values : [];
    return (
      '<div class="lu-texts">' +
      options
        .map((option) => {
          const held = record(answer)[option.id];
          return (
            `<label>${escapeHtml(option.label)} <select class="lu-select"${control('slot', choice, String(option.id))}>` +
            '<option value="">Choose</option>' +
            values
              .map(
                (value, index) =>
                  `<option value="${index}"${JSON.stringify(value) === JSON.stringify(held) ? ' selected' : ''}>${escapeHtml(value)}</option>`,
              )
              .join('') +
            '</select></label>'
          );
        })
        .join('') +
      '</div>'
    );
  }
  /** One choice, drawn by how it is answered. @param {JsonRecord} card @param {JsonRecord} choice @param {unknown} answer @param {boolean} missing */
  function choiceMarkup(card, choice, answer, missing) {
    const options = records(choice.options).filter((option) => option.available !== false);
    const plain = !options.some((option) => option.detail || option.aside);
    let body;
    let progress = missing ? 'Needed' : 'Done';
    if (choice.pick === 'text') {
      body =
        '<div class="lu-texts">' +
        `<input type="text" class="lu-text" maxlength="${Number(choice.max_length) || 80}"` +
        `${control('text', choice)} aria-label="${escapeHtml(choice.label)}" value="${escapeHtml(answer || '')}"></div>`;
    } else if (nothingLeft(choice)) {
      const rest = card.next_level ? ` for ${card.name}. The level goes ahead without it.` : '.';
      body = `<p class="lu-note">There's nothing left on this list${escapeHtml(rest)}</p>`;
    } else if (choice.pick === 'assign') {
      body = slotsMarkup(choice, options, answer);
    } else if (choice.pick === 'one' && !(plain && options.length > LONG_LIST)) {
      body = rowsMarkup(choice, options, answer);
    } else {
      body = chipsMarkup(choice, options, answer);
    }
    if (nothingLeft(choice)) {
      progress = 'Nothing left';
    } else if (choice.pick === 'many') {
      const [least, most] = countOf(choice);
      const taken = chosenIds(answer).length;
      if (!least && !taken) progress = 'Optional';
      else progress = `${taken} of ${least && least !== most ? `${least} to ${most}` : most}`;
    } else if (choice.pick === 'allocate') {
      body = `<p class="lu-note">Points to place: ${escapeHtml(choice.points)}.</p>${body}`;
    }
    return (
      `<div class="lu-section"><div class="lu-section-head"><b>${escapeHtml(choice.label)}</b>` +
      `<span class="lu-state ${missing ? 'need' : 'done'}">${escapeHtml(progress)}</span></div>` +
      `${body}${lockedMarkup(card, choice)}</div>`
    );
  }
  /** What the level gives, as the Ruleset's own summary has it. @param {JsonRecord} card */
  function givesMarkup(card) {
    const rows = records(card.gives).filter((row) => row.value !== card.name);
    if (!rows.length) return '';
    return (
      '<div class="lu-section lu-gives"><div class="lu-section-head"><b>What this level gives</b></div><dl>' +
      rows.map((row) => `<dt>${escapeHtml(row.label)}</dt><dd>${escapeHtml(row.value)}</dd>`).join('') +
      '</dl></div>'
    );
  }
  /** @param {string} sessionId @param {JsonRecord} offer @param {string} kicker @param {string} aside @param {string} body */
  function shell(sessionId, offer, kicker, aside, body) {
    return (
      `<section class="level-up-card" data-chronology-key="${escapeHtml(`level-up-${offer.character}-${offer.next_level}`)}" ` +
      `data-level-up-card="${escapeHtml(offer.character)}" data-level-up-key="${escapeHtml(draftKey(sessionId, offer))}" ` +
      `aria-label="${escapeHtml(`Level up ${offer.name}`)}">` +
      `<div class="level-up-kicker">✦ ${escapeHtml(kicker)}</div>` +
      `<div class="level-up-head"><h3>${escapeHtml(offer.name)}: level ${escapeHtml(offer.level)} → ${escapeHtml(offer.next_level)}</h3>` +
      `<span>${escapeHtml(aside)}</span></div>${body}</section>`
    );
  }
  /** The card of a campaign whose rules can't take a level this way yet. @param {string} sessionId @param {JsonRecord} offer */
  function oldRulesMarkup(sessionId, offer) {
    return shell(
      sessionId,
      offer,
      `Level ${offer.next_level} earned`,
      '',
      '<div class="lu-footer"><p>This campaign uses an earlier version of its rules. Update them to choose this ' +
        'level here, or tell Sylvia what you choose.</p>' +
        '<button type="button" class="btn btn-secondary" data-level-up-update>Update campaign rules</button></div>',
    );
  }
  /** Whether a level is for a character the player plays, and not a companion's. @param {JsonRecord} offer */
  function ownLevel(offer) {
    return offer.played !== false;
  }
  /** A companion's card stays folded until the player opens it. @param {JsonRecord} offer @param {string} body */
  function folded(offer, body) {
    if (ownLevel(offer)) return body;
    const key = escapeHtml(`level-up-choose-${offer.character}-${offer.next_level}`);
    return (
      `<details class="lu-companion" data-disclosure-key="${key}">` +
      `<summary>Choose what level ${escapeHtml(offer.next_level)} gives ${escapeHtml(offer.name)}</summary>${body}</details>`
    );
  }
  /**
   * One card: the choices open now, what the level gives, and the button that takes it.
   * @param {string} sessionId @param {JsonRecord} offer
   * @param {{ busy?: boolean, choicePending?: boolean }} [held] what keeps the button closed
   */
  function levelUpCardMarkup(sessionId, offer, { busy = false, choicePending = false } = {}) {
    if (offer.old_rules) return oldRulesMarkup(sessionId, offer);
    const starting = Boolean(pendingCampaignStart(sessionId));
    const last = Number(offer.earned_level) > Number(offer.next_level) ? ` of ${offer.earned_level}` : '';
    const kicker = starting ? `Starting level ${offer.next_level}${last}` : `Level ${offer.next_level}${last} earned`;
    if (!offer.open)
      return shell(sessionId, offer, kicker, '', `<p class="lu-note" role="status">${escapeHtml(offer.reason)}</p>`);
    const draft = draftOf(sessionId, offer);
    const card = draft.card;
    const missing = Array.isArray(card.missing) ? card.missing : [];
    const choices = records(card.choices);
    const lead = choices.find((choice) => choice.pick === 'one' && choice.row == null);
    const led = records(lead?.options).find((option) => option.id === answerOf(draft.picks, lead || {}));
    // The button names what was picked when it isn't what the card starts with, such as a second class.
    const target = led?.label && led.id !== lead?.default ? led.label : offer.next_level;
    const ready = card.ready === true && !draft.waiting;
    const reason = choicePending
      ? 'Answer the question that is waiting first.'
      : busy
        ? 'Sylvia is working. You can level up when the turn ends.'
        : draft.taking
          ? 'Taking the level…'
          : card.ready === true || draft.waiting
            ? starting && ownLevel(offer)
              ? 'This applies at once. The adventure starts after your last starting level.'
              : 'This applies at once.'
            : card.refused || card.reason || 'Make each needed choice first.';
    const closed = busy || choicePending || draft.taking || !ready;
    return shell(
      sessionId,
      card,
      kicker,
      String(led?.label || ''),
      folded(
        offer,
        choices
          .map((choice) =>
            choiceMarkup(card, choice, answerOf(draft.picks, choice), missing.includes(choiceKey(choice))),
          )
          .join('') +
          givesMarkup(card) +
          (draft.error ? `<p class="lu-error" role="alert">${escapeHtml(draft.error)}</p>` : '') +
          `<div class="lu-footer"><p>${escapeHtml(reason)}</p>` +
          `<button type="button" class="btn btn-primary" data-level-up-take data-busy="${busy}" ` +
          `data-choice-pending="${choicePending}"${closed ? ' disabled' : ''}>Level up to ${escapeHtml(target)}</button></div>`,
      ),
    );
  }

  // ---- The card's place in the story ----
  /** The card's choices a 0.4.2 message sent: the player's own, or the campaign start's. @param {JsonRecord} message */
  function levelUpSent(message) {
    const sending = message.kind === 'user' || message.content?.kind === 'campaign_start';
    return sending ? message.content?.level_up_choice : null;
  }
  /** The tool whose result a message saved. @param {JsonRecord} message */
  function resultTool(message) {
    const content = record(message.content);
    return String(content.tool_name || record(content.safe_payload).tool_name || '');
  }
  /**
   * The level-up cards in the story, each after the award that earned it, or at the end; with a
   * marker where 0.4.2 sent a level's choices to the Game Master.
   * @param {JsonRecord[]} messages @param {string[]} cards @param {unknown} offers
   * @param {{ sessionId?: string, busy?: boolean, choicePending?: boolean }} [options]
   * @returns {string[]}
   */
  function withLevelUpCards(messages, cards, offers, { sessionId = '', busy = false, choicePending = false } = {}) {
    const result = [...cards];
    const list = records(offers).filter(
      (offer) => typeof offer.character === 'string' && Number.isInteger(offer.next_level),
    );
    messages.forEach((message, index) => {
      const sent = levelUpSent(message);
      if (!sent || typeof sent !== 'object') return;
      const match = /^Level-up choices for (.+), character level (\d+):/.exec(
        String(message.content?.ooc_text || message.content?.starting_level_text || ''),
      );
      const name = String(
        match?.[1] || list.find((item) => item.character === sent.character)?.name || 'The character',
      );
      result[index] =
        `<div class="level-up-marker" data-chronology-key="${escapeHtml(`level-up-sent-${message.message_id}`)}">` +
        `✦ ${escapeHtml(name)}'s level ${escapeHtml(sent.level ?? match?.[2] ?? '')} choices sent</div>` +
        (result[index] || '');
    });
    // Before the opening the story is empty, and the start waits on the player's own levels, one at a time.
    // The player's own cards come first, then the companions'.
    const own = list.filter(ownLevel);
    const first = pendingCampaignStart(sessionId) ? own.find((offer) => offer.open) : null;
    const shown = [...(first ? [first] : own), ...list.filter((offer) => !ownLevel(offer))];
    /** @type {string[]} */
    const atEnd = [];
    for (const offer of shown) {
      const awards = Array.isArray(offer.awarded_by) ? offer.awarded_by : [];
      const anchor = messages.map((message) => awards.includes(resultTool(message))).lastIndexOf(true);
      const markup = levelUpCardMarkup(sessionId, offer, { busy, choicePending });
      if (anchor >= 0) result[anchor] = (result[anchor] || '') + markup;
      else atEnd.push(markup);
    }
    return [...result, ...atEnd];
  }

  // ---- Asking and taking ----
  /** @param {CardElement} element @returns {JsonRecord | undefined} the story's offer this card shows */
  function offerOf(element) {
    return records(state.displayHistory?.context?.level_up_offers).find(
      (offer) => draftKey(state.activeSessionId || '', offer) === element.dataset.levelUpKey,
    );
  }
  /** Draw this card again from its draft, keeping the keyboard's place. @param {CardElement} container @param {string} key */
  function redraw(container, key) {
    const card = Array.from(container.querySelectorAll('[data-level-up-card]')).find(
      (item) => item.dataset.levelUpKey === key,
    );
    const offer = card && offerOf(card);
    if (!card || !offer) return;
    const take = card.querySelector('[data-level-up-take]');
    const template = document.createElement('template');
    template.innerHTML = levelUpCardMarkup(state.activeSessionId || '', offer, {
      busy: take?.dataset.busy === 'true',
      choicePending: take?.dataset.choicePending === 'true',
    });
    const next = template.content.firstElementChild;
    if (!next) return;
    const focused = /** @type {HTMLInputElement | null} */ (
      card.contains(document.activeElement) ? document.activeElement : null
    );
    const place = focused ? { ...focused.dataset } : null;
    const caret = focused?.matches('input') ? focused.selectionStart : null;
    const open = Array.from(card.querySelectorAll('details')).filter((item) => item.open);
    const disclosed = open.map((item) => item.dataset.disclosureKey);
    card.innerHTML = next.innerHTML;
    card.querySelectorAll('details').forEach((item) => {
      item.open = disclosed.includes(item.dataset.disclosureKey);
    });
    if (place) {
      const again = Array.from(card.querySelectorAll('button, input, select')).find((item) =>
        ['luPick', 'luText', 'luSlot', 'luValue', 'levelUpTake'].every((name) => item.dataset[name] === place[name]),
      );
      again?.focus({ preventScroll: true });
      if (again && caret != null) /** @type {any} */ (again).setSelectionRange(caret, caret);
    }
    // The page's own redraw rebuilds the story from the drafts; its cached markup is stale now.
    delete container.dataset.chronologyHtml;
    forgetDrawnMarkup(card);
  }
  /**
   * Ask the owner what the draft's answers leave open. Only the latest question's answer counts.
   * @param {CardElement} container @param {string} key @param {Draft} draft @returns {Promise<boolean>} whether it was
   */
  async function ask(container, key, draft) {
    const question = ++draft.asked;
    draft.waiting = true;
    try {
      const card = await state.bridge.character_offer(state.activeCampaignId, draft.card.character, draft.picks);
      if (question !== draft.asked) return false;
      draft.card = card;
      draft.picks = record(card.picks);
      draft.waiting = false;
      return true;
    } catch (error) {
      if (question !== draft.asked) return false;
      draft.waiting = false;
      draft.card = { ...draft.card, ready: false };
      draft.error = friendlyCommandError('Sylvia could not read these choices', error);
      return false;
    } finally {
      if (question === draft.asked) redraw(container, key);
    }
  }
  /**
   * Take the level: the Ruleset's action, with the answers on the card. A refusal is shown on the
   * card, and the answers stay.
   * @param {CardElement} container @param {string} key @param {Draft} draft
   */
  async function take(container, key, draft) {
    const activity = selectedActivity();
    const campaignId = state.activeCampaignId;
    const sessionId = state.activeSessionId;
    if (draft.taking || !campaignId || !sessionId || selectedSessionIsWorking()) return;
    draft.taking = true;
    draft.error = '';
    let taken = '';
    try {
      // The game may have moved since the card was drawn: read it again, at its revision now.
      if (!(await ask(container, key, draft)) || draft.card.ready !== true) return;
      if (!selectedActivityMatches(activity) || selectedSessionIsWorking()) return;
      const command = {
        campaign_id: campaignId,
        session_id: sessionId,
        operation_id: `level-up-${crypto.randomUUID()}`,
        expected_revision: draft.card.campaign_revision,
        source: { kind: 'level_up' },
        selection: { character: draft.card.character, picks: draft.picks },
      };
      const proposal = await state.bridge.preview_player_action(command);
      if (!selectedActivityMatches(activity) || !(await confirmPlayerAction(proposal))) return;
      if (!selectedActivityMatches(activity) || selectedSessionIsWorking()) return;
      await state.bridge.execute_player_action({ ...command, confirmation: proposal.confirmation });
      taken = command.operation_id;
      state.levelUpDrafts.delete(key);
    } catch (error) {
      draft.error = friendlyCommandError('The level was not taken', error);
    } finally {
      draft.taking = false;
      if (!taken) redraw(container, key);
    }
    if (!taken) return;
    selectedStatus(activity, `${draft.card.name} is level ${draft.card.next_level}`);
    if (!selectedActivityMatches(activity)) return;
    // A start that waits for this level runs the opening as the story is drawn again.
    const starting = Boolean(pendingCampaignStart(sessionId));
    try {
      await refreshSelectedCampaign();
    } catch {
      selectedStatus(activity, 'The level is saved; refresh the campaign display');
    }
    if (!starting) await respondToPlayerAction(campaignId, sessionId, taken);
  }

  /** Wire the level-up cards and the jump back to one scrolled past. @param {CardElement} container */
  function wireLevelUpCards(container) {
    container.querySelectorAll('[data-level-up-card]').forEach((card) => {
      const key = card.dataset.levelUpKey;
      const offer = offerOf(card);
      /** @type {Draft | undefined} */
      const draft = state.levelUpDrafts.get(key);
      const answered = (/** @type {string} */ name) =>
        records(draft?.card.choices).find((choice) => choiceKey(choice) === name);
      replaceClickHandler(card, (/** @type {MouseEvent} */ event) => {
        const target = /** @type {CardElement | null} */ (
          /** @type {HTMLElement} */ (event.target).closest(
            '[data-lu-pick],[data-level-up-take],[data-level-up-update]',
          )
        );
        if (!target || /** @type {any} */ (target).disabled) return;
        if (target.matches('[data-level-up-update]')) {
          openSettings('campaign-data');
          const update = $('campaign-rules-update');
          update?.scrollIntoView({ block: 'center' });
          update?.querySelector('button')?.focus({ preventScroll: true });
          return;
        }
        if (!draft || draft.taking) return;
        if (target.matches('[data-level-up-take]')) {
          // The second click of a double click can land on the next level's card.
          if (event.detail > 1) return;
          void take(container, key, draft);
          return;
        }
        const choice = answered(target.dataset.luPick);
        if (!choice) return;
        const answer = pressed(choice, answerOf(draft.picks, choice), target.dataset.luValue);
        draft.picks = withAnswer(draft.picks, choice, answer);
        draft.error = '';
        void ask(container, key, draft);
        redraw(container, key);
      });
      card.onchange = (event) => {
        const field = /** @type {HTMLSelectElement} */ (event.target);
        const choice = field.dataset.luSlot ? answered(field.dataset.luSlot) : undefined;
        if (!draft || draft.taking || !choice) return;
        const slots = without(record(answerOf(draft.picks, choice)), String(field.dataset.luValue));
        const value = field.value === '' ? undefined : choice.values[Number(field.value)];
        draft.picks = withAnswer(
          draft.picks,
          choice,
          value === undefined ? slots : { ...slots, [String(field.dataset.luValue)]: value },
        );
        void ask(container, key, draft);
        redraw(container, key);
      };
      card.oninput = (event) => {
        const field = /** @type {HTMLInputElement} */ (event.target);
        const choice = field.dataset.luText ? answered(field.dataset.luText) : undefined;
        if (!draft || draft.taking || !choice) return;
        draft.picks = withAnswer(draft.picks, choice, field.value);
        // An answer still under way is about the text before this key.
        const typed = ++draft.asked;
        draft.waiting = true;
        const button = /** @type {any} */ (card.querySelector('[data-level-up-take]'));
        if (button) button.disabled = true;
        setTimeout(() => {
          if (draft.asked === typed) void ask(container, key, draft);
        }, TYPING_PAUSE_MS);
      };
      // The campaign moved on since these answers were read: read them again.
      if (draft && offer?.open && !draft.waiting && draft.card.campaign_revision !== offer.campaign_revision)
        void ask(container, key, draft);
    });
    wireLevelUpJump(container);
  }

  /** The jump pill's place at the top of the story, shown while an open card is scrolled past. */
  function levelUpJumpMarkup() {
    return (
      '<div class="level-up-jump-wrap" data-chronology-key="level-up-jump">' +
      '<button type="button" class="level-up-jump" data-level-up-jump hidden></button></div>'
    );
  }
  /** A small "Level n earned" pill at the top of the story while an open card is scrolled past. @param {CardElement} container */
  function wireLevelUpJump(container) {
    const previous = /** @type {{ sylviaLevelUpObserver?: IntersectionObserver }} */ (container).sylviaLevelUpObserver;
    previous?.disconnect();
    const pill = /** @type {HTMLButtonElement | null} */ (container.querySelector('[data-level-up-jump]'));
    const cards = Array.from(container.querySelectorAll('[data-level-up-card]'));
    if (!pill) return;
    if (!cards.length || typeof IntersectionObserver !== 'function') {
      pill.hidden = true;
      return;
    }
    /** @type {Set<Element>} */
    const above = new Set();
    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          const passed = !entry.isIntersecting && entry.boundingClientRect.bottom <= (entry.rootBounds?.top ?? 0);
          if (passed) above.add(entry.target);
          else above.delete(entry.target);
        }
        const target = /** @type {CardElement | undefined} */ (cards.filter((card) => above.has(card)).pop());
        pill.hidden = !target;
        if (target) {
          pill.textContent = `↑ ${target.querySelector('.level-up-kicker')?.textContent?.replace('✦ ', '') || 'Level earned'}`;
          pill.onclick = () => target.scrollIntoView({ block: 'start', behavior: 'smooth' });
        }
      },
      { root: container },
    );
    cards.forEach((card) => observer.observe(card));
    /** @type {{ sylviaLevelUpObserver?: IntersectionObserver }} */ (container).sylviaLevelUpObserver = observer;
  }

  // ---- Public API ----
  window.SylviaLevelUpCard = {
    levelUpJumpMarkup,
    wireLevelUpCards,
    withLevelUpCards,
  };
})();
