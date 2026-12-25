// Browser component proof of the level-up card: the page's own card code and stylesheet, with the
// owner substituted (level_up_rules.cjs). The player picks the level's choices and takes the level;
// a refusal stays on the card, and a pill jumps back to a card scrolled past.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const { cardFor, oldRulesOffer, waitingOffer } = require('./level_up_rules.cjs');

// The one-line spell summaries a character panel carries from the Ruleset.
const SPELL_SUMMARIES = {
  bane: 'Up to three creatures subtract a d4 from attacks and saves.',
  healing_word: 'A creature you can see regains hit points, as a bonus action.',
  thunderwave: 'A wave of thunder pushes creatures away and damages them.',
};
const STORY = `
  <div class="story-card talk" data-chronology-key="talk-1"><div class="story-text"><p>The last wolf breaks and runs.
    Down the slope, the refuge's lamps are lit, and someone at the gate is already waving you in.</p></div></div>
  <div class="story-card result-card result-card-inline" data-chronology-key="award"><div class="result-card-top"><div>
    <div class="story-header">Advancement earned</div></div></div>
    <div class="result-card-row"><span class="result-card-label">Character</span><span class="result-card-value">Neri Vale</span></div>
    <div class="result-card-row"><span class="result-card-label">Eligible through level</span><span class="result-card-value">2</span></div></div>`;

async function page(browser, width) {
  const page = await browser.newPage({ viewport: { width, height: 900 } });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('http://localhost/level-up', (route) =>
    route.fulfill({
      contentType: 'text/html; charset=utf-8',
      body:
        '<html data-theme="slate"><body style="display:block;margin:0;height:auto;overflow:visible">' +
        '<div id="frame" style="height:860px;display:flex;flex-direction:column"><div id="chronology" class="chronology"></div></div>' +
        '</body></html>',
    }),
  );
  await page.goto('http://localhost/level-up');
  await page.addStyleTag({ path: path.resolve(__dirname, '../src-tauri/frontend/app.css') });
  // The owner's two answers: the card for the answers so far, and the action.
  await page.exposeFunction('ownerCard', (picks) => cardFor(picks));
  await page.addScriptTag({
    content: `
    const escapeHtml = value => String(value ?? '').replace(/[&<>"']/g, char => ({
      '&':'&amp;', '<':'&lt;', '>':'&gt;', '"':'&quot;', "'":'&#39;' })[char]);
    window.calls = [];
    window.refusal = null;
    window.opened = [];
    const activity = { sessionId: 'gm-1' };
    window.SylviaState = {
      state: { activeSessionId: 'gm-1', activeCampaignId: 'campaign-1', levelUpDrafts: new Map(),
        displayHistory: { context: { level_up_offers: [${JSON.stringify(cardFor())}] } },
        bridge: {
          character_offer: (campaign, character, picks) => window.ownerCard(JSON.parse(JSON.stringify(picks))),
          preview_player_action: async () => ({ confirmation_required: false, confirmation: 'token' }),
          execute_player_action: async (command) => {
            window.calls.push(JSON.parse(JSON.stringify(command)));
            if (window.refusal) throw window.refusal;
          },
        } },
      lateBound: (_, names) => Object.fromEntries(names.map((name) => [name, (...args) => window.late[name](...args)])),
    };
    window.late = {
      // An in-play card: no campaign is waiting to start.
      pendingCampaignStart: () => null,
      refreshSelectedCampaign: async () => { SylviaState.state.displayHistory.context.level_up_offers = []; window.render(); },
      respondToPlayerAction: async () => {},
    };
    window.SylviaDom = { $: (id) => document.getElementById(id), escapeHtml,
      friendlyCommandError: (fallback, error) => fallback + ': ' + String(error.message || error).replace(/^[a-z_]+: /, '') };
    window.SylviaSessionActivity = { selectedActivity: () => activity, selectedActivityMatches: (item) => item === activity,
      selectedSessionIsWorking: () => false, selectedStatus: (_, text) => { window.status = text; } };
    window.SylviaSettingsProviders = { openSettings: (tab) => window.opened.push(tab) };
    window.SylviaGamePanels = { confirmPlayerAction: async () => true };
    window.SylviaPanelCards = { projectedSpellSummaries: () => (${JSON.stringify(SPELL_SUMMARIES)}) };
    window.SylviaSessionView = {
      // This page draws the story without updateChronology: nothing remembers what a card was drawn from.
      forgetDrawnMarkup: () => {},
      replaceClickHandler: (element, handler) => {
        if (element.sylviaClickHandler) element.removeEventListener('click', element.sylviaClickHandler);
        element.sylviaClickHandler = handler;
        element.addEventListener('click', handler);
      },
    };
  `,
  });
  await page.addScriptTag({ content: frontendFile('level-up-card.js') });
  await page.addScriptTag({
    content: `
    window.render = ({ busy = false, choicePending = false, story = ${JSON.stringify(STORY)} } = {}) => {
      const container = document.getElementById('chronology');
      const { levelUpJumpMarkup, withLevelUpCards, wireLevelUpCards } = window.SylviaLevelUpCard;
      const messages = [{ message_id: 'talk-1', kind: 'assistant', content: {} },
        { message_id: 'award', kind: 'evidence', content: { tool_name: 'award_srd_advancement' } }];
      const cards = Array.from(new DOMParser().parseFromString(story, 'text/html').body.children, (node) => node.outerHTML);
      container.innerHTML = levelUpJumpMarkup() + withLevelUpCards(messages, cards,
        SylviaState.state.displayHistory.context.level_up_offers, { sessionId: 'gm-1', busy, choicePending }).join('');
      wireLevelUpCards(container);
    };
    window.show = (offer) => { SylviaState.state.displayHistory.context.level_up_offers = [offer]; window.render(); };
  `,
  });
  return { page, errors };
}

