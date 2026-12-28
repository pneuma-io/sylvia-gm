// What a player reads in Story and the panels after a night at an inn: the header names the world, the
// GM's out-of-character note renders its emphasis, a party's rest is one card, engine identifiers read
// as words, distances read to a tenth of a foot, and a second dagger is "Dagger (2nd)". The negative cases:
// two attacks stay two cards, and cards a story paragraph separates stay apart. The SRD Lite
// projection and a saved history in the shipped shell with a synthetic bridge, at 1920x1032 in the
// Balanced layout; not native or provider acceptance. STORY_TEXT_SHOTS=<folder> saves screenshots.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const srd = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));
const history = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/story-text-inn-night.json'), 'utf8'));
const shots = process.env.STORY_TEXT_SHOTS;

// Out of combat: no map. The hero carries two daggers (one in each hand), a lute and fifteen gold.
function restingProjection() {
  const projection = JSON.parse(JSON.stringify(srd));
  delete projection.layout;
  projection.surfaces = projection.surfaces.filter((surface) => surface.renderer !== 'coordinate_map');
  for (const surface of projection.surfaces) {
    const hero = surface.data?.entities?.hero;
    if (!hero) continue;
    Object.assign(hero, {
      inventory: ['dagger', 'lute', 'gp'],
      inventory_quantities: { dagger: 2, lute: 1, gp: 15 },
      inventory_weapon_copies: { dagger: { minimum: 1, maximum: 2, removed: [] } },
      held_items: ['dagger'],
      weapon_sets: { active_set: 'melee', melee: { main_hand: 'dagger', off_hand: 'dagger' } },
      weapon_copy_refs: { melee: { main_hand: 1, off_hand: 2 } },
    });
  }
  return projection;
}

