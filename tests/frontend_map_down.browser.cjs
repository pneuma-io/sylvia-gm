// The figures of a standing, a downed, an unconscious and a dead creature, drawn by the shipped page: each
// can be told from the others without its colour, and a downed creature still shows that it was chosen.
// The map is a real SRD Lite owner projection.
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
const shots = process.env.SYLVIA_DOWN_SHOTS;
const TYPES = { '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.svg': 'image/svg+xml' };

/** The fight with six figures side by side; every one looks east. */
function fight() {
  const projection = structuredClone(fixture);
  const find = (renderer) => projection.surfaces.find((item) => item.renderer === renderer).data;
  const map = find('coordinate_map');
  const records = find('encounter').entities;
  const body = map.entities.find(({ id }) => id === 'hero');
  const people = {
    hero: ['Hero', { hp: 0, conditions: ['unconscious', 'prone'] }],
    standing: ['Standing', { creature_kind: 'character' }],
    sleeper: ['Sleeper', { conditions: ['unconscious'] }],
    fallen: ['Fallen', { creature_kind: 'character', hp: 0, is_alive: false }],
    guard: ['Guard', {}],
    beaten: ['Beaten', { hp: 0 }],
  };
  map.entities = Object.entries(people).map(([id, [label, facts]], index) => {
    records[id] = { ...structuredClone(records[id] || records.guard), ...facts };
    return { ...structuredClone(body), id, actor_ref: id, position: [index * 15 - 35, 0, 0], facing: [1, 0],
      display: { label, kind: 'unit', side: ['hero', 'standing', 'fallen'].includes(id) ? 'party' : 'enemy' } };
  });
  return projection;
}

async function open(browser, projection) {
  const page = loadTolerant(await browser.newPage({ viewport: { width: 1920, height: 1080 } }));
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-down.test/**', async (route) => {
    const file = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    if (!fs.existsSync(path.join(frontend, file))) return route.abort();
    const body = frontendFile(file, { init: false, expose: { downQA: ['state', 'wireControls', 'initSidebarResize',
      'renderRulesetPanelProjection', 'renderSidebarState', 'showSessionView', 'ensureSessionActivity'] } });
    await route.fulfill({ body, contentType: TYPES[path.extname(file)] || 'text/html' });
  });
  await page.goto('https://sylvia-down.test/app.html');
  await page.evaluate(({ projection, map }) => {
    const api = window.downQA;
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    Object.assign(api.state, { view: 'session', activeCampaignId: projection.campaign_id, activeSessionId: 'gm',
      activeSessionRole: 'dm', activeSnapshot: { revision: projection.revision },
      campaigns: [{ campaign_id: projection.campaign_id, display_name: 'Down', lifecycle: 'active', turn_id: 'turn-1',
        sessions: [{ session_id: 'gm', role: 'dm', status: 'active' }] }],
      bridge: {
        snapshot: async () => ({ campaign_id: projection.campaign_id, revision: projection.revision }),
        campaign_panels: async () => projection,
        action_sequence: async () => null,
        player_action_availability: async (command) => ({ campaign_id: projection.campaign_id,
          revision: command.expected_revision, results: command.requests.map(() => ({ available: true })) }),
      } });
    api.ensureSessionActivity({ sessionId: 'gm', sessionRole: 'dm', campaignId: projection.campaign_id });
    api.state.tacticalSelections[map] = { actor: 'standing', target: 'hero' };
    api.wireControls(); api.initSidebarResize(); api.showSessionView();
    api.renderRulesetPanelProjection(projection); api.renderSidebarState();
  }, { projection, map: MAP });
  return { page, errors, map: page.locator(`[data-panel-id="${MAP}"]`) };
}

test('standing, down and dead look and sound different on the map', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors, map } = await open(browser, fight());
    const seen = await map.locator('.tactical-entity').evaluateAll((bodies) => Object.fromEntries(bodies.map((body) => {
      const style = (selector) => {
        const node = body.querySelector(selector);
        return node && getComputedStyle(node);
      };
      const mark = body.querySelector('.map-token-down')?.getBoundingClientRect();
      const box = body.getBoundingClientRect();
      return [body.dataset.tacticalEntity, {
        said: body.getAttribute('aria-label').split(/[,;] /)[1],
        // Beside the figure or on it, and big enough to see.
        marked: Boolean(mark && mark.width >= 10 && mark.left < box.right && mark.top < box.bottom),
        lying: style('.map-token-label').transform !== 'none',
        faces: style('.map-token-facing')?.display !== 'none',
        struck: style('.map-name-label').textDecorationLine === 'line-through',
        grey: getComputedStyle(body).filter !== 'none',
      }];
    })));
    const stands = { marked: false, lying: false, faces: true, struck: false, grey: false };
    const down = { marked: true, lying: true, faces: false, struck: false, grey: false };
    const dead = { ...stands, struck: true, grey: true };
    for (const id of ['standing', 'guard']) {
      const { said, ...look } = seen[id];
      assert.deepEqual(look, stands, id);
      assert.doesNotMatch(said, /down|unconscious|defeated/, id);
    }
    assert.deepEqual(seen.hero, { said: 'down at 0 HP', ...down });
    assert.deepEqual(seen.sleeper, { said: 'unconscious', ...down });
    assert.deepEqual(seen.fallen, { said: 'defeated', ...dead });
    assert.deepEqual(seen.beaten, { said: 'defeated', ...dead });

    // The mark of a chosen target is still there on a creature that is down.
    const hero = map.locator('[data-tactical-entity="hero"]');
    assert.match(await hero.getAttribute('class'), /\btarget\b/);
    assert.notEqual(await hero.evaluate((body) => getComputedStyle(body, '::after').content), 'none');
    assert.equal(await map.getByRole('button', { name: /^Hero, down at 0 HP/ }).count(), 1);
    if (shots) {
      await map.screenshot({ path: path.join(shots, 'down-map.png') });
      await map.locator('[data-tactical-zoom="out"]').click();
      await map.locator('[data-tactical-zoom="out"]').click();
      await map.screenshot({ path: path.join(shots, 'down-map-far.png') });
      await page.screenshot({ path: path.join(shots, 'down-page.png') });
    }
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
