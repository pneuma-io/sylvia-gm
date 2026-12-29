// The Character and Inventory panels a player opens between fights. The sheet lists what the character
// is trained in and marks its Expertise, hides a resource the class doesn't have, shows Hit Dice with
// their size, and reads sleep as asleep. Each prepared spell is a button: clicking it starts
// "I cast <spell> on " in the message box with the cursor after it. Carried coins show their amount,
// and items read as a list, not buttons. The negative cases:
// - while Sylvia is replying, the message box stays closed, the line waits in it, and the panel says so;
// - in a fight, a character with no spell the map can cast gets no empty spell heading.
// Uses the SRD Lite projection in the shipped shell with a synthetic bridge at 1920x1032 in the
// Balanced layout; this is not native or provider acceptance. Set SHEET_SHOTS=<folder> to save screenshots.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const srd = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));
const shots = process.env.SHEET_SHOTS;

// A bard after a night's sleep: no map, three prepared spells, Expertise in Performance and Persuasion,
// no Second Wind, one d8 Hit Die, and a purse of 27 gold.
function restingProjection() {
  const projection = JSON.parse(JSON.stringify(srd));
  delete projection.layout;
  projection.surfaces = projection.surfaces.filter((surface) => surface.renderer !== 'coordinate_map');
  for (const surface of projection.surfaces) {
    const hero = surface.data?.entities?.hero;
    if (hero)
      Object.assign(hero, {
        prepared_spells: ['vicious_mockery', 'healing_word', 'command'],
        resources: { spell_slot_1: 2, second_wind: 0, hit_die: 1, bardic_inspiration: 3 },
        resource_maxima: { spell_slot_1: 2, second_wind: 0, hit_die: 1, bardic_inspiration: 3 },
        hit_die_size: 8,
        conditions: ['unconscious'],
        rest_added_unconscious: true,
        inventory: ['dagger', 'lute', 'gp'],
        inventory_quantities: { dagger: 2, lute: 1, gp: 27 },
        expertise_skills: ['performance', 'persuasion'],
      });
    // The Ruleset's name for gold says where its count goes.
    if (surface.renderer === 'inventory') surface.data.item_names = { gp: '{count} gp' };
    if (surface.id === 'dnd-character') {
      surface.data.spell_summaries = {
        command: 'Speak a one-word command; the creature makes a Wisdom save or obeys on its next turn.',
      };
      surface.data.character_lines = {
        hero: {
          skill_proficiencies: {
            label: 'Skills',
            rows: [
              { text: 'Animal Handling', number: 0, marked: false },
              { text: 'Arcana', number: -1, marked: false },
              { text: 'Performance', number: 7, marked: true },
              { text: 'Persuasion', number: 7, marked: true },
              { text: 'Sleight of Hand', number: 4, marked: true },
            ],
          },
          weapon_masteries: {
            label: 'Weapon Mastery',
            rows: [
              {
                text: 'Rapier',
                note: 'Vex: a hit that deals damage gives Advantage on the next attack.',
                marked: false,
              },
            ],
          },
        },
      };
    }
    const member = surface.data?.participants?.find((item) => item.id === 'hero');
    if (member)
      Object.assign(member.data, {
        skill_proficiencies: ['performance', 'persuasion', 'sleight_of_hand'],
        tool_proficiencies: ['musical_instrument_lute'],
        weapon_proficiencies: ['simple_weapons'],
        origin_feats: ['musician'],
      });
  }
  return projection;
}

// The same character in a fight, as a fighter: the map has a cast action but nothing for them to cast.
function fightingProjection() {
  const projection = JSON.parse(JSON.stringify(srd));
  const map = projection.surfaces.find((surface) => surface.renderer === 'coordinate_map');
  map.actions = map.actions.filter((action) => action.intent !== 'cast_spell');
  map.actions.push({
    id: 'cast',
    intent: 'cast_spell',
    label: 'Cast a spell',
    available: true,
    checks_required: true,
    actor_reference: 'participant_ref',
    target_reference: 'participant_ref',
    bindings: { caster: 'actor', caster_state: 'actor', target: 'target', spell: 'spell', slot_resource: 'slot' },
    params: { verbal_component_available: true },
    spatial_preview: 'segment',
  });
  map.data.entities.find((entity) => entity.id === 'hero').castable_spells = [];
  for (const surface of projection.surfaces) {
    const hero = surface.data?.entities?.hero;
    if (hero && !Array.isArray(hero)) Object.assign(hero, { prepared_spells: [], resources: { second_wind: 1 } });
  }
  return projection;
}

