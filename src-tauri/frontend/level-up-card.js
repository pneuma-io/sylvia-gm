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
  const { revealStory } = lateBound('SylviaShell', ['revealStory']);
  // ---- End of imports ----

  /**
   * An element of the card, with the data attributes its markup writes.
   * @typedef {{ dataset: Record<string, string>, open: boolean,
   *   querySelector(selectors: string): CardElement | null,
   *   querySelectorAll(selectors: string): NodeListOf<CardElement> } & HTMLElement} CardElement
   */
  /**
   * One card's answers on this page. `card` is the owner's last word on them; `asked` counts the
   * questions, so an answer to an older one is dropped. A companion's card opens on `plan`, every
   * waiting level with the choices the Ruleset recommends (read at campaign revision `planFor`),
   * until the player chooses `own`. `given` holds what they answered on that plan, by level, and
   * `planAsked` counts the times it was read.
   * @typedef {{ picks: JsonRecord, card: JsonRecord, asked: number, waiting: boolean, taking: boolean, error: string,
   *   plan: JsonRecord | null, planFor: number | null, planAsked: number, given: JsonRecord, own: boolean }} Draft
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
  /** Whether a card is for choices open outside a level, rather than for the next level. @param {JsonRecord} offer */
  function betweenLevels(offer) {
    return offer.stage === 'between_levels';
  }
  /** What tells a character's cards apart: the level, or that there is none. @param {JsonRecord} offer @returns {string | number} */
  function cardOf(offer) {
    return betweenLevels(offer) ? offer.stage : offer.next_level;
  }
  /** @param {string} sessionId @param {JsonRecord} offer */
  function draftKey(sessionId, offer) {
    return JSON.stringify([sessionId, offer.character, cardOf(offer)]);
  }
  /** The page's answers for this card, kept while the session is open. @param {string} sessionId @param {JsonRecord} offer @returns {Draft} */
  function draftOf(sessionId, offer) {
    const key = draftKey(sessionId, offer);
    /** @type {Draft | undefined} */
    let draft = state.levelUpDrafts.get(key);
    if (!draft) {
      draft = {
        picks: record(offer.picks),
        card: offer,
        asked: 0,
        waiting: false,
        taking: false,
        error: '',
        plan: null,
        planFor: null,
        planAsked: 0,
        given: {},
        own: ownLevel(offer) || betweenLevels(offer),
      };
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
      (choice.level == null ? '' : ` data-lu-level="${escapeHtml(choice.level)}"`) +
      (value === undefined ? '' : ` data-lu-value="${escapeHtml(value)}"`)
    );
  }
  /** The options that can't be taken now, folded away with the Ruleset's reasons. @param {JsonRecord} card @param {JsonRecord} choice */
  function lockedMarkup(card, choice) {
    const locked = records(choice.options).filter((option) => option.available === false);
    if (!locked.length) return '';
    const what = locked.length === 1 ? '1 option' : `${locked.length} options`;
    return (
      `<details class="lu-locked" data-disclosure-key="${escapeHtml(`level-up-locked-${card.character}-${choice.level ?? ''}-${choiceKey(choice)}`)}">` +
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
      [pickedWith(option) && `With ${pickedWith(option)}.`, option.detail || spells[option.id]]
        .map((/** @type {unknown} */ part) => String(part || '').trim())
        .filter(Boolean)
        .join(' ');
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
      if (choice.asks) {
        const left =
          least === 1
            ? 'only 1 is left on this list, so take that one'
            : `only ${least} are left on this list, so take them all`;
        body = `<p class="lu-note">The rules give ${escapeHtml(choice.asks)} here, but ${left}.</p>${body}`;
      }
      const taken = chosenIds(answer).length;
      if (!least && !taken && !betweenLevels(card)) progress = 'Optional';
      else progress = `${taken} of ${least && least !== most ? `${least} to ${most}` : most}`;
    } else if (choice.pick === 'allocate') {
      body = `<p class="lu-note">Points to place: ${escapeHtml(choice.points)}.</p>${body}`;
    }
    const open = missing || (betweenLevels(card) && !chosenIds(answer).length);
    return (
      `<div class="lu-section"><div class="lu-section-head"><b>${escapeHtml(choice.label)}</b>` +
      `<span class="lu-state ${open ? 'need' : 'done'}">${escapeHtml(progress)}</span></div>` +
      `${choice.level == null ? '' : '<p class="lu-note">Choose this one yourself.</p>'}` +
      `${body}${lockedMarkup(card, choice)}</div>`
    );
  }
  /** What the level gives, as the Ruleset's own summary has it. @param {JsonRecord} card */
  function givesMarkup(card) {
    const rows = records(card.gives).filter((row) => row.value !== card.name);
    if (!rows.length || betweenLevels(card)) return '';
    return (
      '<div class="lu-section lu-gives"><div class="lu-section-head"><b>What this level gives</b></div><dl>' +
      rows.map((row) => `<dt>${escapeHtml(row.label)}</dt><dd>${escapeHtml(row.value)}</dd>`).join('') +
      '</dl></div>'
    );
  }
  /**
   * @param {string} sessionId @param {JsonRecord} offer @param {string} kicker @param {string} aside
   * @param {string} body @param {{ busy: boolean, choicePending: boolean }} [held] kept for a redraw
   * @param {number} [reached] the level the card goes up to, when that isn't the next one
   */
  function shell(sessionId, offer, kicker, aside, body, held, reached) {
    const between = betweenLevels(offer);
    const levels = between ? '' : `: level ${offer.level} → ${reached ?? offer.next_level}`;
    return (
      `<section class="level-up-card" data-chronology-key="${escapeHtml(`level-up-${offer.character}-${cardOf(offer)}`)}" ` +
      `data-level-up-card="${escapeHtml(offer.character)}" data-level-up-key="${escapeHtml(draftKey(sessionId, offer))}" ` +
      (held ? `data-busy="${held.busy}" data-choice-pending="${held.choicePending}" ` : '') +
      `aria-label="${escapeHtml(between ? `Choices to make for ${offer.name}` : `Level up ${offer.name}`)}">` +
      `<div class="level-up-kicker">✦ ${escapeHtml(kicker)}</div>` +
      `<div class="level-up-head"><h3>${escapeHtml(`${offer.name}${levels}`)}</h3>` +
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
  /**
   * A card the story doesn't wait for stays folded until the player opens it: a companion's, and any
   * outside a level.
   * @param {JsonRecord} offer @param {string} body
   */
  function folded(offer, body) {
    if (ownLevel(offer) && !betweenLevels(offer)) return body;
    const key = escapeHtml(`level-up-choose-${offer.character}-${cardOf(offer)}`);
    const several = Number(offer.earned_level) > Number(offer.next_level);
    const labels = records(offer.choices).map((choice) => choice.label);
    const what = betweenLevels(offer)
      ? labels.join(', ')
      : several
        ? `what levels ${offer.next_level} to ${offer.earned_level} give ${offer.name}`
        : `what level ${offer.next_level} gives ${offer.name}`;
    return (
      `<details class="lu-companion" data-disclosure-key="${key}">` +
      `<summary>Choose ${escapeHtml(what)}</summary>${body}</details>`
    );
  }
  /** @param {string} note @param {string} buttons */
  function footerMarkup(note, buttons) {
    return `<div class="lu-footer"><p>${escapeHtml(note)}</p>${buttons}</div>`;
  }
  /** @param {unknown} names @returns {string} */
  function listed(names) {
    return Array.isArray(names) ? names.join(', ') : '';
  }
  /** A level's choices that are the player's to answer, each knowing its level. @param {JsonRecord} level */
  function yoursOf(level) {
    return records(level.yours).map((choice) => ({ ...choice, level: level.next_level }));
  }
  /** Where the options picked for a choice come from, when the Ruleset didn't recommend them. @param {JsonRecord} choice */
  function whyThese(choice) {
    if (choice.from === 'last_resort') return ' <small>Nothing better is left</small>';
    if (choice.from !== 'only') return '';
    const several = Array.isArray(choice.options) && choice.options.length > 1;
    return ` <small>${several ? 'These are the only ones left' : 'This is the only one left'}</small>`;
  }
  /**
   * One recommended level: each choice with what is picked, the ones left to the player, and what the
   * level gives.
   * @param {JsonRecord} card @param {JsonRecord} level @param {JsonRecord} given the player's answers
   */
  function recommendedLevelMarkup(card, level, given) {
    const rows = records(level.gives).filter((row) => row.value !== card.name);
    const key = escapeHtml(`level-up-gives-${card.character}-${level.next_level}`);
    return (
      `<div class="lu-section lu-gives"><div class="lu-section-head"><b>Level ${escapeHtml(level.next_level)}</b></div><dl>` +
      records(level.choices)
        .filter((choice) => choice.from !== 'player')
        .map(
          (choice) =>
            `<dt>${escapeHtml(choice.label)}</dt><dd>${escapeHtml(listed(choice.options))}${whyThese(choice)}</dd>`,
        )
        .join('') +
      '</dl>' +
      yoursOf(level)
        .map((choice) => choiceMarkup(card, choice, answerOf(given, choice), !answered(level, choice)))
        .join('') +
      (rows.length
        ? `<details class="lu-locked" data-disclosure-key="${key}"><summary>What this level gives</summary><dl>` +
          rows.map((row) => `<dt>${escapeHtml(row.label)}</dt><dd>${escapeHtml(row.value)}</dd>`).join('') +
          '</dl></details>'
        : '') +
      '</div>'
    );
  }
  /** Whether a level has a whole answer to one of the player's choices. @param {JsonRecord} level @param {JsonRecord} choice */
  function answered(level, choice) {
    return records(level.choices).some((item) => item.from === 'player' && item.key === choiceKey(choice));
  }
  /** The level the plan stops at: what it has, and what it still needs. @param {Draft} draft @param {JsonRecord} left */
  function leftMarkup(draft, left) {
    if (!left.next_level) return '';
    const refused = left.refused
      ? `<p class="lu-note">Level ${escapeHtml(`${left.next_level} can't be taken like this: ${left.refused}`)}</p>`
      : '';
    return recommendedLevelMarkup(draft.card, left, record(draft.given[left.next_level])) + refused;
  }
  /**
   * Whether a plan has something to show: a level it answers, or one that only waits for the player.
   * @param {JsonRecord | null} plan
   */
  function planned(plan) {
    const left = record(plan?.left);
    return records(plan?.levels).length > 0 || (records(left.yours).length > 0 && !left.refused);
  }
  /**
   * A companion's waiting levels with the recommended choices, all taken by one button.
   * @param {Draft} draft @param {JsonRecord} plan @param {string} held why the button is closed, if it is
   */
  function recommendedMarkup(draft, plan, held) {
    const levels = records(plan.levels);
    const left = record(plan.left);
    const waits = yoursOf(left).some((choice) => !answered(left, choice));
    const reason = !levels.length
      ? 'Make each needed choice first.'
      : waits
        ? `This applies at once. Level ${left.next_level} waits for your choice.`
        : 'This applies at once.';
    return (
      '<p class="lu-note">These are the choices the rules recommend. Nothing is taken until you press the button.</p>' +
      levels.map((level) => recommendedLevelMarkup(draft.card, level, record(draft.given[level.next_level]))).join('') +
      leftMarkup(draft, left) +
      footerMarkup(
        held || reason,
        '<button type="button" class="btn btn-secondary" data-level-up-own>Choose myself</button>' +
          `<button type="button" class="btn btn-primary" data-level-up-take` +
          `${held || draft.waiting || !levels.length ? ' disabled' : ''}>` +
          `Level up to ${escapeHtml(levels.at(-1)?.next_level ?? left.next_level)}</button>`,
      )
    );
  }
  /**
   * One card: the choices open now, what the level gives, and the button that takes it.
   * @param {string} sessionId @param {JsonRecord} offer
   * @param {{ busy?: boolean, choicePending?: boolean }} [held] what keeps the button closed
   */
  function levelUpCardMarkup(sessionId, offer, { busy = false, choicePending = false } = {}) {
    if (offer.old_rules) return oldRulesMarkup(sessionId, offer);
    const between = betweenLevels(offer);
    const starting = Boolean(pendingCampaignStart(sessionId));
    const last = Number(offer.earned_level) > Number(offer.next_level) ? ` of ${offer.earned_level}` : '';
    const kicker = between
      ? 'Choices to make'
      : starting
        ? `Starting level ${offer.next_level}${last}`
        : `Level ${offer.next_level}${last} earned`;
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
    const held = choicePending
      ? 'Answer the question that is waiting first.'
      : busy
        ? `Sylvia is responding. You can ${between ? 'choose' : 'level up'} when the reply ends.`
        : draft.taking
          ? between
            ? 'Saving your choices…'
            : 'Taking the level…'
          : '';
    const error = draft.error ? `<p class="lu-error" role="alert">${escapeHtml(draft.error)}</p>` : '';
    if (!draft.own) {
      const body = draft.plan
        ? recommendedMarkup(draft, draft.plan, held)
        : '<p class="lu-note" role="status">Reading the recommended choices…</p>';
      const reached = records(draft.plan?.levels).at(-1)?.next_level;
      const aside = draft.plan ? 'Recommended choices' : '';
      return shell(sessionId, card, kicker, aside, error + folded(offer, body), { busy, choicePending }, reached);
    }
    const rest = choices.some((choice) => chosenIds(answerOf(draft.picks, choice)).length < countOf(choice)[1]);
    const reason =
      held ||
      (between && !card.refused
        ? card.ready !== true && !draft.waiting
          ? 'Choose now, or play on and come back to this later.'
          : rest
            ? 'This applies at once. You can choose the rest later.'
            : 'This applies at once.'
        : card.ready === true || draft.waiting
          ? starting && ownLevel(offer)
            ? 'This applies at once. The adventure starts after your last starting level.'
            : 'This applies at once.'
          : card.refused || card.reason || 'Make each needed choice first.');
    const recommended = planned(draft.plan)
      ? '<button type="button" class="btn btn-secondary" data-level-up-recommended>Recommended choices</button>'
      : '';
    const filled = records(record(draft.plan?.left).choices).some((choice) => choice.from !== 'default');
    return shell(
      sessionId,
      card,
      kicker,
      String(led?.label || ''),
      folded(
        offer,
        (!recommended && filled
          ? '<p class="lu-note">The recommended choices are filled in. The rest is yours.</p>'
          : '') +
          choices
            .map((choice) =>
              choiceMarkup(card, choice, answerOf(draft.picks, choice), missing.includes(choiceKey(choice))),
            )
            .join('') +
          givesMarkup(card) +
          error +
          footerMarkup(
            reason,
            `${recommended}<button type="button" class="btn btn-primary" data-level-up-take` +
              `${held || !ready ? ' disabled' : ''}>${between ? 'Save these choices' : `Level up to ${escapeHtml(target)}`}</button>`,
          ),
      ),
      { busy, choicePending },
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
      (offer) => typeof offer.character === 'string' && (betweenLevels(offer) || Number.isInteger(offer.next_level)),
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
    const first = pendingCampaignStart(sessionId) ? own.find((offer) => offer.open && !betweenLevels(offer)) : null;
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
  /** The story's level-up offers. */
  function levelUpOffers() {
    return records(state.displayHistory?.context?.level_up_offers);
  }
  /** @param {CardElement} element @returns {JsonRecord | undefined} the story's offer this card shows */
  function offerOf(element) {
    return levelUpOffers().find((offer) => draftKey(state.activeSessionId || '', offer) === element.dataset.levelUpKey);
  }
  /** Draw this card again from its draft, keeping the keyboard's place. @param {CardElement} container @param {string} key */
  function redraw(container, key) {
    const card = Array.from(container.querySelectorAll('[data-level-up-card]')).find(
      (item) => item.dataset.levelUpKey === key,
    );
    const offer = card && offerOf(card);
    if (!card || !offer) return;
    const template = document.createElement('template');
    template.innerHTML = levelUpCardMarkup(state.activeSessionId || '', offer, {
      busy: card.dataset.busy === 'true',
      choicePending: card.dataset.choicePending === 'true',
    });
    const next = template.content.firstElementChild;
    if (!next) return;
    const focused = /** @type {HTMLInputElement | null} */ (
      card.contains(document.activeElement) ? document.activeElement : null
    );
    const place = focused ? { ...focused.dataset } : null;
    const fold = focused?.matches('summary') ? focused.parentElement?.dataset.disclosureKey : null;
    const caret = focused?.matches('input') ? focused.selectionStart : null;
    const open = Array.from(card.querySelectorAll('details')).filter((item) => item.open);
    const disclosed = open.map((item) => item.dataset.disclosureKey);
    card.innerHTML = next.innerHTML;
    card.querySelectorAll('details').forEach((item) => {
      item.open = disclosed.includes(item.dataset.disclosureKey);
    });
    if (place) {
      const names = [
        'luPick',
        'luText',
        'luSlot',
        'luValue',
        'luLevel',
        'levelUpTake',
        'levelUpOwn',
        'levelUpRecommended',
      ];
      const summaries = Array.from(card.querySelectorAll('summary'));
      // A button that is gone leaves the keyboard on the companion's card.
      const again =
        (fold && summaries.find((item) => item.parentElement?.dataset.disclosureKey === fold)) ||
        Array.from(card.querySelectorAll('button, input, select')).find((item) =>
          names.every((name) => item.dataset[name] === place[name]),
        ) ||
        card.querySelector('.lu-companion > summary');
      again?.focus({ preventScroll: true });
      if (again && caret != null) /** @type {any} */ (again).setSelectionRange(caret, caret);
    }
    // The page's own redraw rebuilds the story from the drafts; its cached markup is stale now.
    delete container.dataset.chronologyHtml;
    forgetDrawnMarkup(card);
    readWhenOpened(container, card);
  }
  /**
   * Ask the owner what the draft's answers leave open. Only the latest question's answer counts.
   * @param {CardElement} container @param {string} key @param {Draft} draft @returns {Promise<boolean>} whether it was
   */
  async function ask(container, key, draft) {
    const question = ++draft.asked;
    draft.waiting = true;
    try {
      const card = await state.bridge.character_offer(
        state.activeCampaignId,
        draft.card.character,
        draft.picks,
        false,
        betweenLevels(draft.card),
      );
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
  /** Read a companion's recommended choices when the player opens the card. @param {CardElement} container @param {CardElement} card */
  function readWhenOpened(container, card) {
    const key = String(card.dataset.levelUpKey);
    /** @type {Draft | undefined} */
    const draft = state.levelUpDrafts.get(key);
    const revision = offerOf(card)?.campaign_revision;
    const folds = card.querySelector('.lu-companion');
    if (!draft || draft.own || !folds) return;
    const read = () => {
      if (!folds.open || draft.own || draft.taking || draft.planFor === revision) return;
      draft.planFor = revision;
      void askRecommended(container, key, draft);
    };
    folds.ontoggle = read;
    read();
  }
  /**
   * Read every level waiting for a companion with the recommended choices. Rules that recommend
   * nothing, or a level that needs the player first, leave the card to the player.
   * @param {CardElement} container @param {string} key @param {Draft} draft
   */
  async function askRecommended(container, key, draft) {
    const question = ++draft.planAsked;
    draft.waiting = true;
    try {
      const plan = await readPlan(draft);
      if (question !== draft.planAsked) return;
      draft.waiting = false;
      showPlan(draft, plan);
      if (!planned(plan)) {
        draft.own = true;
        const left = record(plan.left);
        // Its own answers, when the player gave some, stay.
        if (left.next_level && !draft.asked) {
          draft.picks = record(left.picks);
          await ask(container, key, draft);
        }
      }
    } catch (error) {
      if (question !== draft.planAsked) return;
      draft.waiting = false;
      draft.own = true;
      draft.error = friendlyCommandError('Sylvia could not read the recommended choices', error);
    } finally {
      if (question === draft.planAsked) redraw(container, key);
    }
  }
  /** @param {Draft} draft @returns {Promise<JsonRecord>} every waiting level, with the player's answers on them */
  function readPlan(draft) {
    return state.bridge.character_offer(state.activeCampaignId, draft.card.character, draft.given, true);
  }
  /** Show `plan`, and keep the player's answers that still stand in it. @param {Draft} draft @param {JsonRecord} plan */
  function showPlan(draft, plan) {
    draft.plan = plan;
    /** @type {JsonRecord} */
    const given = {};
    for (const level of [...records(plan.levels), record(plan.left)]) {
      for (const choice of yoursOf(level)) {
        const answer = answerOf(record(level.picks), choice);
        if (answer !== undefined) given[level.next_level] = withAnswer(record(given[level.next_level]), choice, answer);
      }
    }
    draft.given = given;
  }
  /**
   * Whether the rules still recommend what the card shows; if not, the card shows what they do now.
   * @param {Draft} draft
   */
  async function planStands(draft) {
    const plan = await readPlan(draft);
    const stands = JSON.stringify(plan.levels) === JSON.stringify(draft.plan?.levels);
    showPlan(draft, plan);
    if (!stands) {
      draft.own = !planned(plan);
      draft.error = 'The game has moved on, so these choices have changed. Look them over, then press again.';
    }
    return stands;
  }
  /**
   * The card of one recommended level as the game stands now, with exactly the choices shown.
   * @param {Draft} draft @param {JsonRecord} level @returns {Promise<JsonRecord | null>}
   */
  async function recommendedCard(draft, level) {
    const card = await state.bridge.character_offer(state.activeCampaignId, draft.card.character, level.picks);
    const asShown = card.next_level === level.next_level && JSON.stringify(card.picks) === JSON.stringify(level.picks);
    return asShown ? card : null;
  }
  /**
   * Take one level: the Ruleset's action, with exactly the answers on `card`.
   * @param {ReturnType<typeof selectedActivity>} activity @param {JsonRecord} card
   * @returns {Promise<string>} the action's id, or '' when it wasn't sent
   */
  async function takeLevel(activity, card) {
    if (!selectedActivityMatches(activity) || selectedSessionIsWorking()) return '';
    const command = {
      campaign_id: state.activeCampaignId,
      session_id: state.activeSessionId,
      operation_id: `level-up-${crypto.randomUUID()}`,
      expected_revision: card.campaign_revision,
      source: { kind: 'level_up' },
      selection: {
        character: card.character,
        picks: card.picks,
        ...(betweenLevels(card) && { between_levels: true }),
      },
    };
    const proposal = await state.bridge.preview_player_action(command);
    if (!selectedActivityMatches(activity) || !(await confirmPlayerAction(proposal))) return '';
    if (!selectedActivityMatches(activity) || selectedSessionIsWorking()) return '';
    await state.bridge.execute_player_action({ ...command, confirmation: proposal.confirmation });
    return command.operation_id;
  }
  /**
   * Take what the card shows: the level with the player's answers, or a companion's recommended
   * levels one after the other. A refusal is shown on the card, and the answers stay.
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
    let level = draft.card.next_level;
    try {
      if (draft.own) {
        // The game may have moved since the card was drawn: read it again, at its revision now.
        if ((await ask(container, key, draft)) && draft.card.ready === true)
          taken = await takeLevel(activity, draft.card);
      } else {
        redraw(container, key);
        for (const next of (await planStands(draft)) ? records(draft.plan?.levels) : []) {
          const card = await recommendedCard(draft, next);
          const action = card?.ready === true ? await takeLevel(activity, card) : '';
          if (!action) {
            draft.error = card?.refused || card?.reason || `Level ${next.next_level} was not taken.`;
            break;
          }
          taken = action;
          level = next.next_level;
        }
      }
    } catch (error) {
      draft.error = friendlyCommandError(
        betweenLevels(draft.card) ? 'Your choices were not saved' : 'The level was not taken',
        error,
      );
    } finally {
      draft.taking = false;
      if (!taken) redraw(container, key);
    }
    if (!taken) return;
    state.levelUpDrafts.delete(key);
    const saved = betweenLevels(draft.card)
      ? `${draft.card.name}'s choices are saved`
      : `${draft.card.name} is level ${level}`;
    selectedStatus(activity, saved);
    if (!selectedActivityMatches(activity)) return;
    // A start that waits for this level runs the opening as the story is drawn again.
    const starting = Boolean(pendingCampaignStart(sessionId));
    try {
      await refreshSelectedCampaign();
    } catch {
      const what = betweenLevels(draft.card) ? saved : 'The level is saved';
      selectedStatus(activity, `${what}; refresh the campaign display`);
    }
    if (draft.error) tellOnNextCard(container, sessionId, draft);
    if (!starting) await respondToPlayerAction(campaignId, sessionId, taken);
  }
  /** Say why the levels stopped on the character's card for the next one. @param {CardElement} container @param {string} sessionId @param {Draft} draft */
  function tellOnNextCard(container, sessionId, draft) {
    const offer = levelUpOffers().find((item) => item.character === draft.card.character);
    if (!offer) return;
    draftOf(sessionId, offer).error = draft.error;
    redraw(container, draftKey(sessionId, offer));
  }

  /** Wire the level-up cards and the jump back to one scrolled past. @param {CardElement} container */
  function wireLevelUpCards(container) {
    container.querySelectorAll('[data-level-up-card]').forEach((card) => {
      const key = card.dataset.levelUpKey;
      const offer = offerOf(card);
      /** @type {Draft | undefined} */
      const draft = state.levelUpDrafts.get(key);
      // Where a control's answer goes: the card's own choice, or the player's on a recommended level.
      const placeOf = (/** @type {{ dataset: Record<string, string> }} */ field, /** @type {string} */ name) => {
        if (!draft) return undefined;
        const level = field.dataset.luLevel;
        const plan = [...records(draft.plan?.levels), record(draft.plan?.left)];
        const choices = level
          ? records(plan.find((item) => String(item.next_level) === level)?.yours)
          : records(draft.card.choices);
        const choice = choices.find((item) => choiceKey(item) === name);
        if (!choice) return undefined;
        const picks = level ? record(draft.given[level]) : draft.picks;
        return {
          choice,
          answer: answerOf(picks, choice),
          put: (/** @type {unknown} */ answer) => {
            const next = withAnswer(picks, choice, answer);
            if (level) draft.given = { ...draft.given, [level]: next };
            else draft.picks = next;
            draft.waiting = true;
          },
          ask: () => void (level ? askRecommended(container, key, draft) : ask(container, key, draft)),
        };
      };
      replaceClickHandler(card, (/** @type {MouseEvent} */ event) => {
        const target = /** @type {CardElement | null} */ (
          /** @type {HTMLElement} */ (event.target).closest(
            '[data-lu-pick],[data-level-up-take],[data-level-up-update],[data-level-up-own],[data-level-up-recommended]',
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
        if (target.matches('[data-level-up-own],[data-level-up-recommended]')) {
          draft.own = target.matches('[data-level-up-own]');
          draft.error = '';
          redraw(container, key);
          return;
        }
        const place = placeOf(target, target.dataset.luPick);
        if (!place) return;
        place.put(pressed(place.choice, place.answer, target.dataset.luValue));
        draft.error = '';
        place.ask();
        redraw(container, key);
      });
      card.onchange = (event) => {
        const field = /** @type {HTMLSelectElement} */ (event.target);
        const place = field.dataset.luSlot ? placeOf(/** @type {any} */ (field), field.dataset.luSlot) : undefined;
        if (!draft || draft.taking || !place) return;
        const slots = without(record(place.answer), String(field.dataset.luValue));
        const value = field.value === '' ? undefined : place.choice.values[Number(field.value)];
        place.put(value === undefined ? slots : { ...slots, [String(field.dataset.luValue)]: value });
        place.ask();
        redraw(container, key);
      };
      card.oninput = (event) => {
        const field = /** @type {HTMLInputElement} */ (event.target);
        const place = field.dataset.luText ? placeOf(/** @type {any} */ (field), field.dataset.luText) : undefined;
        if (!draft || draft.taking || !place) return;
        place.put(field.value);
        // An answer still under way is about the text before this key.
        const counted = field.dataset.luLevel ? 'planAsked' : 'asked';
        const typed = ++draft[counted];
        const button = /** @type {any} */ (card.querySelector('[data-level-up-take]'));
        if (button) button.disabled = true;
        setTimeout(() => {
          if (draft[counted] === typed) place.ask();
        }, TYPING_PAUSE_MS);
      };
      if (!draft || !offer?.open || draft.taking) return;
      readWhenOpened(container, card);
      // The campaign moved on since these answers were read: read them again.
      if (!draft.waiting && draft.card.campaign_revision !== offer.campaign_revision) void ask(container, key, draft);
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

  // ---- Opening the card from a control ----
  /**
   * Show the card with the choices `character` still has open, unfolded and with its summary focused. A
   * level that is due asks for them too, so its card stands in. False when the story has neither.
   * @param {string} character
   */
  function openChoicesCard(character) {
    const cards = /** @type {NodeListOf<CardElement>} */ (document.querySelectorAll('[data-level-up-card]'));
    const theirs = Array.from(cards).filter((card) => offerOf(card)?.character === character);
    const card = theirs.find((item) => betweenLevels(/** @type {JsonRecord} */ (offerOf(item)))) || theirs[0];
    if (!card) return false;
    revealStory();
    const folds = card.querySelector('details');
    if (folds) folds.open = true;
    card.scrollIntoView({ block: 'start', behavior: 'smooth' });
    folds?.querySelector('summary')?.focus({ preventScroll: true });
    return true;
  }

  // ---- Public API ----
  window.SylviaLevelUpCard = {
    openChoicesCard,
    levelUpJumpMarkup,
    wireLevelUpCards,
    withLevelUpCards,
  };
})();
