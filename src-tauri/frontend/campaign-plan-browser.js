// @ts-check
/* Public Plan browsing; the Interview owns selection, persistence and Continue. */
(() => {
  'use strict';

  /**
   * A Campaign Plan as the creation catalog lists it.
   * @typedef {object} CampaignPlan
   * @property {string} id
   * @property {string} title
   * @property {string} [summary]
   * @property {{ pitch?: string }} [starter]  only on a Plan that offers itself to a new player
   * @property {boolean} [reusable]
   * @property {{ format?: string, acts?: number, protagonist?: string, recommended_level?: string }} [browsing]
   * @property {number} [starting_level]  where the owner could read it from the Plan
   * @property {number} [maximum_level]  the same, when the party can rise above its first level
   * @property {{ player_character?: { mode?: string } }} [starting_party]
   */
  /**
   * @typedef {object} PlanBrowserView
   * @property {CampaignPlan[]} plans
   * @property {string} selectedId
   * @property {string} contextKey  a change clears the filters
   */

  /** @param {CampaignPlan} plan */
  function formatKey(plan) {
    const info = plan.browsing || {};
    if (info.format === 'Combat scenario') return 'combat';
    if (info.format === 'One-shot') return 'one-shot';
    return [2, 3, 6].includes(info.acts ?? 0) ? String(info.acts) : '';
  }

  /**
   * The Plans in the order they came, those marked as a first adventure ahead of the rest.
   * @param {CampaignPlan[]} plans
   */
  function startersFirst(plans) {
    return [...plans.filter((plan) => plan.starter), ...plans.filter((plan) => !plan.starter)];
  }

  /**
   * @param {CampaignPlan[]} plans
   * @param {string} search
   * @param {string} format
   */
  function matchingPlans(plans, search, format) {
    const needle = search.trim().toLocaleLowerCase();
    return startersFirst(plans).filter(
      (plan) =>
        (!format || formatKey(plan) === format) &&
        `${plan.title || ''} ${plan.starter?.pitch || ''} ${plan.summary || ''}`.toLocaleLowerCase().includes(needle),
    );
  }

  /** @param {CampaignPlan} plan */
  function characterLabel(plan) {
    if (plan.starting_party?.player_character?.mode !== 'fixed') return 'Your own character';
    return plan.browsing?.protagonist ? `Play as ${plan.browsing.protagonist}` : 'Fixed protagonist';
  }

  /**
   * The level an adventure is written for, "level 2", or the levels a longer one spans, "levels 1–12". It
   * is the Plan's public level, or the levels the owner read from the Plan; '' when neither says.
   * It describes the adventure, not the characters, who may have levels still to choose.
   * @param {CampaignPlan | null | undefined} plan
   */
  function writtenFor(plan) {
    const told = plan?.browsing?.recommended_level || '';
    if (told && !Number(told)) return `levels ${told}`;
    const level = Number(plan?.starting_level ?? told);
    if (!Number.isInteger(level) || level <= 0) return '';
    const highest = Number(plan?.maximum_level);
    return highest > level ? `levels ${level}–${highest}` : `level ${level}`;
  }

  /**
   * The same as numbers, for a sentence: [2], or [1, 12] for a span; [] when the Plan doesn't say.
   * @param {CampaignPlan | null | undefined} plan
   * @returns {number[]}
   */
  function writtenForLevels(plan) {
    return (writtenFor(plan).match(/^levels? (\d+)(?:\s*[–-]\s*(\d+))?/) || []).slice(1).filter(Boolean).map(Number);
  }

  /**
   * "Saved", or "Saved copy N" when other saved Plans in the list share the title (the Interview's rule).
   * @param {CampaignPlan} plan
   * @param {CampaignPlan[]} plans
   */
  function savedLabel(plan, plans) {
    const sameTitle = plans.filter((item) => item.reusable && item.title === plan.title);
    const index = sameTitle.findIndex((item) => item.id === plan.id);
    return sameTitle.length > 1 && index > 0 ? `Saved copy ${index + 1}` : 'Saved';
  }

  /**
   * @param {HTMLElement} root
   * @param {(planId: string) => void} onSelect
   */
  function create(root, onSelect) {
    root.classList.add('plan-browser');
    root.innerHTML = `<div class="plan-browser-filters">
      <label>Search plans<input type="search" data-plan-search placeholder="Title or premise"></label>
      <label>Length<select data-plan-format><option value="">All lengths</option>
        <option value="combat">Combat</option><option value="one-shot">One-shot</option>
        <option value="2">Two acts</option><option value="3">Three acts</option>
        <option value="6">Six acts</option></select></label></div>
      <p class="construction-summary" data-plan-count aria-live="polite"></p>
      <div class="plan-browser-content"><div class="plan-browser-list" data-plan-list
        role="group" aria-label="Compatible Campaign Plans"></div>
      <div class="plan-browser-detail" data-plan-detail aria-live="polite"></div></div>`;
    const search = /** @type {HTMLInputElement} */ (root.querySelector('[data-plan-search]'));
    const format = /** @type {HTMLSelectElement} */ (root.querySelector('[data-plan-format]'));
    const list = /** @type {HTMLElement} */ (root.querySelector('[data-plan-list]'));
    const detail = /** @type {HTMLElement} */ (root.querySelector('[data-plan-detail]'));
    const count = /** @type {HTMLElement} */ (root.querySelector('[data-plan-count]'));
    /** @type {PlanBrowserView} */
    let current = { plans: [], selectedId: '', contextKey: '' };

    /**
     * @template {keyof HTMLElementTagNameMap} K
     * @param {Element} parent
     * @param {K} tag
     * @param {string} value
     * @returns {HTMLElementTagNameMap[K]}
     */
    function text(parent, tag, value, className = '') {
      const child = document.createElement(tag);
      child.className = className;
      child.textContent = value;
      parent.appendChild(child);
      return child;
    }

    function render() {
      const shown = matchingPlans(current.plans, search.value, format.value);
      const selected = current.plans.find((plan) => plan.id === current.selectedId);
      const focused = document.activeElement?.dataset.planChoice;
      list.replaceChildren();
      detail.replaceChildren();
      count.textContent = `${shown.length} of ${current.plans.length} plans`;
      for (const plan of shown) {
        const choice = text(list, 'button', '', 'plan-browser-choice');
        choice.type = 'button';
        choice.dataset.planChoice = plan.id;
        choice.setAttribute('aria-pressed', String(plan.id === current.selectedId));
        text(choice, 'span', plan.title, 'plan-browser-title');
        if (plan.starter) text(choice, 'span', 'Good first adventure', 'plan-browser-starter');
        text(
          choice,
          'span',
          [plan.browsing?.format, characterLabel(plan)].filter(Boolean).join(' · '),
          'plan-browser-meta',
        );
        const pitch = plan.starter?.pitch || plan.summary;
        if (pitch) text(choice, 'span', pitch, 'plan-browser-pitch');
        if (plan.reusable) {
          text(choice, 'span', savedLabel(plan, current.plans), 'plan-browser-meta');
        }
        choice.addEventListener('click', () => onSelect(plan.id));
        if (focused === plan.id) choice.focus();
      }
      if (!shown.length) {
        text(
          list,
          'p',
          current.plans.length
            ? 'No matching plans. Try another search or length.'
            : 'No compatible plans. Go Back to change the Setting, or create a new Plan.',
        );
      }
      if (!selected) {
        text(detail, 'p', 'Choose a plan to see its details. Continue will confirm your choice.');
        return;
      }
      text(detail, 'h3', selected.title);
      text(
        detail,
        'p',
        [selected.browsing?.format, writtenFor(selected).replace(/^l/, 'L')].filter(Boolean).join(' · '),
        'plan-browser-meta',
      );
      if (selected.summary) text(detail, 'p', selected.summary);
      text(detail, 'p', characterLabel(selected));
      if (!shown.some((plan) => plan.id === selected.id)) {
        text(detail, 'p', 'Your selected plan is hidden by the current filters.', 'plan-browser-meta');
        const reveal = text(detail, 'button', 'Show selected plan', 'btn btn-secondary btn-sm');
        reveal.type = 'button';
        reveal.addEventListener('click', () => {
          search.value = '';
          format.value = '';
          render();
          [...list.children].find((child) => child.dataset.planChoice === selected.id)?.focus();
        });
      }
    }
    search.addEventListener('input', render);
    format.addEventListener('change', render);
    return {
      /** @param {PlanBrowserView} next */
      update(next) {
        if (next.contextKey !== current.contextKey) {
          search.value = '';
          format.value = '';
        }
        current = { ...next };
        render();
      },
    };
  }

  const api = { create, matchingPlans, characterLabel, writtenFor, writtenForLevels };
  if (typeof module !== 'undefined' && module.exports) module.exports = api;
  if (typeof window !== 'undefined') window.SylviaPlanBrowser = api;
})();