// `then` runs in the page once it is up, with `given`.
async function open(browser, projection, then = null, given = null) {
  const page = await browser.newPage({ viewport: { width: 1920, height: 1032 } });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-character-sheet.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.join(frontend, name);
    if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
    const body = frontendFile(name, {
      init: false,
      expose: {
        sheetQA: [
          'state',
          'wireControls',
          'showSessionView',
          'ensureSessionActivity',
          'renderPlayerProjection',
          'renderSidebarState',
        ],
      },
    });
    await route.fulfill({
      body,
      contentType: name.endsWith('.js')
        ? 'text/javascript'
        : name.endsWith('.css')
          ? 'text/css'
          : name.endsWith('.png')
            ? 'image/png'
            : name.endsWith('.svg')
              ? 'image/svg+xml'
              : 'text/html',
    });
  });
  await page.goto('https://sylvia-character-sheet.test/app.html', { timeout: 30000 });
  await page.evaluate(async (projection) => {
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    const api = window.sheetQA;
    api.wireControls();
    Object.assign(api.state, {
      view: 'session',
      activeCampaignId: projection.campaign_id,
      activeSessionId: 'sheet-gm',
      activeSessionRole: 'dm',
      activeSnapshot: { revision: projection.revision },
      campaigns: [
        {
          campaign_id: projection.campaign_id,
          display_name: 'Between Fights',
          lifecycle: 'active',
          availability: 'ready',
          sessions: [
            {
              session_id: 'sheet-gm',
              role: 'dm',
              status: 'active',
              provider_id: 'test.provider',
              model_id: 'test-model',
            },
          ],
        },
      ],
      bridge: {
        snapshot: async () => ({ campaign_id: projection.campaign_id, revision: projection.revision }),
        session_context: async () => ({ messages: [], latest_sequence: 0 }),
        // A configured Game Master, so the message box is open.
        submit_session_input: async () => ({}),
        player_projection: async () => [],
        campaign_panels: async () => projection,
        player_action_availability: async (command) => ({
          revision: command.expected_revision,
          results: command.requests.map(() => ({ available: true })),
        }),
      },
    });
    api.state.characterInspection = {
      campaignId: projection.campaign_id,
      rulesetId: projection.ruleset_id || null,
      id: 'hero',
      unavailableId: null,
      expanded: [],
    };
    document.getElementById('session-title').textContent = 'Between Fights';
    api.ensureSessionActivity({ sessionId: 'sheet-gm', sessionRole: 'dm', campaignId: projection.campaign_id });
    api.showSessionView();
    await api.renderPlayerProjection(projection.campaign_id, 'sheet-gm');
    api.renderSidebarState();
  }, projection);
  await page.locator('[data-view-mode="balanced"]').click();
  if (then) await page.evaluate(then, given);
  return { page, errors };
}

// For the pictures, give the sheet's panel most of the column, as a player would by moving each
// resize handle around it with the arrow keys.
const giveRoomTo = async (page, locator) => {
  const steps = await locator.evaluate((node) => {
    const moves = [];
    for (
      let child = node.closest('.panel-split-child');
      child;
      child = child.parentElement?.closest('.panel-split-child')
    ) {
      const split = child.parentElement;
      moves.push({ id: split.dataset.panelSplit, grow: child === split.firstElementChild });
    }
    return moves;
  });
  for (const { id, grow } of steps)
    for (let press = 0; press < 16; press += 1)
      await page.locator(`[data-panel-split="${id}"] > .panel-split-handle`).press(grow ? 'ArrowDown' : 'ArrowUp');
};

const shot = async (page, name, locator = null) => {
  if (!shots) return;
  fs.mkdirSync(shots, { recursive: true });
  if (locator) await giveRoomTo(page, locator);
  await page.screenshot({ path: path.join(shots, `${name}.png`) });
};

const launch = () =>
  chromium.launch({
    headless: true,
    args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });

