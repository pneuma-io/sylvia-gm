// The names on the combat map, as drawn: each can be read, clear of every other name and token.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { chromium } = require('playwright');
const { TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile, APP_PARTS } = require('./frontend_sources.cjs');

const SERVED = ['app.html', ...APP_PARTS, 'app.css', 'panel-host.js', 'panel-workspace.js', 'shot-playback.js', 'campaign-plan-browser.js'];
const TYPES = { html: 'text/html', js: 'text/javascript', css: 'text/css' };

const body = (id, label, x, y, diameter = 5) => ({
  id,
  position: [x, y, 0],
  height: 6,
  footprint: { kind: 'box', half_extents: [0.4, 0.4] },
  occupied_space: { status: 'declared', diameter },
  display: { label },
});

/** Draw `entities` and say, for each, its token's circle and its name's box, or null when it isn't drawn. */
async function drawn(page, entities, selection = {}) {
  await page.evaluate(
    ({ entities, selection }) => {
      document.getElementById('connecting-overlay').classList.add('hidden');
      document.getElementById('session-frame').style.display = 'flex';
      const api = window.mapNamesTest;
      Object.assign(api.state, {
        activeCampaignId: 'names', activeSessionId: 'names-session', activeSessionRole: 'dm',
        activeSnapshot: { revision: 1 }, view: 'session', tacticalSelections: {},
      });
      api.renderRulesetPanelProjection({
        campaign_id: 'names', ruleset_id: 'names', revision: 1, shot_effects: [],
        player_control: { available: false, actors: [] },
        surfaces: [{ id: 'map', title: 'Map', renderer: 'coordinate_map', minimum_size: 320, default_size: 620, actions: [],
          data: { map_revision: 1, selection, geometry: [], terrain: [], zones: [], objectives: [], entities,
            map: { id: 'road', bounds: { min: [-60, -30, 0], max: [60, 30, 20] }, grid: { cell_size: 5, unit: 'ft', origin: [-60, -30] } } } }],
      });
    },
    { entities, selection },
  );
  return places(page);
}

const places = (page) =>
  page.locator('[data-tactical-entity]').evaluateAll((nodes) =>
    nodes.map((node) => {
      const token = node.getBoundingClientRect();
      const label = node.querySelector('.map-name-label');
      const name = label.getBoundingClientRect();
      return {
        id: node.dataset.tacticalEntity,
        text: label.textContent,
        token: { x: token.left + token.width / 2, y: token.top + token.height / 2, reach: token.width / 2 },
        name: name.width ? { left: name.left, right: name.right, top: name.top, bottom: name.bottom } : null,
        cut: label.scrollWidth > label.clientWidth,
      };
    }),
  );

/** Every pair where a name is drawn over another name or another token. A pixel is let pass for rounding. */
function covered(all) {
  const found = [];
  for (const one of all) {
    if (!one.name) continue;
    const { left, right, top, bottom } = one.name;
    for (const other of all) {
      if (other === one) continue;
      const { x, y, reach } = other.token;
      const aside = Math.hypot(x - Math.min(Math.max(x, left), right), y - Math.min(Math.max(y, top), bottom));
      if (aside < reach - 1) found.push(`${one.text} over the token of ${other.text}`);
      const name = other.name;
      if (name && left < name.right - 1 && name.left < right - 1 && top < name.bottom - 1 && name.top < bottom - 1)
        found.push(`${one.text} over the name of ${other.text}`);
    }
  }
  return found;
}

test('names on the map stay clear of other names and tokens', { timeout: TEST_TIMEOUT_MS }, async (t) => {
  const browser = await chromium.launch({
    headless: true,
    channel: process.platform === 'win32' ? 'msedge' : undefined,
    args: ['--disable-gpu'],
  });
  try {
    const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
    await page.route('https://sylvia-map-names.test/**', async (route) => {
      const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
      if (!SERVED.includes(name)) return route.abort();
      const expose = { mapNamesTest: ['state', 'renderRulesetPanelProjection'] };
      await route.fulfill({ body: frontendFile(name, { init: false, expose }), contentType: TYPES[name.split('.').pop()] });
    });
    await page.goto('https://sylvia-map-names.test/');

    await t.test('a fight that opens with allies and enemies on neighbouring squares shows every name whole', async () => {
      const all = await drawn(page, [
        body('kest', 'Kest Wren', -32.5, 2.5),
        body('bram', 'Bram Alder', -27.5, -2.5),
        body('grey', 'Grey wolf', 27.5, 2.5),
        body('scarred', 'Scarred wolf', 32.5, -2.5),
        body('young', 'Young wolf', 37.5, 2.5),
      ]);
      assert.deepEqual(covered(all), []);
      for (const { text, name, cut } of all) assert.ok(name && !cut, `${text} can be read whole`);
    });

    const bunch = [
      body('a', 'Scarred wolf', 0, 0),
      body('b', 'Grey wolf', 5, 0),
      body('c', 'Young wolf', 10, 0),
      body('d', 'Bram Alder', 0, 5),
      body('e', 'Kest Wren', 5, 5),
      body('f', 'Old ogre', 12.5, 7.5, 10),
    ];
    await t.test('six creatures side by side cover nobody', async () => {
      const all = await drawn(page, bunch);
      assert.deepEqual(covered(all), []);
      t.diagnostic(all.map(({ text, name, cut }) => `${text}: ${name ? (cut ? 'cut' : 'whole') : 'not drawn'}`).join(', '));
    });

    await t.test('a name with no room shows when its creature is pointed at or chosen', async () => {
      // Someone shut in on every side.
      const ring = [[-5, -5], [0, -5], [5, -5], [-5, 0], [5, 0], [-5, 5], [0, 5], [5, 5]];
      const crowd = [body('middle', 'Kest Wren', 0, 0), ...ring.map(([x, y], index) => body(`wolf-${index}`, `Wolf ${index}`, x, y))];
      const middle = (all) => all.find(({ id }) => id === 'middle');
      let all = await drawn(page, crowd);
      assert.deepEqual(covered(all), []);
      assert.equal(middle(all).name, null);
      await page.locator('[data-tactical-entity="middle"]').hover();
      assert.ok(middle(await places(page)).name, 'pointed at');
      await page.mouse.move(0, 0);
      assert.equal(middle(await places(page)).name, null);
      all = await drawn(page, crowd, { target: 'middle' });
      assert.ok(middle(all).name, 'chosen');
    });
    if (process.env.SHOTS) {
      await drawn(page, bunch);
      await page.locator('.tactical-scroll').screenshot({ path: `${process.env.SHOTS}/names-bunch.png` });
    }
  } finally {
    await browser.close();
  }
});
