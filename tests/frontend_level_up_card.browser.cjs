// Browser component proof of the level-up card: the page's own card code and stylesheet,
// with the owner substituted. The player picks the level's choices and sends them; the card leaves
// the story until the turn ends, and a pill jumps back to a card scrolled past.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { section } = require('./frontend_sources.cjs');

// The Ruleset's card wording, as SRD Lite gives it (srd_advancement_card_labels).
const LABELS = {
  award_title: 'Advancement earned',
  class: 'Class',
  multiclass: 'Multiclass',
  locked_one: "1 class {name} can't take yet",
  locked_many: "{count} classes {name} can't take yet",
  hit_points: 'Hit Points',
  hit_points_request: 'Hit points',
  fixed: 'Fixed',
  roll: 'Roll',
  roll_note: 'When the level is applied',
  bonus: 'Con',
  fixed_request: 'the fixed {fixed} plus Constitution modifier',
  roll_request: 'roll 1d{die} plus Constitution modifier',
  subclass: 'Subclass',
  fighting_style: 'Fighting Style',
  style_alternative: 'Instead of a style',
  style_alternative_request: '{option} instead of a style',
  feat: 'Feat',
  increase_split: '+{amount} to one ability, or +1 to two.',
  increase_one: '+{amount} to one ability.',
  increase_maximum: 'Up to {maximum}.',
  spells: '{source} spells',
  cantrips: 'New cantrips',
  new_spells: 'New spells, up to level {max_level}',
  spellbook: 'Add to the spellbook',
  savant: 'Evocation Savant',
  prepare: 'Newly prepared',
  swap_cantrip: 'Optional: swap a cantrip',
  swap_spell: 'Optional: swap a spell',
  keep_all: 'Keep all',
  choose: 'Choose',
  cantrips_request: 'new cantrips',
  new_spells_request: 'new spells',
  spellbook_request: 'add to the spellbook',
  savant_request: 'Evocation Savant spells',
  prepare_request: 'newly prepared',
  replace_request: 'replace {from} with {to}',
};