test(
  'between fights the sheet shows the character, and a spell click starts the message',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const browser = await launch();
    try {
      const { page, errors } = await open(browser, restingProjection());
      await page.locator('[role="tab"][data-workspace-panel="dnd-character"]').first().click();
      const sheet = page.locator('.character-hero[data-character-details="hero"]');
      await sheet.waitFor();

      // What they are trained in and have Expertise in, without a feature the class doesn't have, and
      // asleep rather than hurt.
      const sheetText = await sheet.innerText();
      // Every skill with its bonus, the trained ones marked, and each feature with what it does, all
      // inside the panel.
      const skills = sheet.locator('[data-proficiency="skill_proficiencies"] li');
      assert.deepEqual(
        (await skills.allInnerTexts()).map((text) => text.replace(/\s+/g, ' ').trim()),
        [
          'Animal Handling +0',
          'Arcana −1',
          'Performance +7 proficient',
          'Persuasion +7 proficient',
          'Sleight of Hand +4 proficient',
        ],
      );
      assert.match(sheetText, /Rapier\s+Vex: a hit that deals damage/);
      const spilled = await sheet
        .locator('.grim-skills li, .grim-lines li')
        .evaluateAll((lines) => lines.filter((line) => line.scrollWidth > line.clientWidth + 1).length);
      assert.equal(spilled, 0, 'no line runs out of its place');
      assert.equal(await sheet.locator('[data-proficiency="expertise"] span').innerText(), 'Performance, Persuasion');
      assert.match(sheetText, /Lute/);
      assert.match(sheetText, /Musician/);
      assert.doesNotMatch(sheetText, /Second Wind/i);
      assert.equal(await sheet.locator('[data-resource-tile="hit_die"] b').innerText(), '1d8');
      assert.equal(await sheet.locator('.panel-condition').innerText(), 'asleep');
      assert.doesNotMatch(sheetText, /unconscious/i);
      await shot(page, 'after-1-sheet', sheet);
      if (shots) {
        await sheet.locator('.grim-proficiencies').scrollIntoViewIfNeeded();
        await shot(page, 'after-1-sheet-proficiencies');
      }

      // Every prepared spell is listed out of combat; clicking one starts the sentence to the GM.
      const asks = sheet.locator('[data-grimoire-ask]');
      assert.deepEqual(await asks.locator('b').allInnerTexts(), ['Vicious Mockery', 'Healing Word', 'Command']);
      assert.equal(await sheet.locator('text=choose, then target').count(), 0);
      assert.match(
        await sheet.locator('[data-grimoire-ask="Command"] .grim-spell-summary').innerText(),
        /one-word command/,
        'the spell says what it does',
      );
      await sheet.locator('[data-grimoire-ask="Command"]').click();
      const input = page.locator('#player-input');
      assert.equal(await input.inputValue(), 'I cast Command on ');
      assert.equal(await page.evaluate(() => document.activeElement?.id), 'player-input');
      assert.equal(
        await input.evaluate((box) => [box.selectionStart, box.selectionEnd].join()),
        [18, 18].join(),
        'the cursor waits after "on "',
      );
      await page.keyboard.type('the goblin');
      assert.equal(await input.inputValue(), 'I cast Command on the goblin');
      await shot(page, 'after-2-spell-click-composer');

      // Negative case: while Sylvia replies the box is closed, so the line waits in it and the panel says so.
      await input.evaluate((box) => {
        box.value = '';
        box.disabled = true;
      });
      await sheet.locator('[data-grimoire-ask="Healing Word"]').click();
      assert.equal(await input.inputValue(), 'I cast Healing Word on ');
      assert.notEqual(await page.evaluate(() => document.activeElement?.id), 'player-input');
      const status = page.locator('#panel-action-status');
      assert.match(await status.innerText(), /waiting in the message box/);
      await shot(page, 'after-3-spell-click-while-replying', status);

      // Carried items read as a list with amounts; nothing in it is a button.
      await page.locator('[role="tab"][data-workspace-panel="dnd-inventory"]').first().click();
      const items = page.locator('.panel-inventory-item');
      await items.first().waitFor();
      const texts = await items.allInnerTexts();
      assert.ok(texts.includes('27 gp'), JSON.stringify(texts));
      assert.ok(texts.includes('Dagger × 2'), JSON.stringify(texts));
      assert.ok(texts.includes('Lute'), JSON.stringify(texts));
      for (const index of [...Array(await items.count()).keys()]) {
        const item = items.nth(index);
        assert.equal(await item.evaluate((node) => node.tagName), 'SPAN');
        assert.notEqual(await item.evaluate((node) => getComputedStyle(node).cursor), 'pointer');
        assert.equal(await item.evaluate((node) => getComputedStyle(node).borderTopStyle), 'none');
      }
      // Without chip borders, the space between two items on one line is what tells them apart.
      const boxes = await items.evaluateAll((nodes) =>
        nodes.map((node) => {
          const box = node.getBoundingClientRect();
          return { text: node.innerText, left: box.left, right: box.right, top: Math.round(box.top) };
        }),
      );
      for (const box of boxes) {
        const next = boxes
          .filter((other) => other.top === box.top && other.left >= box.right)
          .sort((a, b) => a.left - b.left)[0];
        if (next) assert.ok(next.left - box.right >= 14, `${box.text} runs into ${next.text}`);
      }
      await shot(page, 'after-4-inventory', items.first());
      assert.deepEqual(errors, []);
    } finally {
      await browser.close();
    }
  },
);