async function open(browser) {
  const page = await browser.newPage({ viewport: { width: 1920, height: 1032 } });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-story-text.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.join(frontend, name);
    if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
    const body = frontendFile(name, {
      init: false,
      expose: {
        storyTextQA: [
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
  await page.goto('https://sylvia-story-text.test/app.html', { timeout: 30000 });
  await page.evaluate(
    async ([projection, messages]) => {
      document.getElementById('connecting-overlay').classList.add('hidden');
      document.getElementById('session-frame').style.display = 'flex';
      const api = window.storyTextQA;
      api.wireControls();
      Object.assign(api.state, {
        view: 'session',
        activeCampaignId: projection.campaign_id,
        activeSessionId: 'story-gm',
        activeSessionRole: 'dm',
        activeSnapshot: { revision: projection.revision },
        campaigns: [
          {
            campaign_id: projection.campaign_id,
            display_name: 'A Night at the Inn',
            lifecycle: 'active',
            availability: 'ready',
            ruleset_label: 'SRD Lite - reduced spell list (117 spells); no consumables',
            campaign_setting_label: 'Severed Lands',
            sessions: [{ session_id: 'story-gm', role: 'dm', status: 'active' }],
          },
        ],
        bridge: {
          snapshot: async () => ({ campaign_id: projection.campaign_id, revision: projection.revision }),
          session_context: async () => ({ messages, latest_sequence: messages.length }),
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
      document.getElementById('session-title').textContent = 'A Night at the Inn';
      api.ensureSessionActivity({ sessionId: 'story-gm', sessionRole: 'dm', campaignId: projection.campaign_id });
      api.showSessionView();
      await api.renderPlayerProjection(projection.campaign_id, 'story-gm');
      api.renderSidebarState();
    },
    [restingProjection(), history.messages],
  );
  await page.locator('[data-view-mode="balanced"]').click();
  return { page, errors };
}

const shot = async (page, name, locator = null) => {
  if (!shots) return;
  fs.mkdirSync(shots, { recursive: true });
  if (locator) await locator.scrollIntoViewIfNeeded();
  await page.screenshot({ path: path.join(shots, `${name}.png`) });
};

test('a night at the inn reads as a player expects', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({
    headless: true,
    args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  try {
    const { page, errors } = await open(browser);
    const story = page.locator('#chronology');

    // The header names the world the campaign is in, not its rules configuration.
    assert.equal(await page.locator('#session-subtitle').innerText(), 'Severed Lands');

    // The GM's out-of-character note shows emphasis, not asterisks.
    const ooc = story.locator('.ooc-message').first();
    assert.equal(await ooc.locator('strong').first().innerText(), 'two skills');
    assert.doesNotMatch(await ooc.innerText(), /\*\*/);
    await shot(page, 'after-1-ooc-note', ooc);

    // One night's rest: one "Rest started" card and one "Rest completed" card, each listing the party.
    const cards = story.locator('.result-card');
    const titles = await cards.locator('.story-header').allInnerTexts();
    assert.deepEqual(
      titles.map((title) => title.toLowerCase()),
      ['rest started', 'time passed', 'rest completed', 'attack', 'attack', 'scene movement'],
    );
    const started = cards.nth(0);
    assert.equal(await started.getAttribute('data-card-layout'), 'group');
    assert.deepEqual(await started.locator('.result-card-members .result-card-name').allInnerTexts(), [
      'Ada Quill',
      'Bren Holt',
      'Corin Ash',
    ]);
    const startedText = await started.innerText();
    assert.match(startedText, /Long/);
    assert.match(startedText, /Sleep/);
    assert.doesNotMatch(startedText, /\blong\b|\bsleep\b/, 'engine values read as words');

    const completed = cards.nth(2);
    assert.equal(await completed.locator('.result-card-members > li').count(), 3);
    assert.match(
      await completed.locator('.result-card-members > li').first().innerText(),
      /Ada Quill[\s\S]*HP restored[\s\S]*6/,
    );
    await shot(page, 'after-2-rest-cards', completed);

    // What each recovered is one click away, under the creature's name.
    const recovered = completed.locator('details.result-card-details');
    assert.equal(await recovered.evaluate((details) => details.open), false);
    await recovered.locator('summary').click();
    assert.equal(await recovered.evaluate((details) => details.open), true);
    const recoveredText = await recovered.innerText();
    assert.match(recoveredText, /Ada Quill[\s\S]*Spell slot 1[\s\S]*Corin Ash[\s\S]*Second Wind/);
    assert.doesNotMatch(recoveredText, /Bren Holt/, 'a member with nothing recovered has no empty section');
    await shot(page, 'after-3-resources-recovered', recovered);

    // Negative cases: two attacks by different wolves stay two cards with their own rolls, and a
    // distance reads to a tenth of a foot.
    assert.equal(await cards.nth(3).getAttribute('data-card-layout'), 'roll');
    assert.equal(await cards.nth(4).getAttribute('data-card-layout'), 'roll');
    const moved = await cards.nth(5).innerText();
    assert.match(moved, /31\.6 ft/);
    assert.doesNotMatch(moved, /31\.62/);
    await shot(page, 'after-4-attacks-and-movement', cards.nth(5));

    // The weapon set reads "Dagger" and "Dagger (2nd)", never "copy".
    await page.locator('[role="tab"][data-workspace-panel="dnd-inventory"]').first().click();
    const offHand = page.locator('select.equipment-slot[data-equipment-set="melee"][data-equipment-slot="off_hand"]');
    await offHand.first().waitFor({ state: 'attached' });
    const options = await offHand.first().locator('option').allInnerTexts();
    assert.ok(options.includes('Dagger') && options.includes('Dagger (2nd)'), JSON.stringify(options));
    assert.ok(!options.some((option) => /copy/i.test(option)), JSON.stringify(options));
    assert.equal(await offHand.first().evaluate((select) => select.options[select.selectedIndex].text), 'Dagger (2nd)');
    await shot(page, 'after-5-inventory', offHand.first());
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