// The options tool's read of a bard's second level, with a multiclass open and two locked.
const OFFER = {
  character: 'neri',
  name: 'Neri Vale',
  level: 1,
  next_level: 2,
  blocked: '',
  campaign_revision: 7,
  constitution_modifier: 1,
  labels: LABELS,
  abilities: { strength: 8, dexterity: 14, constitution: 13, intelligence: 11, wisdom: 12, charisma: 17 },
  classes: [
    {
      id: 'bard',
      name: 'Bard',
      class_level: 2,
      multiclass: false,
      eligible: true,
      reason: '',
      hit_die: 8,
      hp_fixed: 5,
      features: ['Expertise', 'Jack of All Trades'],
      ability_budget: 0,
      feat_slot: '',
      feats: [],
      subclasses: [],
      fighting_style: null,
      choices: [
        {
          id: 'expertise',
          label: 'Expertise',
          kind: 'expertise',
          choose: 2,
          options: [
            { id: 'performance', name: 'Performance' },
            { id: 'persuasion', name: 'Persuasion' },
            { id: 'insight', name: 'Insight' },
            { id: 'sleight_of_hand', name: 'Sleight of Hand' },
          ],
        },
      ],
      spells: [
        {
          source: 'bard',
          name: 'Bard',
          choice: '',
          book: false,
          cantrips: 0,
          spells: 1,
          cantrip_swaps: 0,
          spell_swaps: 1,
          spellbook: 0,
          savant: 0,
          max_level: 1,
          known: ['vicious_mockery', 'sleep'],
          known_names: [{ id: 'sleep', name: 'Sleep' }],
          cantrip_options: [],
          spell_options: [
            { id: 'bane', name: 'Bane' },
            { id: 'command', name: 'Command' },
            { id: 'cure_wounds', name: 'Cure Wounds' },
            { id: 'dissonant_whispers', name: 'Dissonant Whispers' },
            { id: 'healing_word', name: 'Healing Word' },
            { id: 'longstrider', name: 'Longstrider' },
            { id: 'thunderwave', name: 'Thunderwave' },
          ],
          prepare_options: [],
        },
      ],
    },
    {
      id: 'rogue',
      name: 'Rogue',
      class_level: 1,
      multiclass: true,
      eligible: true,
      reason: '',
      hit_die: 8,
      hp_fixed: 5,
      features: [],
      ability_budget: 0,
      feat_slot: '',
      feats: [],
      subclasses: [],
      fighting_style: null,
      choices: [],
      spells: [],
    },
    {
      id: 'wizard',
      name: 'Wizard',
      class_level: 1,
      multiclass: true,
      eligible: false,
      reason: 'Needs Intelligence 13.',
    },
    {
      id: 'paladin',
      name: 'Paladin',
      class_level: 1,
      multiclass: true,
      eligible: false,
      reason: 'Needs Strength 13 and Charisma 13.',
    },
  ],
};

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
  const code = section('  // ---- The level-up card ----', '  // ---- Public API ----');
  await page.addScriptTag({
    content: `
    const escapeHtml = value => String(value ?? '').replace(/[&<>"']/g, char => ({
      '&':'&amp;', '<':'&lt;', '>':'&gt;', '"':'&quot;', "'":'&#39;' })[char]);
    const replaceClickHandler = (element, handler) => {
      if (element.sylviaClickHandler) element.removeEventListener('click', element.sylviaClickHandler);
      element.sylviaClickHandler = handler;
      element.addEventListener('click', handler);
    };
    window.sent = [];
    const submitInput = async (text, options) => { window.sent.push(JSON.parse(JSON.stringify({ text, options }))); };
    const projectedSpellWords = () => (spell) => ({ facts: '', summary: (${JSON.stringify(SPELL_SUMMARIES)})[spell] || '' });
    // An in-play card: no campaign is waiting to start.
    const pendingCampaignStart = () => null;
    const startPendingCampaign = async () => {};
    // This page draws the story without updateChronology: nothing remembers what a card was drawn from.
    const forgetDrawnMarkup = () => {};
    const state = { activeSessionId: 'gm-1', levelUpDrafts: new Map(),
      displayHistory: { context: { level_up_offers: ${JSON.stringify([OFFER])} } } };
    ${code}
    window.render = ({ busy = false, choicePending = false, sent = false, story = ${JSON.stringify(STORY)} } = {}) => {
      const container = document.getElementById('chronology');
      const messages = [{ message_id: 'talk-1', kind: 'assistant', content: {} },
        { message_id: 'award', kind: 'evidence', content: { result: { result_card: { title: 'Advancement earned',
          summary: [{ label: 'Character', value: 'Neri Vale' }] } } } }];
      const cards = Array.from(new DOMParser().parseFromString(story, 'text/html').body.children, (node) => node.outerHTML);
      if (sent) {
        messages.push({ message_id: 'sent', kind: 'user', content: { level_up_choice: { character: 'neri', level: 2 },
          ooc_text: 'Level-up choices for Neri Vale, character level 2:' } });
        cards.push('<div class="story-card talk" data-chronology-key="sent-talk"><div class="story-header">You</div>' +
          '<div class="ooc-message response-block"><div class="response-label">OOC · You</div><div class="story-text">' +
          'Level-up choices for Neri Vale, character level 2: Bard 2, fixed hit points, Expertise in Performance and ' +
          'Persuasion, Healing Word.</div></div></div>');
      }
      container.innerHTML = levelUpJumpMarkup() + withLevelUpCards(messages, cards,
        state.displayHistory.context.level_up_offers, { sessionId: 'gm-1', busy, choicePending }).join('');
      wireLevelUpCards(container);
    };
  `,
  });
  return { page, errors };
}

