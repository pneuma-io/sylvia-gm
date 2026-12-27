// Browser component proof of the level-up card: the page's own card code and stylesheet, with the
// owner substituted (level_up_rules.cjs). The player picks the level's choices and takes the level;
// a refusal stays on the card, and a pill jumps back to a card scrolled past.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { FRONTEND, frontendFile } = require('./frontend_sources.cjs');
const {
  missingCard,
  cardFor,
  oldRulesOffer,
  RECOMMENDED,
  recommendedFor,
  waitingOffer,
} = require('./level_up_rules.cjs');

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
  await page.exposeFunction('ownerCard', (picks, extra) => cardFor(picks, extra));
  await page.exposeFunction('ownerMissingCard', (picks, known) => missingCard(picks, known));
  await page.addScriptTag({
    content: `
    const escapeHtml = value => String(value ?? '').replace(/[&<>"']/g, char => ({
      '&':'&amp;', '<':'&lt;', '>':'&gt;', '"':'&quot;', "'":'&#39;' })[char]);
    window.calls = [];
    window.refusal = null;
    window.opened = [];
    // A companion's next level, and every waiting level with the choices the rules recommend.
    window.companion = null;
    window.plan = null;
    const activity = { sessionId: 'gm-1' };
    window.SylviaState = {
      state: { activeSessionId: 'gm-1', activeCampaignId: 'campaign-1', levelUpDrafts: new Map(),
        displayHistory: { context: { level_up_offers: [${JSON.stringify(cardFor())}] } },
        bridge: {
          character_offer: (campaign, character, picks, recommended, betweenLevels) => betweenLevels
            ? window.ownerMissingCard(JSON.parse(JSON.stringify(picks)), window.known || [])
            : recommended
            ? window.planWith ? window.planWith(JSON.parse(JSON.stringify(picks))) : structuredClone(window.plan)
            : window.ownerCard(JSON.parse(JSON.stringify(picks)), window.companion || {}),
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
      revealStory: () => { window.shown = (window.shown || 0) + 1; },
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

test('a companion takes every waiting level in one press, as listed', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({
    headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  const shots = process.env.SYLVIA_LEVEL_UP_SCREENSHOTS;
  const shot = (locator, name) =>
    shots ? locator.screenshot({ path: path.join(shots, `${name}.png`), animations: 'disabled' }) : null;
  try {
    const { page: desktop, errors } = await page(browser, 760);
    const bram = { character: 'bram', name: 'Bram', played: false, earned_level: 4 };
    const card = desktop.locator('[data-level-up-card="bram"]');
    const fold = card.locator('.lu-companion > summary');
    const presses = () => desktop.evaluate(() => window.calls.map((call) => call.selection));
    // Each action takes one level: the next card is the level after it, as the owner has it.
    const show = (plan, from = 2) =>
      desktop.evaluate(
        ({ plan, bram, from }) => {
          Object.assign(window, { plan, calls: [], refuseAt: 0 });
          const at = (level) => ({ ...bram, level: level - 1, next_level: level, campaign_revision: 5 + level });
          window.companion = at(from);
          SylviaState.state.levelUpDrafts.clear();
          SylviaState.state.bridge.execute_player_action = async (command) => {
            if (window.refuseAt === window.companion.next_level)
              throw new Error('command_rejected: A fight has begun.');
            window.calls.push(JSON.parse(JSON.stringify(command)));
            window.companion = at(window.companion.next_level + 1);
          };
          window.answered = [];
          window.late.respondToPlayerAction = async (...args) => window.answered.push(args[2]);
          window.late.refreshSelectedCampaign = async () => {
            const done = window.companion.next_level > bram.earned_level;
            const next = done ? [] : [await window.ownerCard({}, window.companion)];
            SylviaState.state.displayHistory.context.level_up_offers = next;
            window.render();
          };
          return window.late.refreshSelectedCampaign();
        },
        { plan, bram, from },
      );
    const plan = (levels, extra) => recommendedFor(levels, { ...bram, ...extra });

    await show(plan([2, 3, 4]));
    assert.equal(await card.getByRole('button').count(), 0, 'nothing is read before the player opens the card');
    await fold.press('Enter');
    const take = card.getByRole('button', { name: 'Level up to 4', exact: true });
    await take.waitFor();
    assert.equal(await desktop.evaluate(() => document.activeElement.tagName), 'SUMMARY');
    assert.equal(await card.getByText('Performance, Persuasion').count(), 3);
    await shot(card, 'level-up-companion-recommended');
    await take.dblclick();
    await card.waitFor({ state: 'detached' });
    const one = { character: 'bram', picks: RECOMMENDED };
    assert.deepEqual(await presses(), [one, one, one], 'exactly the picks on the card, once each');
    const revisions = await desktop.evaluate(() => window.calls.map((call) => call.expected_revision));
    assert.deepEqual(revisions, [7, 8, 9]);
    assert.equal(await desktop.evaluate(() => window.status), 'Bram is level 4');
    assert.deepEqual(
      await desktop.evaluate(() => window.answered),
      await desktop.evaluate(() => [window.calls.at(-1).operation_id]),
      'Sylvia answers once, after the last level',
    );

    // The player's own choices, and back.
    await show(plan([2, 3, 4]));
    await fold.click();
    await card.getByRole('button', { name: 'Choose myself' }).click();
    await card.getByRole('button', { name: 'Insight' }).waitFor();
    await shot(card, 'level-up-companion-own');
    await card.getByRole('button', { name: 'Recommended choices' }).click();
    await take.waitFor();
    assert.deepEqual(await presses(), []);

    // A level refused on the way keeps the ones before it and says why on the next card.
    await desktop.evaluate(() => (window.refuseAt = 4));
    await take.click();
    await card.getByRole('heading', { name: 'Bram: level 3 → 4' }).waitFor();
    assert.equal(await card.getByRole('alert').innerText(), 'The level was not taken: A fight has begun.');
    assert.equal((await presses()).length, 2);

    // Choices that changed since the card was read are shown again before anything is taken.
    await show(plan([2, 3, 4]));
    await fold.click();
    await take.waitFor();
    await desktop.evaluate((changed) => (window.plan = changed), plan([2, 3]));
    await take.click();
    await card.getByRole('alert').waitFor();
    assert.match(await card.getByRole('alert').innerText(), /these choices have changed/);
    assert.deepEqual(await presses(), []);
    await card.getByRole('button', { name: 'Level up to 3', exact: true }).waitFor();

    // A choice the rules leave to the player is made on the same card, and adds only its own press.
    await desktop.exposeFunction('planFor', (yours, given) => plan([2, 3, 4], { yours, given }));
    const leaves = (yours) =>
      desktop.evaluate((level) => (window.planWith = (given) => window.planFor(level, given)), yours);
    await show(plan([2, 3, 4]));
    await leaves(3);
    await fold.click();
    await card.getByText('Choose this one yourself.').waitFor();
    await card.getByRole('button', { name: 'Level up to 2', exact: true }).waitFor();
    await shot(card, 'level-up-companion-open-pick');
    await card.getByRole('button', { name: 'Bane' }).click();
    await take.waitFor();
    assert.equal(await desktop.evaluate(() => document.activeElement.dataset.luValue), 'bane');
    await shot(card, 'level-up-companion-pick-made');
    await take.click();
    await card.waitFor({ state: 'detached' });
    const bane = { ...one, picks: { ...RECOMMENDED, spell_learning: { bard_spells: ['bane'] } } };
    assert.deepEqual(await presses(), [one, bane, one]);

    // The first level can be the one that waits: nothing is taken before the player's choice.
    await show(plan([2, 3, 4]));
    await leaves(2);
    await fold.click();
    await card.getByText('Make each needed choice first.').waitFor();
    assert.equal(await card.getByRole('button', { name: 'Level up to 2', exact: true }).isDisabled(), true);
    await card.getByRole('button', { name: 'Choose myself' }).click();
    await card.getByRole('button', { name: 'Recommended choices' }).click();
    await card.getByRole('button', { name: 'Bane' }).click();
    await take.waitFor();
    await desktop.evaluate(() => (window.planWith = null));

    // Rules that recommend nothing leave the card to the player.
    await show(plan([]));
    await fold.click();
    await card.getByRole('button', { name: 'Performance' }).waitFor();
    assert.equal(await card.getByRole('button', { name: 'Recommended choices' }).count(), 0);
    assert.deepEqual(errors, []);

    const { page: phone } = await page(browser, 390);
    await phone.evaluate(
      ({ plan, offer }) => {
        window.plan = plan;
        window.show(offer);
      },
      { plan: plan([2, 3, 4]), offer: cardFor({}, bram) },
    );
    const narrow = phone.locator('[data-level-up-card="bram"]');
    await narrow.locator('.lu-companion > summary').click();
    await narrow.getByRole('button', { name: 'Level up to 4', exact: true }).waitFor();
    assert.equal(await narrow.evaluate((item) => item.scrollWidth <= item.clientWidth), true);
    await shot(narrow, 'level-up-companion-phone');
  } finally {
    await browser.close();
  }
});

test(
  'picks an earlier version never asked for wait on a small card of their own',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const browser = await chromium.launch({
      headless: true,
      channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
    });
    const shots = process.env.SYLVIA_LEVEL_UP_SCREENSHOTS;
    const shot = (locator, name) =>
      shots ? locator.screenshot({ path: path.join(shots, `${name}.png`), animations: 'disabled' }) : null;
    try {
      const { page: desktop, errors } = await page(browser, 1100);
      const card = desktop.locator('[data-level-up-card="sela"]');
      const fold = card.locator('.lu-companion > summary');
      const save = card.getByRole('button', { name: 'Save these choices' });
      await desktop.evaluate((offer) => window.show(offer), missingCard());

      // Folded at the end of the story, saying whose and what; nothing is filled in.
      assert.equal(await card.getAttribute('aria-label'), 'Choices to make for Sela Marsh');
      assert.equal((await card.locator('.level-up-kicker').innerText()).trim().toLowerCase(), '✦ choices to make');
      assert.equal(await card.locator('h3').innerText(), 'Sela Marsh');
      assert.equal(await fold.innerText(), 'Choose Wild Shape forms');
      assert.equal(await save.isVisible(), false);
      assert.equal(
        await desktop.evaluate(() => document.querySelector('#chronology').lastElementChild.dataset.levelUpCard),
        'sela',
      );
      await shot(card, 'choices-to-make-folded');
      await fold.click();
      await card.getByText('Choose now, or play on and come back to this later.').waitFor();
      await card.getByText('0 of 4').waitFor();
      assert.equal(await save.isDisabled(), true);
      assert.equal(await card.locator('.lu-chip.selected').count(), 0);
      await shot(card, 'choices-to-make');

      // Folded away, it is found again from a control that waits for these choices.
      await fold.click();
      assert.equal(await save.isVisible(), false);
      assert.equal(await desktop.evaluate(() => window.SylviaLevelUpCard.openChoicesCard('sela')), true);
      await card.getByText('0 of 4').waitFor();
      assert.equal(await desktop.evaluate(() => document.activeElement.innerText), 'Choose Wild Shape forms');
      assert.equal(await desktop.evaluate(() => window.shown), 1, 'the story is brought back beside the panels');
      assert.equal(await desktop.evaluate(() => window.SylviaLevelUpCard.openChoicesCard('neri')), false);

      // Part of them can be saved now.
      await card.getByRole('button', { name: 'Riding Horse' }).click();
      await card.getByRole('button', { name: 'Wolf' }).click();
      await card.getByText('This applies at once. You can choose the rest later.').waitFor();
      await card.getByText('2 of 4').waitFor();
      assert.equal(await card.getByText('What this level gives').count(), 0);
      await desktop.waitForFunction(() => !document.querySelector('[data-level-up-take]').disabled);
      await save.click();
      await card.waitFor({ state: 'detached' });
      const [command] = await desktop.evaluate(() => window.calls);
      assert.deepEqual(command.source, { kind: 'level_up' });
      assert.deepEqual(command.selection, {
        character: 'sela',
        picks: { class_options: { wild_shape_forms: ['riding_horse', 'wolf'] } },
        between_levels: true,
      });
      assert.equal(await desktop.evaluate(() => window.status), "Sela Marsh's choices are saved");

      // The rest, for a companion, on the same card. A refusal stays on it.
      await desktop.evaluate(
        (offer) => {
          window.known = ['riding_horse', 'wolf'];
          window.refusal = new Error('Another change came first.');
          window.show({ ...offer, played: false });
        },
        missingCard({}, ['riding_horse', 'wolf']),
      );
      await fold.click();
      await card.getByText('0 of 2').waitFor();
      for (const name of ['Rat', 'Spider']) await card.getByRole('button', { name }).click();
      await card.getByText('This applies at once.', { exact: true }).waitFor();
      await desktop.waitForFunction(() => !document.querySelector('[data-level-up-take]').disabled);
      await save.click();
      await card.getByText('Your choices were not saved: Another change came first.').waitFor();
      assert.deepEqual(errors, []);

      const { page: phone } = await page(browser, 390);
      await phone.evaluate((offer) => window.show(offer), missingCard());
      const narrow = phone.locator('[data-level-up-card="sela"]');
      await narrow.locator('.lu-companion > summary').click();
      assert.equal(await narrow.evaluate((item) => item.scrollWidth <= item.clientWidth), true);
      await shot(narrow, 'choices-to-make-phone');
    } finally {
      await browser.close();
    }
  },
);

// The Story as the app draws it, with its own redraw: a card that is already there is kept and changed in place.
async function storyPage(browser) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-story.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.join(FRONTEND, name);
    if (!file.startsWith(FRONTEND) || !fs.existsSync(file)) return route.abort();
    const body = frontendFile(name, { init: false, expose: { story: ['state', 'updateChronology'] } });
    const types = { '.js': 'text/javascript', '.css': 'text/css', '.html': 'text/html', '.png': 'image/png' };
    await route.fulfill({ body, contentType: types[path.extname(name)] || 'application/octet-stream' });
  });
  await page.goto('https://sylvia-story.test/app.html');
  await page.exposeFunction('ownerCard', (picks, extra) => cardFor(picks, extra));
  await page.evaluate(() => {
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    const { state, updateChronology } = window.story;
    Object.assign(state, { view: 'session', activeCampaignId: 'campaign-1', activeSessionId: 'gm-1' });
    state.bridge = {
      character_offer: (campaign, character, picks, recommended) =>
        recommended ? structuredClone(window.plan) : window.ownerCard(JSON.parse(JSON.stringify(picks)), window.extra),
    };
    window.draw = (offer, held) => {
      window.extra = offer.character === 'bram' ? { character: 'bram', name: 'Bram', played: false } : {};
      state.displayHistory = { context: { level_up_offers: [offer] } };
      const { levelUpJumpMarkup, withLevelUpCards, wireLevelUpCards } = window.SylviaLevelUpCard;
      const story = document.getElementById('chronology');
      const cards = withLevelUpCards([], [], [offer], { sessionId: 'gm-1', ...held });
      updateChronology(story, levelUpJumpMarkup() + cards.join(''), () => wireLevelUpCards(story));
    };
  });
  return { page, errors };
}

const MARKS = ['aria-label', 'class', 'data-chronology-key', 'data-level-up-card', 'data-level-up-key'];
test('a card drawn during a reply or a question opens when that ends', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({
    headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  try {
    const { page: desktop, errors } = await storyPage(browser);
    const waits = [
      [{ busy: true }, 'Sylvia is responding. You can level up when the reply ends.'],
      [{ choicePending: true }, 'Answer the question that is waiting first.'],
    ];
    const bram = { character: 'bram', name: 'Bram', played: false };
    await desktop.evaluate((plan) => (window.plan = plan), recommendedFor([2], bram));
    for (const [held, reason] of waits) {
      // The player's own card: every pick after the wait counts, and the last one opens the button.
      await desktop.evaluate(() => window.story.state.levelUpDrafts.clear());
      await desktop.evaluate(({ offer, held }) => window.draw(offer, held), { offer: cardFor(), held });
      const card = desktop.locator('[data-level-up-card="neri"]');
      await card.getByText(reason).waitFor();
      await desktop.evaluate((offer) => window.draw(offer, {}), cardFor());
      for (const name of ['Performance', 'Persuasion', /^Healing Word/]) {
        await card.getByRole('button', { name }).click();
        await card.locator('button[aria-pressed="true"]', { hasText: name }).waitFor();
        assert.equal(await card.getByText(reason).count(), 0);
      }
      const take = card.getByRole('button', { name: 'Level up to 2', exact: true });
      await card.getByText('This applies at once.').waitFor();
      assert.equal(await take.isEnabled(), true);

      // A companion's, opened after the wait.
      await desktop.evaluate(({ offer, held }) => window.draw(offer, held), { offer: cardFor({}, bram), held });
      await desktop.evaluate((offer) => window.draw(offer, {}), cardFor({}, bram));
      const theirs = desktop.locator('[data-level-up-card="bram"]');
      await theirs.locator('.lu-companion > summary').click();
      const takeTheirs = theirs.getByRole('button', { name: 'Level up to 2', exact: true });
      await takeTheirs.waitFor();
      assert.equal(await takeTheirs.isEnabled(), true);
      assert.equal(await theirs.getByText(reason).count(), 0);

      // A card the rules close keeps no mark of the wait it was drawn in.
      const closed = cardFor({}, { open: false, reason: 'Finish the fight before levelling up.' });
      await desktop.evaluate(({ offer, held }) => window.draw(offer, held), { offer: cardFor(), held });
      await card.and(desktop.locator('[data-busy]')).waitFor();
      await desktop.evaluate((offer) => window.draw(offer, {}), closed);
      await card.getByText(closed.reason).waitFor();
      const marks = await card.evaluate((item) => item.getAttributeNames().sort());
      assert.deepEqual(marks, MARKS);
    }
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
