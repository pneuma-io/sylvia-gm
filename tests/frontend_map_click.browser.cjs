// A click on open ground, with a real mouse and by touch on the shipped page: the character goes exactly
// where the player clicks, for a move as for a spell. The map is a real SRD Lite owner projection.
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
const HERO = [2.5, 2.5, 0];
const launch = () => chromium.launch({ headless: true, args: ['--disable-gpu'],
  channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });

/** The projection with the hero at HERO, `left` feet to move, and three area spells. */
function fight(left = 30) {
  const projection = structuredClone(fixture);
  const map = projection.surfaces.find((surface) => surface.id === MAP);
  const body = (id) => map.data.entities.find((entity) => entity.id === id);
  body('hero').position = [...HERO];
  body('guard').position = [2.5, 22.5, 0];
  const { combat } = projection.surfaces.find((surface) => surface.renderer === 'encounter').data;
  Object.assign(combat, { encounter_active: true, turn_active: true, active_actor: 'hero', movement_remaining: left });
  const cast = (id, aimed) => ({ ...map.actions.find((action) => action.id === 'move-walk'), id, label: id,
    intent: 'cast_spell', bindings: { caster_state: 'actor', aimed, spell: 'spell', slot_resource: 'slot' } });
  map.actions.push(cast('cast-point', 'aim_point'), cast('cast-direction', 'orientation'));
  body('hero').castable_spells = [
    { spell: 'sleep', label: 'Sleep', targeting: { action: 'cast-point', shape: 'sphere', size: 5 } },
    { spell: 'web', label: 'Web', targeting: { action: 'cast-point', shape: 'cube', size: 20 } },
    { spell: 'thunderwave', label: 'Thunderwave', targeting: { action: 'cast-direction', shape: 'cube', size: 15 } },
  ].map((choice) => ({ ...choice, slots: ['spell_slot_1'] }));
  return projection;
}

/** The shipped page on `projection`. The owner refuses a move that is longer than what is left, as the
 * rules do, to the billionth of a foot, or that puts the body over the edge of the map. */
async function open(browser, projection, context = { viewport: { width: 1920, height: 1080 } }) {
  const page = loadTolerant(await browser.newPage(context));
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
  await page.evaluate(({ projection, MAP }) => {
    const api = window.clickQA;
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    const { data } = projection.surfaces.find((surface) => surface.id === MAP);
    const hero = data.entities.find((body) => body.id === 'hero');
    const { combat } = projection.surfaces.find((surface) => surface.renderer === 'encounter').data;
    const { min, max } = data.map.bounds;
    const refusal = ({ source, selection }) => {
      const at = selection.aim_point;
      if (source.action_id !== 'move-walk' || !at) return '';
      if (Math.hypot(at[0] - hero.position[0], at[1] - hero.position[1]) > combat.movement_remaining + 1e-9)
        return 'The creature does not have enough movement remaining.';
      const half = hero.footprint.half_extents;
      return [0, 1].some((axis) => at[axis] - half[axis] < min[axis] - 1e-9 || at[axis] + half[axis] > max[axis] + 1e-9)
        ? 'The way there is blocked.' : '';
    };
    Object.assign(api.state, { view: 'session', activeCampaignId: projection.campaign_id, activeSessionId: 'gm',
      activeSessionRole: 'dm', activeSnapshot: { revision: projection.revision },
      campaigns: [{ campaign_id: projection.campaign_id, display_name: 'Click', lifecycle: 'active', turn_id: 'turn-1',
        sessions: [{ session_id: 'gm', role: 'dm', status: 'active' }] }],
      bridge: {
        snapshot: async () => ({ campaign_id: projection.campaign_id, revision: projection.revision }),
        campaign_panels: async () => projection,
        action_sequence: async () => null,
        compose_action_sequence: async () => null,
        player_action_availability: async (command) => ({ campaign_id: projection.campaign_id,
          revision: command.expected_revision, results: command.requests.map((request) => {
            const reason = refusal(request);
            return reason ? { available: false, reason } : { available: true };
          }) }),
      } });
    api.ensureSessionActivity({ sessionId: 'gm', sessionRole: 'dm', campaignId: projection.campaign_id });
    api.state.tacticalSelections[MAP] = { actor: 'hero' };
    api.wireControls(); api.initSidebarResize(); api.showSessionView();
    api.renderRulesetPanelProjection(projection); api.renderSidebarState();
  }, { projection, MAP });
  return { page, errors, map: page.locator(`[data-panel-id="${MAP}"]`) };
}

/** Clicks, or taps, the map at the place [x, y]; gives the point the page then keeps and the place the
 * pointer was really on, since a pointer stands on whole pixels. */
async function press(page, [x, y], tap = false) {
  const at = await page.locator(`[data-panel-id="${MAP}"] .tactical-world`).evaluate((world, [x, y]) => {
    const spot = () => {
      const box = world.getBoundingClientRect();
      return { x: Math.round(box.left + ((x + 100) / 200) * box.width), y: Math.round(box.top + ((y + 100) / 200) * box.height), box };
    };
    const { x: left, y: top } = spot();
    if (left < 0 || top < 0 || left >= innerWidth || top >= innerHeight || document.elementFromPoint(left, top) !== world) {
      const scroll = world.closest('.tactical-scroll') || world.parentElement;
      const view = scroll.getBoundingClientRect();
      scroll.scrollLeft += left - (view.left + view.width / 2);
      scroll.scrollTop += top - (view.top + view.height / 2);
    }
    const { x: px, y: py, box } = spot();
    return { x: px, y: py, open: document.elementFromPoint(px, py) === world,
      ground: [((px - box.left) / box.width) * 200 - 100, ((py - box.top) / box.height) * 200 - 100] };
  }, [x, y]);
  assert.ok(at.open, `the map is open to a click at ${x}, ${y}`);
  await (tap ? page.touchscreen.tap(at.x, at.y) : page.mouse.click(at.x, at.y));
  return { point: await chosen(page), ground: at.ground };
}
const chosen = (page) => page.evaluate((id) => window.clickQA.state.tacticalSelections[id].aim_point, MAP);
/** The chosen point is the place clicked, to a tenth of a foot, at the hero's height. */
const there = ({ point, ground }, label) => {
  for (const axis of [0, 1])
    assert.ok(Math.abs(point[axis] - ground[axis]) <= 0.0501, `${label}: clicked ${ground}, chose ${point}`);
  assert.equal(point[2], 0, label);
};
const feet = (point) => Math.hypot(point[0] - HERO[0], point[1] - HERO[1]);
const go = (map, state) => map.locator(`.map-commit-strip [data-panel-action-id]${state}`);

