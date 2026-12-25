// The Combat map drawn with each creature's side as the owner gives it: the token's colour is that
// side, whatever kind of creature it is, and it is the colour the Encounter panel uses too.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const { chromium } = require('playwright');
const { TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile, APP_PARTS } = require('./frontend_sources.cjs');
const shots = process.env.SYLVIA_TEST_SHOTS;

const FILES = ['app.html', 'app.css', ...APP_PARTS, 'panel-workspace.js', 'shot-playback.js', 'panel-host.js',
  'campaign-plan-browser.js', 'assets/sylvia-portrait.png'];
const TYPES = { js: 'text/javascript', css: 'text/css', png: 'image/png', html: 'text/html' };

test('a token has the colour of the side the owner gives', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({
    headless: true, channel: process.platform === 'win32' ? 'msedge' : undefined, args: ['--disable-gpu'],
  });
  try {
    const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.route('https://sylvia-sides.test/**', async (route) => {
      const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
      if (!FILES.includes(name)) return route.abort();
      const body = frontendFile(name, { init: false, expose: { sides: ['state', 'renderRulesetPanelProjection'] } });
      await route.fulfill({ body, contentType: TYPES[name.split('.').pop()] });
    });
    await page.goto('https://sylvia-sides.test/');
    await page.evaluate(() => {
      document.getElementById('connecting-overlay').classList.add('hidden');
      const frame = document.getElementById('session-frame');
      frame.style.display = 'flex';
      frame.classList.add('left-sidebar-collapsed');
      frame.style.setProperty('--sidebar-width', '700px');
      Object.assign(window.sides.state, {
        activeCampaignId: 'sides', activeSessionId: 'sides-dm', activeSessionRole: 'dm', view: 'session',
        activeSnapshot: { revision: 1 },
      });
      const people = [
        ['hero', 'Journey Hero', 'ally', 'character'], ['steed', 'Steed', 'ally', 'monster'],
        ['guard', 'Town Guard', 'ally', 'monster'], ['wolf', 'Wolf', 'hostile', 'monster'],
        ['rival', 'Rival', 'hostile', 'character'], ['keeper', 'Innkeeper', 'neutral', 'monster'],
      ];
      const entities = Object.fromEntries(people.map(([id, name, , kind]) =>
        [id, { name, creature_kind: kind, hp: 9, max_hp: 9, conditions: [], resources: {} }]));
      const order = people.map(([id]) => ({ entity_id: id }));
      const bodies = people.map(([id, label, side], index) => ({
        id, actor_ref: id, position: [index * 8 - 20, 0, 0], height: 6, facing: [1, 0], active: true,
        footprint: { kind: 'box', half_extents: [2, 2] }, display: { label, kind: 'creature', side },
      }));
      window.sides.renderRulesetPanelProjection({
        campaign_id: 'sides', revision: 1, shot_effects: [],
        player_control: { available: true, actors: [{ id: 'hero', name: 'Journey Hero' }] },
        surfaces: [
          { id: 'party', title: 'Party', renderer: 'party', actions: [], data: {
            participants: [{ id: 'hero', kind: 'character', data: { name: 'Journey Hero', level: 2 } }], entities } },
          { id: 'encounter', title: 'Encounter', renderer: 'encounter', actions: [], data: { entities, combat: {
            encounter_active: true, turn_active: true, current_actor: 'hero', group_order: true, order } } },
          { id: 'map', title: 'Combat map', renderer: 'coordinate_map', minimum_size: 96, default_size: 440, actions: [],
            data: { map_revision: 1, map: { id: 'road', bounds: { min: [-30, -20, 0], max: [30, 20, 20] },
              grid: { cell_size: 5, unit: 'ft', origin: [-30, -20] } }, selection: { actor: 'hero' }, entities: bodies,
            geometry: [], terrain: [], zones: [], objectives: [] } },
        ],
      });
    });
    const drawn = await page.locator('.ruleset-map-panel [data-tactical-entity]').evaluateAll((nodes) =>
      Object.fromEntries(nodes.map((node) =>
        [node.dataset.tacticalEntity, [node.dataset.tone, getComputedStyle(node).borderTopColor]])));
    if (shots) await page.locator('.ruleset-map-panel').screenshot({ path: path.join(shots, 'map-sides.png') });
    const tones = Object.fromEntries(Object.entries(drawn).map(([id, [tone]]) => [id, tone]));
    assert.deepEqual(tones, {
      hero: 'ally', steed: 'ally', guard: 'ally', wolf: 'hostile', rival: 'hostile', keeper: 'neutral' });
    const colour = (id) => drawn[id][1];
    assert.equal(colour('guard'), colour('steed'));
    assert.equal(colour('wolf'), colour('rival'));
    assert.equal(new Set([colour('guard'), colour('wolf'), colour('keeper')]).size, 3, JSON.stringify(drawn));
    const ladder = await page.locator('[data-panel-id="encounter"] [data-panel-entity]').evaluateAll((nodes) =>
      Object.fromEntries(nodes.map((node) => [node.dataset.panelEntity, node.dataset.tone])));
    assert.deepEqual(ladder, tones);
    assert.equal(await page.locator('[data-contact-entity]').count(), 0, 'the Encounter panel already lists them');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