test('the player chooses the level on the card and takes it with one press', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({
    headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  const shots = process.env.SYLVIA_LEVEL_UP_SCREENSHOTS;
  const shot = (locator, name) =>
    shots ? locator.screenshot({ path: path.join(shots, `${name}.png`), animations: 'disabled' }) : null;
  try {
    const { page: desktop, errors } = await page(browser, 760);
    await desktop.evaluate(() => window.render());
    const card = desktop.locator('[data-level-up-card="neri"]');
    const take = card.getByRole('button', { name: 'Level up to 2', exact: true });
    const pressedNow = (name) =>
      card.locator(`button[aria-pressed="true"]`, { hasText: name }).waitFor({ state: 'visible' });
    assert.equal(await take.isDisabled(), true);
    assert.match(await card.innerText(), /2 options Neri Vale can't take now/);
    // Each spell with a summary says what it does under its name.
    assert.match(await card.getByRole('button', { name: /^Healing Word/ }).innerText(), /regains hit points/);
    await shot(card, 'level-up-card-open');

    // A pick by keyboard keeps the keyboard's place through the redraw.
    await card.getByRole('button', { name: 'Performance' }).press('Enter');
    await pressedNow('Performance');
    assert.equal(await desktop.evaluate(() => document.activeElement.textContent), 'Performance');
    await card.getByRole('button', { name: 'Persuasion' }).click();
    // A third pick past the count is ignored.
    await card.getByRole('button', { name: 'Insight' }).click();
    assert.equal(await card.getByRole('button', { name: 'Insight' }).getAttribute('aria-pressed'), 'false');
    await card.getByRole('button', { name: /^Healing Word/ }).click();
    // Replacing a spell asks for one more: the level waits for it.
    await card.getByRole('button', { name: 'Sleep', exact: true }).click();
    await card.getByText('1 of 2').waitFor();
    assert.equal(await take.isDisabled(), true);
    await card.getByRole('button', { name: /^Thunderwave/ }).click();
    await card.getByRole('button', { name: /^Roll/ }).click();
    await card.getByText('11 to 18').waitFor();
    assert.equal(await take.isEnabled(), true);
    await shot(card, 'level-up-card-ready');

    // A refusal stays on the card with its reason, and so do the answers.
    await desktop.evaluate(() => {
      window.refusal = new Error('command_rejected: Finish the fight before levelling up.');
    });
    await take.click();
    await card.getByRole('alert').waitFor();
    assert.equal(
      await card.getByRole('alert').innerText(),
      'The level was not taken: Finish the fight before levelling up.',
    );
    await pressedNow('Performance');
    await shot(card, 'level-up-card-refused');

    await desktop.evaluate(() => {
      window.refusal = null;
      window.calls.length = 0;
    });
    await take.dblclick();
    await card.waitFor({ state: 'detached' });
    const calls = await desktop.evaluate(() => window.calls);
    assert.equal(calls.length, 1, 'a double click takes the level once');
    const [{ operation_id: operation, ...command }] = calls;
    assert.match(operation, /^level-up-/);
    assert.deepEqual(command, {
      campaign_id: 'campaign-1',
      session_id: 'gm-1',
      expected_revision: 7,
      source: { kind: 'level_up' },
      selection: {
        character: 'neri',
        picks: {
          class: 'bard',
          hit_points: 'roll',
          choice: { expertise: ['performance', 'persuasion'] },
          spell_replacement: { bard: ['sleep'] },
          spell_learning: { bard_spells: ['healing_word', 'thunderwave'] },
        },
      },
      confirmation: 'token',
    });
    assert.equal(await desktop.evaluate(() => window.status), 'Neri Vale is level 2');

    // Another class drops the answers that were the bard's.
    await desktop.evaluate((offer) => window.show(offer), cardFor());
    await card.getByRole('button', { name: 'Performance' }).click();
    await card.getByRole('button', { name: /^Rogue 1/ }).click();
    await card.locator('.lu-section-head b', { hasText: 'Expertise' }).waitFor({ state: 'detached' });
    assert.equal(await card.getByRole('button', { name: 'Level up to Rogue 1', exact: true }).isEnabled(), true);
    await card.getByRole('button', { name: /^Bard 2/ }).click();
    await card.locator('.lu-section-head b', { hasText: 'Expertise' }).waitFor();
    assert.equal(await card.getByRole('button', { name: 'Performance' }).getAttribute('aria-pressed'), 'false');

    // A fight, and a campaign on earlier rules.
    await desktop.evaluate((offer) => window.show(offer), waitingOffer());
    assert.match(await card.innerText(), /Finish the fight before levelling up\./);
    assert.equal(await card.getByRole('button').count(), 0);
    await shot(card, 'level-up-card-fight');
    await desktop.evaluate((offer) => window.show(offer), oldRulesOffer());
    await shot(card, 'level-up-card-old-rules');
    await card.getByRole('button', { name: 'Update campaign rules' }).click();
    assert.deepEqual(await desktop.evaluate(() => window.opened), ['campaign-data']);

    // A card scrolled past offers a jump back to it.
    await desktop.evaluate((offer) => window.show(offer), cardFor());
    await desktop.evaluate(() => {
      const filler = Array.from(
        { length: 40 },
        (_, index) =>
          `<div class="story-card talk"><div class="story-text"><p>The road goes on, scene ${index + 1}.</p></div></div>`,
      ).join('');
      const container = document.getElementById('chronology');
      container.insertAdjacentHTML('beforeend', filler);
      window.SylviaLevelUpCard.wireLevelUpCards(container);
      container.scrollTop = container.scrollHeight;
    });
    const jump = desktop.locator('[data-level-up-jump]');
    await jump.waitFor({ state: 'visible' });
    assert.equal(await jump.innerText(), '↑ Level 2 earned');
    await shot(desktop.locator('#frame'), 'level-up-jump');
    await jump.click();
    await jump.waitFor({ state: 'hidden' });
    assert.deepEqual(errors, []);

    // The phone layout stacks the options in one column.
    const { page: phone, errors: phoneErrors } = await page(browser, 390);
    await phone.evaluate(() => window.render());
    const narrow = phone.locator('[data-level-up-card="neri"]');
    const [first, second] = await narrow
      .locator('.lu-option')
      .evaluateAll((items) => items.slice(0, 2).map((item) => item.getBoundingClientRect().left));
    assert.equal(first, second);
    await shot(narrow, 'level-up-card-phone');
    assert.deepEqual(phoneErrors, []);
  } finally {
    await browser.close();
  }
});
