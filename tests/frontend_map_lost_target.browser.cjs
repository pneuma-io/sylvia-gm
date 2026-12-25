// A creature that goes down, or leaves the map, stops being what the player's next attack is aimed at,
// and the map says what became of it. A creature picked while it is already down stays picked for that action and
// turn only.
// The map is a real SRD Lite owner projection and the page is the shipped one.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');

const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const projection = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));
const surface = projection.surfaces.find(({ actions }) => actions.some((action) => action.spatial_preview));
const MAP = surface.id;
// The first action aimed at a creature.
const ATTACK = surface.actions.find((action) => action.bindings?.target).id;
const WALK = surface.actions.find((action) => action.id.includes('walk')).id;
const shots = process.env.SYLVIA_LOST_TARGET_SHOTS;
const TYPES = { '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.svg': 'image/svg+xml' };

/** The projection at a later revision, after `change` to a copy of it. */
function later(before, change) {
  const next = structuredClone(before);
  next.revision += 1;
  const map = next.surfaces.find(({ id }) => id === MAP).data;
  map.map_revision += 1;
  change(next, map);
  return next;
}
const dies = (id) => (next) => {
  for (const { data } of next.surfaces) if (data?.entities?.[id]) Object.assign(data.entities[id], { hp: 0 });
};

async function open(browser) {
  const page = loadTolerant(await browser.newPage({ viewport: { width: 1920, height: 1080 } }));
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-target.test/**', async (route) => {
    const file = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    if (!fs.existsSync(path.join(frontend, file))) return route.abort();
    const body = frontendFile(file, { init: false, expose: { targetQA: ['state', 'wireControls', 'initSidebarResize',
      'renderRulesetPanelProjection', 'renderSidebarState', 'showSessionView', 'ensureSessionActivity'] } });
    await route.fulfill({ body, contentType: TYPES[path.extname(file)] || 'text/html' });
  });
  await page.goto('https://sylvia-target.test/app.html');
  await page.evaluate((projection) => {
    const api = window.targetQA;
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    const now = () => api.state.panelProjection || projection;
    Object.assign(api.state, { view: 'session', activeCampaignId: projection.campaign_id, activeSessionId: 'gm',
      activeSessionRole: 'dm', activeSnapshot: { revision: projection.revision },
      campaigns: [{ campaign_id: projection.campaign_id, display_name: 'Aim', lifecycle: 'active', turn_id: 'turn-1',
        sessions: [{ session_id: 'gm', role: 'dm', status: 'active' }] }],
      bridge: {
        snapshot: async () => ({ campaign_id: projection.campaign_id, revision: now().revision }),
        campaign_panels: async () => now(),
        action_sequence: async () => null,
        // The rules' check says yes to everything: here only the page can stop an attack.
        player_action_availability: async (command) => ({ campaign_id: projection.campaign_id,
          revision: command.expected_revision, results: command.requests.map(() => ({ available: true })) }),
      } });
    api.ensureSessionActivity({ sessionId: 'gm', sessionRole: 'dm', campaignId: projection.campaign_id });
    api.wireControls(); api.initSidebarResize(); api.showSessionView();
    api.renderRulesetPanelProjection(projection); api.renderSidebarState();
  }, projection);
  const map = page.locator(`[data-panel-id="${MAP}"]`);
  return {
    page, errors, map,
    strip: map.locator('.map-commit-strip'),
    press: (action) => map.locator(`[data-tactical-action="${action}"]`).click(),
    pick: (id) => map.locator(`[data-tactical-entity="${id}"]`).first().click(),
    show: (next) => page.evaluate((next) => {
      window.targetQA.state.activeSnapshot = { revision: next.revision };
      window.targetQA.renderRulesetPanelProjection(next);
    }, next),
    aimed: () => map.locator('.tactical-entity.target').evaluateAll((tokens) => tokens.map((token) => token.dataset.tacticalEntity)),
  };
}
const launch = () => chromium.launch({ headless: true, args: ['--disable-gpu'],
  channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });

for (const [what, change, words] of [
  ['goes down', dies('guard'), 'Guard is down.'],
  ['leaves the map', (next, map) => { map.entities = map.entities.filter(({ id }) => id !== 'guard'); }, 'Guard is no longer on the map.'],
]) {
  test(`a target that ${what} is let go, and the map says so`, { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await launch();
    try {
      const { page, errors, map, strip, press, pick, show, aimed } = await open(browser);
      await press(ATTACK);
      await pick('guard');
      assert.deepEqual(await aimed(), ['guard']);
      await strip.locator('[data-panel-action-id]:not([aria-disabled="true"]):not([disabled])').waitFor();
      const after = later(projection, change);
      await show(after);
      await show(later(after, () => {}));
      await press(ATTACK);
      if (shots) await page.screenshot({ path: path.join(shots, `target-${what.replaceAll(' ', '-')}.png`) });
      assert.deepEqual(await aimed(), [], 'nobody is aimed at');
      await strip.getByText(words).waitFor();
      const queue = strip.locator('[data-panel-action-id]');
      assert.ok(await queue.evaluateAll((buttons) => buttons.every((button) => button.disabled || button.getAttribute('aria-disabled') === 'true')),
        'the attack can’t be queued');
      if (what === 'goes down') {
        // Picked on purpose, a creature that is already down stays picked from one draw to the next.
        await pick('guard');
        await show(later(later(after, () => {}), () => {}));
        assert.deepEqual(await aimed(), ['guard']);
        assert.doesNotMatch(await map.innerText(), /is down\./);
        // The next turn, and another action, start without it.
        await show(later(after, (next) => {
          next.revision += 5;
          next.surfaces.find(({ renderer }) => renderer === 'encounter').data.combat.round += 1;
        }));
        assert.deepEqual(await aimed(), [], 'the next turn');
        await pick('guard');
        assert.deepEqual(await aimed(), ['guard']);
        await press(WALK);
        assert.deepEqual(await aimed(), [], 'another action');
        // A click on the body to walk there is a destination, not a target.
        await pick('guard');
        assert.deepEqual(await aimed(), [], 'a walk');
        await press(ATTACK);
        assert.deepEqual(await aimed(), [], 'the attack after the walk');
      }
      assert.deepEqual(errors, []);
    } finally {
      await browser.close();
    }
  });
}
