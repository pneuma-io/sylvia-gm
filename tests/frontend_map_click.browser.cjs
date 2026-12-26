// A click on open ground, with a real mouse on the shipped page: the character is sent to the middle of
// the square clicked, for a move as for a spell's direction. A creature two squares wide, and an area an
// even number of squares across, go to a corner. The map is a real SRD Lite owner projection, its
// creatures moved to the middle of their squares.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');

const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));
const MAP = 'srd-coordinate-map';
const TYPES = { '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.svg': 'image/svg+xml' };

/** The shipped page on `projection`. The owner says yes to every action, except a place where the hero's
 * space would overlap another creature's: it refuses that in the rules' words. */
async function open(browser, projection) {
  const page = loadTolerant(await browser.newPage({ viewport: { width: 1920, height: 1080 } }));
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-click.test/**', async (route) => {
    const file = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    if (!fs.existsSync(path.join(frontend, file))) return route.abort();
    const body = frontendFile(file, { init: false, expose: { clickQA: ['state', 'wireControls', 'initSidebarResize',
      'renderRulesetPanelProjection', 'renderSidebarState', 'showSessionView', 'ensureSessionActivity'] } });
    await route.fulfill({ body, contentType: TYPES[path.extname(file)] || 'text/html' });
  });
  await page.goto('https://sylvia-click.test/app.html');
  await page.evaluate((projection) => {
    const api = window.clickQA;
    window.asked = [];
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    Object.assign(api.state, { view: 'session', activeCampaignId: projection.campaign_id, activeSessionId: 'gm',
      activeSessionRole: 'dm', activeSnapshot: { revision: projection.revision },
      campaigns: [{ campaign_id: projection.campaign_id, display_name: 'Click', lifecycle: 'active', turn_id: 'turn-1',
        sessions: [{ session_id: 'gm', role: 'dm', status: 'active' }] }],
      bridge: {
        snapshot: async () => ({ campaign_id: projection.campaign_id, revision: projection.revision }),
        campaign_panels: async () => projection,
        action_sequence: async () => null,
        compose_action_sequence: async () => null,
        player_action_availability: async (command) => {
          window.asked.push(...command.requests);
          const { entities } = projection.surfaces.find((surface) => surface.id === 'srd-coordinate-map').data;
          const wide = (body) => body.occupied_space.diameter;
          const hero = entities.find((body) => body.id === 'hero');
          const taken = ([x, y]) => entities.some((body) => body !== hero &&
            Math.max(Math.abs(body.position[0] - x), Math.abs(body.position[1] - y)) < (wide(body) + wide(hero)) / 2);
          return { campaign_id: projection.campaign_id, revision: command.expected_revision,
            results: command.requests.map(({ selection }) => (selection.aim_point && taken(selection.aim_point)
              ? { available: false, reason: "A willing move cannot end in another creature's occupied space." }
              : { available: true })) };
        },
      } });
    api.ensureSessionActivity({ sessionId: 'gm', sessionRole: 'dm', campaignId: projection.campaign_id });
    api.state.tacticalSelections['srd-coordinate-map'] = { actor: 'hero' };
    api.wireControls(); api.initSidebarResize(); api.showSessionView();
    api.renderRulesetPanelProjection(projection); api.renderSidebarState();
  }, projection);
  return { page, errors };
}

/** The projection with the hero in the middle of a square, `diameter` feet wide, and four spells. */
function fight(diameter) {
  const projection = structuredClone(fixture);
  const map = projection.surfaces.find((surface) => surface.id === MAP);
  const body = (id) => map.data.entities.find((entity) => entity.id === id);
  body('hero').position = [2.5, 2.5, 0];
  body('hero').occupied_space.diameter = diameter;
  body('guard').position = [2.5, 22.5, 0];
  const cast = (id, aimed) => ({ ...map.actions.find((action) => action.id === 'move-walk'), id, label: id,
    intent: 'cast_spell', bindings: { caster_state: 'actor', aimed, spell: 'spell', slot_resource: 'slot' } });
  map.actions.push(cast('cast-point', 'aim_point'), cast('cast-direction', 'orientation'));
  body('hero').castable_spells = [
    { spell: 'sleep', label: 'Sleep', targeting: { action: 'cast-point', shape: 'sphere', size: 5 } },
    { spell: 'web', label: 'Web', targeting: { action: 'cast-point', shape: 'cube', size: 20 } },
    { spell: 'cloud_of_daggers', label: 'Cloud of Daggers', targeting: { action: 'cast-point', shape: 'cube', size: 5 } },
    { spell: 'thunderwave', label: 'Thunderwave', targeting: { action: 'cast-direction', shape: 'cube', size: 15 } },
  ].map((choice) => ({ ...choice, slots: ['spell_slot_1'] }));
  return projection;
}

/** Presses the mouse on the map at the place [x, y], and gives the point the page then keeps. */
async function press(page, [x, y]) {
  const at = await page.locator(`[data-panel-id="${MAP}"] .tactical-world`).evaluate((world, [x, y]) => {
    const box = world.getBoundingClientRect();
    const spot = { x: box.left + ((x + 100) / 200) * box.width, y: box.top + ((y + 100) / 200) * box.height };
    return { ...spot, open: document.elementFromPoint(spot.x, spot.y) === world };
  }, [x, y]);
  assert.ok(at.open, `the map is open to a click at ${x}, ${y}`);
  await page.mouse.click(at.x, at.y);
  return chosen(page);
}
const chosen = (page) => page.evaluate((id) => window.clickQA.state.tacticalSelections[id].aim_point, MAP);

test('a click on open ground goes to the middle of the square', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors } = await open(browser, fight(5));
    const map = page.locator(`[data-panel-id="${MAP}"]`);
    await map.locator('[data-tactical-action="move-walk"]').click();
    // The middle of a square, and near each of its edges: one square, one place.
    for (const spot of [[17.5, 2.5], [15.4, 0.4], [19.6, 4.6]]) assert.deepEqual(await press(page, spot), [17.5, 2.5, 0]);
    // The owner is asked about that place, so the route and its feet are to there.
    await page.waitForFunction(() => window.asked.some(({ source, selection }) => source.action_id === 'move-walk' &&
      JSON.stringify(selection.aim_point) === '[17.5,2.5,0]'), null, { timeout: 5000 });
    // A round area keeps its corner. Readying Move again takes the same click to the square's middle.
    await map.locator('[data-cast-spell="sleep"]').click();
    assert.deepEqual(await press(page, [18.5, 3.5]), [20, 5, 0]);
    await map.locator('[data-tactical-action="move-walk"]').click();
    assert.deepEqual(await chosen(page), [17.5, 2.5, 0]);
    // A square area is drawn where it will be, over whole squares: Web over sixteen round a corner, and
    // Cloud of Daggers over the one clicked.
    const drawn = () => map.locator('[data-cast-area]').evaluate((area) => {
      const box = area.getBoundingClientRect();
      const world = area.closest('.tactical-world').getBoundingClientRect();
      const feet = (at, start, length) => Math.round(((at - start) / length) * 200 - 100);
      return [feet(box.left, world.left, world.width), feet(box.right, world.left, world.width),
        feet(box.top, world.top, world.height), feet(box.bottom, world.top, world.height)];
    });
    await map.locator('[data-cast-spell="web"]').click();
    assert.deepEqual(await press(page, [28.5, 3.5]), [30, 5, 0]);
    // The outline's own line is part of its box, so each side is read to the nearest square.
    const squares = async () => (await drawn()).map((side) => Math.round(side / 5) * 5);
    assert.deepEqual(await squares(), [20, 40, -5, 15]);
    assert.match(await map.innerText(), /Choose a center · 20 ft cube/);
    if (process.env.SYLVIA_WEBUI_QA_OUTPUT)
      await page.screenshot({ path: path.join(process.env.SYLVIA_WEBUI_QA_OUTPUT, 'web-drawn.png') });
    await map.locator('[data-cast-spell="cloud_of_daggers"]').click();
    assert.deepEqual(await press(page, [28.5, 3.5]), [27.5, 2.5, 0]);
    assert.deepEqual(await squares(), [25, 30, 0, 5]);
    // A direction runs through the middle of the square, so along a row it is straight.
    await map.locator('[data-cast-spell="thunderwave"]').click();
    assert.deepEqual(await press(page, [18.5, 3.5]), [17.5, 2.5, 0]);
    assert.deepEqual(errors, []);
    await page.close();
    // Two squares wide, it fills four squares round a corner.
    const wide = await open(browser, fight(10));
    await wide.page.locator(`[data-panel-id="${MAP}"] [data-tactical-action="move-walk"]`).click();
    assert.deepEqual(await press(wide.page, [18.5, 3.5]), [20, 5, 0]);
    assert.deepEqual(wide.errors, []);
  } finally {
    await browser.close();
  }
});

