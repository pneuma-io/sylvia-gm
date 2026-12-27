// Two creatures on one square: the player can pick either, with a mouse and by touch.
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
const ATTACK = surface.actions.find((action) => action.bindings?.target).id;
const shots = process.env.SYLVIA_SHARED_SPOT_SHOTS;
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

async function open(browser, projection, touch) {
  const page = loadTolerant(await browser.newPage({ viewport: { width: 1920, height: 1080 }, hasTouch: touch }));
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


for (const touch of [false, true]) {
  test(`either creature on one square can be picked by ${touch ? 'touch' : 'mouse'}`, { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await launch();
    try {
      const shared = later(projection, (next, map) => {
        const guard = map.entities.find(({ id }) => id === 'guard');
        const other = structuredClone(guard);
        Object.assign(other, { id: 'second', actor_ref: 'second', display: { ...other.display, label: 'Second' } });
        map.entities.push(other);
      });
      const { page, errors, map, press, aimed } = await open(browser, shared, touch);
      await press(ATTACK);
      for (const id of ['guard', 'second', 'guard']) {
        // The middle of the figure as it is drawn: a real press, on whatever is on top there.
        const box = await map.locator(`[data-tactical-entity="${id}"]`).first().boundingBox();
        const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
        await (touch ? page.touchscreen.tap(x, y) : page.mouse.click(x, y));
        await page.waitForFunction((id) => document.querySelector('.tactical-entity.target')?.dataset.tacticalEntity === id, id,
          { timeout: 5000 });
        assert.deepEqual(await aimed(), [id]);
        await page.waitForTimeout(250);
      }
      if (shots && !touch) await map.screenshot({ path: path.join(shots, 'shared-square.png') });
      assert.deepEqual(errors, []);
    } finally {
      await browser.close();
    }
  });
}
