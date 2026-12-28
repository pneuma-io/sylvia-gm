// The map as the owner serves it (`a_map_shows_the_sides_the_rules_work_out` in player_options.rs
// saves it and fails if it changes), drawn by the page. Three creatures have no side recorded: one of
// the crew is green, one in the race red, one only looking on grey. The Encounter panel agrees.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const { chromium } = require('playwright');
const { TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile, APP_PARTS } = require('./frontend_sources.cjs');
const shots = process.env.SYLVIA_TEST_SHOTS;
const surface = require('./fixtures/map_sides_surface.json');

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
    await page.evaluate((map) => {
      document.getElementById('connecting-overlay').classList.add('hidden');
      const frame = document.getElementById('session-frame');
      frame.style.display = 'flex';
      frame.classList.add('left-sidebar-collapsed');
      frame.style.setProperty('--sidebar-width', '700px');
      Object.assign(window.sides.state, {
        activeCampaignId: 'sides', activeSessionId: 'sides-dm', activeSessionRole: 'dm', view: 'session',
        activeSnapshot: { revision: 1 },
      });
      // One of each kind, so that a colour made from the kind instead of the side would show.
      const kinds = { ann: 'character', cy: 'monster', di: 'monster', bo: 'monster', fay: 'character', gus: 'monster' };
      const entities = Object.fromEntries(Object.entries(kinds).map(([id, creature_kind]) =>
        [id, { name: id, creature_kind, hp: 9, max_hp: 9, conditions: [], resources: {} }]));
      const order = Object.keys(kinds).map((id) => ({ entity_id: id }));
      window.sides.projection = {
        campaign_id: 'sides', revision: 1, shot_effects: [],
        player_control: { available: true, actors: [{ id: 'ann', name: 'Ann' }] },
        surfaces: [
          { id: 'party', title: 'Party', renderer: 'party', actions: [], data: {
            participants: [{ id: 'ann', kind: 'character', data: { name: 'Ann', level: 2 } }], entities } },
          { id: 'encounter', title: 'Encounter', renderer: 'encounter', actions: [], data: { entities, combat: {
            encounter_active: true, turn_active: true, current_actor: 'ann', group_order: true, order } } },
          map,
        ],
      };
      window.sides.renderRulesetPanelProjection(window.sides.projection);
    }, surface);
    const drawn = await page.locator('.ruleset-map-panel [data-tactical-entity]').evaluateAll((nodes) =>
      Object.fromEntries(nodes.map((node) =>
        [node.dataset.tacticalEntity.replace('boat-', ''), [node.dataset.tone, getComputedStyle(node).borderTopColor]])));
    if (shots) await page.locator('.ruleset-map-panel').screenshot({ path: path.join(shots, 'map-sides.png') });
    const tones = Object.fromEntries(Object.entries(drawn).map(([id, [tone]]) => [id, tone]));
    assert.deepEqual(tones, {
      ann: 'ally', cy: 'hostile', di: 'neutral', bo: 'ally', fay: 'hostile', gus: 'neutral' });
    const colour = (id) => drawn[id][1];
    for (const [one, other] of [['ann', 'bo'], ['cy', 'fay'], ['di', 'gus']]) assert.equal(colour(one), colour(other));
    assert.equal(new Set(['ann', 'cy', 'di'].map(colour)).size, 3, JSON.stringify(drawn));
    const ladder = await page.locator('[data-panel-id="encounter"] [data-panel-entity]').evaluateAll((nodes) =>
      Object.fromEntries(nodes.map((node) => [node.dataset.panelEntity, node.dataset.tone])));
    assert.deepEqual(ladder, tones);
    assert.equal(await page.locator('[data-contact-entity]').count(), 0, 'the Encounter panel already lists them');
    // An enemy the Encounter panel doesn't list stays under Contacts: one out of the turn order, and every one
    // while no fight is on. The panel's data holds each creature all the same.
    const contacts = async (combat) => {
      await page.evaluate((fight) => {
        const { projection, state, renderRulesetPanelProjection } = window.sides;
        const next = structuredClone(projection);
        next.revision = state.activeSnapshot.revision += 1;
        next.surfaces.find(({ id }) => id === 'encounter').data.combat = fight;
        window.sides.projection = next;
        renderRulesetPanelProjection(next);
      }, combat);
      return page.locator('[data-contact-entity]').evaluateAll((nodes) => nodes.map((node) => node.dataset.contactEntity));
    };
    const order = ['ann', 'fay'].map((id) => ({ entity_id: id }));
    assert.deepEqual(await contacts({ encounter_active: true, current_actor: 'ann', order }), ['cy']);
    assert.deepEqual(await contacts({ encounter_active: false, order: [] }), ['cy', 'fay']);
    assert.deepEqual(await contacts({ encounter_active: false, current_actor: 'cy', order }), ['cy', 'fay'], 'a fight that ended');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