test('a free square between an ally and an enemy can be chosen to move to', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const projection = fight(5);
    const { entities } = projection.surfaces.find((surface) => surface.id === MAP).data;
    const guard = entities.find((body) => body.id === 'guard');
    guard.position = [22.5, 2.5, 0];
    entities.push({ ...structuredClone(guard), id: 'ally', position: [12.5, 2.5, 0] });
    const { page, errors } = await open(browser, projection);
    const map = page.locator(`[data-panel-id="${MAP}"]`);
    const go = (state) => page.locator(`.ruleset-map-panel .map-commit-strip [data-panel-action-id]${state}`);
    await map.locator('[data-tactical-action="move-walk"]').click();
    // The middle of the free square, then a little to each side: each corner is in a neighbour's space.
    for (const spot of [[17.5, 2.5], [16.6, 1.6], [18.4, 3.4]]) {
      // From the ally's own square, which is refused with the reason.
      await page.evaluate((id) => {
        const api = window.clickQA;
        api.state.tacticalSelections[id].aim_point = [12.5, 2.5, 0];
        api.renderRulesetPanelProjection(api.state.panelProjection);
      }, MAP);
      await go(':disabled[aria-description*="another creature\'s occupied space"]').waitFor({ timeout: 5000 });
      assert.deepEqual(await press(page, spot), [17.5, 2.5, 0]);
      await go(':enabled').waitFor({ timeout: 5000 });
    }
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