test(
  'in a fight, a character with nothing to cast gets no empty spell heading',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const browser = await launch();
    try {
      const { page, errors } = await open(browser, fightingProjection());
      await page.locator('[role="tab"][data-workspace-panel="dnd-character"]').first().click();
      const sheet = page.locator('.character-hero[data-character-details="hero"]');
      await sheet.waitFor();
      assert.doesNotMatch(await sheet.innerText(), /choose, then target/i);
      assert.equal(await sheet.locator('.grim-book, [data-grimoire-ask]').count(), 0);
      // The map header names whose turn it is, without the saved game's revision counter.
      assert.doesNotMatch(await page.locator('body').innerText(), /Game r\d+/);
      await shot(page, 'after-5-fighter-in-a-fight', sheet);
      assert.deepEqual(errors, []);
    } finally {
      await browser.close();
    }
  },
);

// A sheet button that needs a peal and how many times to toll it, and an Inventory button that needs a
// material: both ask beside themselves, the same way, and send what was picked.
function tollingProjection() {
  const projection = restingProjection();
  const sheet = projection.surfaces.find((surface) => surface.renderer === 'unit_list');
  sheet.actions = [{ id: 'toll', intent: 'toll_bell', label: 'Toll', available: true, bindings: { who: 'actor' } }];
  const pack = projection.surfaces.find((surface) => surface.renderer === 'inventory');
  pack.data.entities.hero.inventory.push(pack.data.equipment.shield_inventory_item);
  return projection;
}
const BELLS = {
  bell: {
    values: [
      { value: 'alarm', label: 'The Alarm', available: true },
      { value: 'vesper', label: 'Vespers', available: true },
      { value: 'cracked', label: 'The Cracked Bell', available: false, reason: 'The bell is cracked.' },
    ],
  },
  times: {
    per: { input: 'bell', values: { alarm: { range: { min: 1, max: 3 } }, vesper: { range: { min: 1, max: 1 } } } },
  },
  cry: { per: { input: 'bell', values: { alarm: { text: { max: 12 } } } } },
};
const STRAPS = {
  strap: {
    values: [
      { value: 'left', label: 'Left arm', available: true },
      { value: 'right', label: 'Right arm', available: true },
    ],
  },
};

// In the page: the owner offers the picks, says yes to every check, and each press is kept in `sent`.
async function answerPicks({ bells, straps }) {
  const { state, renderPlayerProjection } = window.sheetQA;
  const answered = { granted: true, asks_gm: false, cost_declared: true, available: true };
  const option = (surface, action, choices) => ({ surface, action, choices, ...answered });
  state.bridge.player_options = async () => ({
    campaign_id: state.activeCampaignId,
    revision: state.activeSnapshot.revision,
    closed: null,
    characters: [
      {
        id: 'hero',
        turn: [],
        options: [option('dnd-character', 'toll', bells), option('dnd-inventory', 'wear-shield', straps)],
      },
    ],
    shared: [],
  });
  state.bridge.player_action_availability = async (command) => ({
    campaign_id: command.campaign_id,
    revision: command.expected_revision,
    results: command.requests.map(() => ({ available: true, reason: null })),
  });
  state.bridge.execute_panel_action = async () => ({});
  state.bridge.preview_panel_action = async (command) => {
    (window.sent ||= []).push(command);
    throw new Error('Nothing runs in this test');
  };
  await renderPlayerProjection(state.activeCampaignId, 'sheet-gm');
}