test('the player chooses the level on the card and sends only the picks', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({
    headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  const shots = process.env.SYLVIA_LEVEL_UP_SCREENSHOTS;
  try {
    const { page: desktop, errors } = await page(browser, 760);
    await desktop.evaluate(() => window.render());
    const card = desktop.locator('[data-level-up-card="neri"]');
    const send = card.getByRole('button', { name: 'Send to Sylvia' });
    assert.equal(await send.isDisabled(), true);
    assert.match(await card.innerText(), /2 classes Neri Vale can't take yet/);
    // Each spell with a summary says what it does under its name.
    assert.match(await card.getByRole('button', { name: /^Healing Word/ }).innerText(), /regains hit points/);
    if (shots) await card.screenshot({ path: path.join(shots, 'level-up-card-open.png'), animations: 'disabled' });

    await card.getByRole('button', { name: 'Performance' }).click();
    await card.getByRole('button', { name: 'Persuasion' }).click();
    // A third Expertise pick past the count is ignored.
    await card.getByRole('button', { name: 'Insight' }).click();
    assert.equal(await card.getByRole('button', { name: 'Insight' }).getAttribute('aria-pressed'), 'false');
    await card.getByRole('button', { name: 'Healing Word' }).click();
    await card.locator('[data-lu-swap="bard:spell:from"]').selectOption('sleep');
    await card.locator('[data-lu-swap="bard:spell:to"]').selectOption('thunderwave');
    await card.getByRole('button', { name: /^Roll/ }).click();
    assert.equal(await send.isEnabled(), true);
    if (shots) await card.screenshot({ path: path.join(shots, 'level-up-card-ready.png'), animations: 'disabled' });
    await send.click();
    assert.deepEqual(await desktop.evaluate(() => window.sent), [
      {
        text: '',
        options: {
          levelUpChoice: {
            character: 'neri',
            level: 2,
            class_id: 'bard',
            hp_method: 'roll',
            choices: { expertise: ['performance', 'persuasion'] },
            spells: [{ source: 'bard', spells: ['healing_word'], replace: [{ from: 'sleep', to: 'thunderwave' }] }],
          },
        },
      },
    ]);

    // Choosing a multiclass starts that class's picks afresh.
    await card.getByRole('button', { name: /^Rogue 1/ }).click();
    assert.equal(await card.locator('.lu-section-head b', { hasText: 'Expertise' }).count(), 0);
    await card.getByRole('button', { name: /^Bard 2/ }).click();
    assert.equal(await card.getByRole('button', { name: 'Performance' }).getAttribute('aria-pressed'), 'false');

    // While the turn runs, the card gives way to a marker; Keep opens it again.
    await desktop.evaluate(() => window.render({ sent: true, busy: true }));
    assert.equal(await desktop.locator('[data-level-up-card]').count(), 0);
    assert.match(await desktop.locator('.level-up-marker').innerText(), /Neri Vale's level 2 choices sent/);
    if (shots)
      await desktop
        .locator('#chronology')
        .screenshot({ path: path.join(shots, 'level-up-sent.png'), animations: 'disabled' });
    await desktop.evaluate(() => window.render({ sent: true }));
    assert.equal(await desktop.locator('[data-level-up-card]').count(), 1);

    // A card scrolled past offers a jump back to it.
    await desktop.evaluate(() => {
      const filler = Array.from(
        { length: 40 },
        (_, index) =>
          `<div class="story-card talk"><div class="story-text"><p>The road goes on, scene ${index + 1}.</p></div></div>`,
      ).join('');
      document.getElementById('chronology').insertAdjacentHTML('beforeend', filler);
      wireLevelUpJump(document.getElementById('chronology'));
      const container = document.getElementById('chronology');
      container.scrollTop = container.scrollHeight;
    });
    const jump = desktop.locator('[data-level-up-jump]');
    await jump.waitFor({ state: 'visible' });
    assert.equal(await jump.innerText(), '↑ Level 2 earned');
    if (shots)
      await desktop
        .locator('#frame')
        .screenshot({ path: path.join(shots, 'level-up-jump.png'), animations: 'disabled' });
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
    if (shots) await narrow.screenshot({ path: path.join(shots, 'level-up-card-phone.png'), animations: 'disabled' });
    assert.deepEqual(phoneErrors, []);
  } finally {
    await browser.close();
  }
});