for (const [name, context, tap] of [
  ['a mouse click', undefined, false],
  ['a tap', { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true }, true],
]) test(`${name} on open ground chooses that very place`, { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors, map } = await open(browser, fight(), context);
    await map.locator('[data-tactical-action="move-walk"]').first().click();
    // Off the grid's lines and off the middles of its squares alike; the feet shown are the feet to there.
    for (const spot of [[16.2, 3.9], [18.8, -1.3], [9.4, 11.7]]) {
      const pressed = await press(page, spot, tap);
      there(pressed, `a move to ${spot}`);
      await go(map, ':enabled').waitFor({ timeout: 5000 });
      assert.match(await map.locator('.map-commit-strip').innerText(), new RegExp(`Moves ${Math.round(feet(pressed.point) * 10) / 10} ft `));
    }
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('the last feet of a move are never refused for a rounding, and past them the rules say so', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    for (const left of [30, 17.6]) {
      const { page, errors, map } = await open(browser, fight(left));
      await map.locator('[data-tactical-action="move-walk"]').first().click();
      let last = 0;
      for (const [way, label] of [[[1, 0], 'along a line'], [[0.6, -0.8], 'at an angle'], [[-0.8, -0.6], 'the other way']]) {
        for (const beyond of [-0.6, -0.2, 0.05, 0.2, 0.35]) {
          const pressed = await press(page, way.map((part, axis) => HERO[axis] + part * (left + beyond)));
          const text = `${label}, ${left} ft left, ${beyond} beyond`;
          if (feet(pressed.ground) <= left - 0.1) there(pressed, text);
          else assert.ok(feet(pressed.point) > left - 0.15 && feet(pressed.point) <= left + 1e-9, `${text}: ${feet(pressed.point)}`);
          await go(map, ':enabled').waitFor({ timeout: 5000 });
          last = Math.max(last, feet(pressed.point));
        }
        const far = await press(page, way.map((part, axis) => HERO[axis] + part * (left + 1.5)));
        there(far, `${label}, clearly too far`);
        await go(map, ':disabled[aria-description*="movement"]').waitFor({ timeout: 5000 });
      }
      assert.ok(last > left - 0.05, 'a straight line may use every foot');
      assert.deepEqual(errors, []);
      await page.close();
    }
  } finally { await browser.close(); }
});

test('a click at the edge keeps the character on the map', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const projection = fight(500);
    const { page, errors, map } = await open(browser, projection);
    const { data } = projection.surfaces.find((surface) => surface.id === MAP);
    const [half] = data.entities.find((body) => body.id === 'hero').footprint.half_extents;
    await map.locator('[data-tactical-action="move-walk"]').first().click();
    const { point } = await press(page, [99.95, 40]);
    assert.ok(Math.abs(point[0] - (100 - half)) < 1e-9, `${point} stands whole on the map`);
    await go(map, ':enabled').waitFor({ timeout: 5000 });
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('a spell is aimed where the player clicks, and a square area is drawn where it will be', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors, map } = await open(browser, fight());
    const drawn = () => map.locator('[data-cast-area]').evaluate((area) => {
      const box = area.getBoundingClientRect();
      const world = area.closest('.tactical-world').getBoundingClientRect();
      const at = (value, start, length) => ((value - start) / length) * 200 - 100;
      return [at((box.left + box.right) / 2, world.left, world.width), at((box.top + box.bottom) / 2, world.top, world.height),
        at(box.right, world.left, world.width) - at(box.left, world.left, world.width)];
    });
    for (const [spell, words, wide] of [['sleep', /Choose a center · 5 ft sphere/, 10], ['web', /Choose a center · 20 ft cube/, 20]]) {
      await map.locator(`[data-cast-spell="${spell}"]`).first().click();
      const pressed = await press(page, [28.7, 6.2]);
      there(pressed, spell);
      assert.match(await map.innerText(), words);
      const [x, y, width] = await drawn();
      assert.ok(Math.hypot(x - pressed.point[0], y - pressed.point[1]) < 0.2 && Math.abs(width - wide) < 0.7,
        `${spell} is drawn at ${x}, ${y}, ${width} wide`);
      if (process.env.SYLVIA_WEBUI_QA_OUTPUT)
        await page.screenshot({ path: path.join(process.env.SYLVIA_WEBUI_QA_OUTPUT, `${spell}-drawn.png`) });
    }
    // Beyond the movement left, an area is still aimed at the place itself.
    there(await press(page, [32.7, 2.9]), 'an area is no move');
    await map.locator('[data-cast-spell="thunderwave"]').first().click();
    there(await press(page, [18.8, 4.1]), 'a direction');
    assert.match(await map.innerText(), /Choose a direction · 15 ft cube/);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});