test('a button asks beside itself for what it needs picked, and sends it', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await open(browser, tollingProjection(), answerPicks, { bells: BELLS, straps: STRAPS });
    const sent = () => page.evaluate(() => (window.sent || []).map((command) => command.selection));
    await page.locator('[role="tab"][data-workspace-panel="dnd-character"]').first().click();
    const toll = page.locator('.control-with-picks', { has: page.locator('[data-panel-action-id="toll"]') });
    const button = toll.locator('button');
    await toll.waitFor();
    assert.equal(await toll.locator('select, input').count(), 1, 'only the bell is asked for first');
    assert.equal(await button.isDisabled(), true);
    assert.match(await button.innerText(), /Choose the bell first\./);
    const bell = toll.locator('select');
    assert.deepEqual(await bell.locator('option:disabled').allInnerTexts(), [
      'Choose…',
      'The Cracked Bell · The bell is cracked.',
    ]);

    // The alarm asks two more things; the list keeps the keyboard.
    await bell.focus();
    await bell.selectOption({ label: 'The Alarm' });
    await toll.locator('input[type="number"]').waitFor();
    assert.equal(await page.evaluate(() => document.activeElement?.tagName), 'SELECT');
    assert.equal(await toll.locator('input[type="number"]').inputValue(), '1');
    assert.match(await button.innerText(), /Write the cry first\./);
    const cry = toll.locator('input[type="text"]');
    await cry.click();
    await page.keyboard.type('Fog ');
    // A redraw while the player types keeps their words and their place.
    await page.evaluate(() => window.sheetQA.renderPlayerProjection(window.sheetQA.state.activeCampaignId, 'sheet-gm'));
    await page.keyboard.type('ahead');
    assert.equal(await cry.inputValue(), 'Fog ahead');
    await toll.locator('input[type="number"]').fill('4');
    assert.match(await button.innerText(), /Choose from 1 to 3\./);
    await toll.locator('input[type="number"]').fill('2');
    assert.equal(await button.isDisabled(), false);
    await shot(page, 'after-5-picks', toll);
    await button.click();
    await page.waitForFunction(() => window.sent?.length === 1);
    assert.deepEqual(await sent(), [{ actor: 'hero', choices: { bell: 'alarm', times: 2, cry: 'Fog ahead' } }]);

    // Vespers can only be tolled once, and has no cry: nothing more is asked, and the once is sent.
    await bell.selectOption({ label: 'Vespers' });
    await toll.locator('input').first().waitFor({ state: 'detached' });
    await button.click();
    await page.waitForFunction(() => window.sent?.length === 2);
    assert.deepEqual((await sent())[1], { actor: 'hero', choices: { bell: 'vesper', times: 1 } });

    // The Inventory panel's own button asks the same way.
    await page.locator('[role="tab"][data-workspace-panel="dnd-inventory"]').first().click();
    const wear = page.locator('.control-with-picks', { has: page.locator('[data-panel-action-id="wear-shield"]') });
    await wear.waitFor();
    assert.equal(await wear.locator('button').isDisabled(), true);
    await wear.locator('select').selectOption({ label: 'Left arm' });
    await shot(page, 'after-6-picks-inventory', wear);
    await wear.locator('button').click();
    await page.waitForFunction(() => window.sent?.length === 3);
    assert.deepEqual((await sent())[2], { actor: 'hero', choices: { strap: 'left' } });
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test('what is typed is checked while the player is still in the field', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const projection = tollingProjection();
    for (const surface of projection.surfaces)
      for (const action of surface.actions || []) if (action.id === 'toll') action.checks_required = true;
    const { page, errors } = await open(browser, projection, answerPicks, { bells: BELLS, straps: STRAPS });
    await page.locator('[role="tab"][data-workspace-panel="dnd-character"]').first().click();
    const toll = page.locator('.control-with-picks', { has: page.locator('[data-panel-action-id="toll"]') });
    await toll.locator('select').selectOption({ label: 'The Alarm' });
    const typeInto = async (selector, words) => {
      const field = toll.locator(selector);
      await field.click();
      await page.keyboard.press('Control+A');
      await page.keyboard.type(words);
      await toll.locator('button:enabled').waitFor();
      assert.equal(await field.evaluate((element) => element === document.activeElement), true);
    };
    await typeInto('input[type="text"]', 'Fog');
    await typeInto('input[type="number"]', '3');
    // One click is enough.
    await toll.locator('button').click();
    await page.waitForFunction(() => window.sent?.length === 1);
    assert.deepEqual(await page.evaluate(() => window.sent[0].selection), {
      actor: 'hero',
      choices: { bell: 'alarm', times: 3, cry: 'Fog' },
    });
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
