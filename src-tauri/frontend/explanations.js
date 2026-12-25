// @ts-check
/* Sylvia GM — what a control, a condition or an item does, in the Ruleset's own words, shown beside
   the thing it explains (window.SylviaExplanations). The page holds no such text of its own: a thing
   the Ruleset doesn't explain keeps its name alone. */
(() => {
  'use strict';
  // ---- Imports ----
  const { state } = window.SylviaState;
  const { escapeHtml } = window.SylviaDom;
  // ---- End of imports ----

  // Long enough that crossing a row of buttons shows nothing, short enough to feel like an answer.
  const POINT_DELAY = 350;
  const GAP = 6;

  /**
   * What the Ruleset says a control, a condition or an item does: from this panel's `explanations`,
   * else from the first other panel that has it. Empty when none does.
   * @param {JsonRecord | null | undefined} surface @param {'controls' | 'conditions' | 'items'} group
   * @param {unknown} id @returns {string}
   */
  function explained(surface, group, id) {
    const key = String(id ?? '');
    for (const panel of [surface, ...(state.panelProjection?.surfaces || [])]) {
      const texts = panel?.data?.explanations?.[group];
      if (texts && typeof texts === 'object' && Object.hasOwn(texts, key) && typeof texts[key] === 'string')
        return texts[key].trim();
    }
    return '';
  }

  /**
   * What an element carries about itself: why it is off, and what it does. Without a text it is the
   * reason alone, as a tooltip. A disabled button gets no pointer events in every browser, so its
   * tooltip holds both.
   * @typedef {{ name: string, text: string, reason?: string, disabled?: boolean }} About
   */
  /** @param {About} about */
  function aboutWords({ text, reason = '', disabled = false }) {
    const both = [reason, text].filter(Boolean);
    return {
      tooltip: text && !disabled ? '' : both.join('\n'),
      spoken: both.join(' '),
      beside: Boolean(text) && !disabled,
    };
  }
  /** The same as markup, after a space. @param {About} about @returns {string} */
  function aboutMarkup(about) {
    const { tooltip, spoken, beside } = aboutWords(about);
    const attributes = [
      ['title', tooltip],
      ['aria-description', spoken],
      ['data-explain', beside && about.text],
      ['data-explain-name', beside && about.name],
      ['data-explain-reason', beside && about.reason],
    ];
    return attributes.map(([name, value]) => (value ? ` ${name}="${escapeHtml(value)}"` : '')).join('');
  }
  /** The same on a button already drawn. @param {HTMLElement} element @param {About} about */
  function describeElement(element, about) {
    const { tooltip, spoken, beside } = aboutWords(about);
    element.title = tooltip;
    element.setAttribute('aria-description', spoken);
    if (!about.text) return;
    if (beside)
      Object.assign(element.dataset, {
        explain: about.text,
        explainName: about.name,
        explainReason: about.reason || '',
      });
    else delete element.dataset.explain;
  }

  /**
   * A thing a panel names that isn't a control, such as a condition: a button that shows its
   * explanation, or its name alone when it has none.
   * @param {string} name @param {string} text @param {string} attributes its class and marks
   * @returns {string}
   */
  function explainedName(name, text, attributes) {
    return text
      ? `<button type="button" ${attributes} data-explain-press${aboutMarkup({ name, text })}>${escapeHtml(name)}</button>`
      : `<span ${attributes}>${escapeHtml(name)}</span>`;
  }

  // ---- The one explanation on screen ----
  /** @type {HTMLElement | null} */
  let bubble = null;
  /** @type {HTMLElement | null} */
  let anchor = null;
  // Which panel it is on and whose it is, so that a new drawing's Poisoned is the same one.
  let owner = '';
  let pinned = false;
  /** @type {ReturnType<typeof setTimeout> | undefined} */
  let waiting;
  /** @type {MutationObserver | null} */
  let redraws = null;

  /** @param {EventTarget | null} target @returns {HTMLElement | null} */
  function explainedAt(target) {
    return target instanceof Element ? /** @type {HTMLElement | null} */ (target.closest('[data-explain]')) : null;
  }

  /** @param {Element} element */
  function ownerOf(element) {
    const holder = element.closest('[data-panel-entity], [data-character-entity], [data-character-details]');
    const { panelEntity, characterEntity, characterDetails } =
      /** @type {HTMLElement | null} */ (holder)?.dataset || {};
    const panel = /** @type {HTMLElement | null} */ (element.closest('[data-panel-id]'))?.dataset.panelId || '';
    return JSON.stringify([panel, panelEntity || characterEntity || characterDetails || '']);
  }

  /** @param {HTMLElement} element */
  function place(element) {
    if (!bubble) return;
    const at = element.getBoundingClientRect();
    const size = bubble.getBoundingClientRect();
    const below = at.bottom + GAP;
    const top = below + size.height <= window.innerHeight - GAP ? below : Math.max(GAP, at.top - GAP - size.height);
    const left = Math.max(GAP, Math.min(at.left, window.innerWidth - GAP - size.width));
    bubble.style.top = `${top}px`;
    bubble.style.left = `${left}px`;
  }

  /** @param {HTMLElement} element @param {boolean} [stay] whether it stays until it is dismissed */
  function show(element, stay = false) {
    clearTimeout(waiting);
    if (!bubble) {
      bubble = document.createElement('div');
      bubble.className = 'panel-explanation';
      bubble.setAttribute('role', 'tooltip');
      // The explained element already carries the same words for assistive technology.
      bubble.setAttribute('aria-hidden', 'true');
      document.body.append(bubble);
    }
    const { explain = '', explainName = '', explainReason = '' } = element.dataset;
    const line = (/** @type {string} */ tag, /** @type {string} */ words) => {
      const part = document.createElement(tag);
      part.textContent = words;
      return part;
    };
    bubble.replaceChildren(
      ...(explainName ? [line('strong', explainName)] : []),
      ...(explainReason ? [line('em', explainReason)] : []),
      line('span', explain),
    );
    bubble.hidden = false;
    anchor?.removeAttribute('data-explain-open');
    anchor = element;
    owner = ownerOf(element);
    anchor.setAttribute('data-explain-open', '');
    pinned = stay;
    place(element);
    redraws ??= new MutationObserver(followRedraw);
    redraws.observe(document.body, { childList: true, subtree: true });
  }

  function hide() {
    clearTimeout(waiting);
    redraws?.disconnect();
    anchor?.removeAttribute('data-explain-open');
    anchor = null;
    pinned = false;
    if (bubble) bubble.hidden = true;
  }

  // The panels are drawn again as play goes on. An explanation being read stays with the same thing
  // in the new drawing, and goes when that thing is gone.
  function followRedraw() {
    if (!anchor || anchor.isConnected) return;
    const { explain, explainName } = anchor.dataset;
    const same = [...document.querySelectorAll('[data-explain]')].find((element) => {
      const { dataset } = /** @type {HTMLElement} */ (element);
      return dataset.explain === explain && dataset.explainName === explainName && ownerOf(element) === owner;
    });
    if (same) show(/** @type {HTMLElement} */ (same), pinned);
    else hide();
  }

  // Point at a thing, or move to it with the keyboard, to read it; press a thing that isn't a control
  // to keep it open. Pressing a control does what it does, and its explanation goes. A finger can't
  // point, so a tap on a control that only chooses (data-explain-tap) shows it too.
  let byFinger = false;
  function installExplanations() {
    document.addEventListener('pointerover', (event) => {
      if (event.pointerType === 'touch' || pinned) return;
      const element = explainedAt(event.target);
      if (!element || element === anchor) return;
      clearTimeout(waiting);
      waiting = setTimeout(() => {
        if (element.isConnected) show(element);
      }, POINT_DELAY);
    });
    document.addEventListener('pointerout', (event) => {
      const element = explainedAt(event.target);
      if (!element || pinned || element.contains(/** @type {Node | null} */ (event.relatedTarget))) return;
      clearTimeout(waiting);
      if (element === anchor && !element.matches(':focus-visible')) hide();
    });
    document.addEventListener('focusin', (event) => {
      const element = explainedAt(event.target);
      const same = anchor !== null && element?.dataset.explain === anchor.dataset.explain;
      if (element?.matches(':focus-visible')) show(element, pinned && same);
      else if (anchor && !pinned) hide();
    });
    // A new drawing takes the focused element away, and that moves the focus nowhere.
    document.addEventListener('focusout', (event) => {
      if (event.relatedTarget && explainedAt(event.target) === anchor) hide();
    });
    document.addEventListener('pointerdown', (event) => {
      byFinger = event.pointerType === 'touch';
    });
    document.addEventListener(
      'click',
      (event) => {
        const element = explainedAt(event.target);
        const wasOpen = element !== null && element === anchor && pinned;
        const stays =
          element &&
          !wasOpen &&
          (element.dataset.explainPress !== undefined || (byFinger && 'explainTap' in element.dataset));
        if (stays) show(element, true);
        else if (anchor || waiting) hide();
      },
      true,
    );
    document.addEventListener('keydown', (event) => {
      if (event.key === 'Escape') hide();
    });
    document.addEventListener('scroll', () => (anchor?.isConnected ? place(anchor) : undefined), true);
  }

  // ---- Public API ----
  window.SylviaExplanations = { aboutMarkup, describeElement, explained, explainedName, installExplanations };
})();
