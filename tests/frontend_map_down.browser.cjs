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

// Six figures side by side.
const SIX = {
  hero: ['Hero', { hp: 0, conditions: ['unconscious', 'prone'] }],
  standing: ['Standing', { creature_kind: 'character' }],
  sleeper: ['Sleeper', { conditions: ['unconscious'] }],
  fallen: ['Fallen', { creature_kind: 'character', hp: 0, is_alive: false }],
  guard: ['Guard', {}],
  beaten: ['Beaten', { hp: 0 }],
};

/** The fight with these people, `[label, facts, position, width]` by id; every one looks east. */
function fight(people = SIX) {
  const projection = structuredClone(fixture);
  const find = (renderer) => projection.surfaces.find((item) => item.renderer === renderer).data;
  const map = find('coordinate_map');
  const records = find('encounter').entities;
  const body = map.entities.find(({ id }) => id === 'hero');
  map.entities = Object.entries(people).map(([id, [label, facts, position, width]], index) => {
    records[id] = { ...structuredClone(records[id] || records.guard), ...facts };
    const space = { ...body.occupied_space, ...(width && { diameter: width }) };
    return { ...structuredClone(body), id, actor_ref: id, position: position || [index * 15 - 35, 0, 0], facing: [1, 0],
      occupied_space: space,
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
  await page.evaluate((projection) => {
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
    api.wireControls(); api.initSidebarResize(); api.showSessionView();
    api.renderRulesetPanelProjection(projection); api.renderSidebarState();
  }, projection);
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
      const drawn = document.querySelector(`[data-mark-of="${body.dataset.tacticalEntity}"]`);
      const mark = drawn?.getBoundingClientRect();
      const box = body.getBoundingClientRect();
      return [body.dataset.tacticalEntity, {
        said: body.getAttribute('aria-label').split(/[,;] /)[1],
        // Beside the figure or on it, and big enough to see.
        marked: mark && mark.width >= 10 && mark.left < box.right && mark.top < box.bottom ? drawn.dataset.bodyMark : '',
        lying: style('.map-token-label').transform !== 'none',
        faces: style('.map-token-facing')?.display !== 'none',
        struck: style('.map-name-label').textDecorationLine === 'line-through',
        grey: getComputedStyle(body).filter !== 'none',
      }];
    })));
    const stands = { marked: '', lying: false, faces: true, struck: false, grey: false };
    const down = { marked: 'down', lying: true, faces: false, struck: false, grey: false };
    const dead = { ...stands, marked: 'dead', struck: true, grey: true };
    for (const id of ['standing', 'guard']) {
      const { said, ...look } = seen[id];
      assert.deepEqual(look, stands, id);
      assert.doesNotMatch(said, /down|unconscious|dead/, id);
    }
    assert.deepEqual(seen.hero, { said: 'down at 0 HP', ...down });
    assert.deepEqual(seen.sleeper, { said: 'unconscious', ...down });
    assert.deepEqual(seen.fallen, { said: 'dead', ...dead });
    assert.deepEqual(seen.beaten, { said: 'dead', ...dead });

    // The mark of a chosen target is still there on a creature that is down.
    const sleeper = map.locator('[data-tactical-entity="sleeper"]');
    await sleeper.click();
    await page.mouse.move(0, 0);
    assert.match(await sleeper.getAttribute('class'), /\btarget\b/);
    assert.notEqual(await sleeper.evaluate((body) => getComputedStyle(body, '::after').content), 'none');
    assert.equal(await map.getByRole('button', { name: /^Sleeper, unconscious/ }).count(), 1);
    // The hero goes by the name on the character sheet, as everywhere else on the page.
    assert.equal(await map.getByRole('button', { name: /^Lite caster, down at 0 HP/ }).count(), 1);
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

test('a dead creature can be told from its living neighbours', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    // One dead and one downed creature, each with a living neighbour on all eight sides whose name is long.
    const people = {};
    const crowd = (id, facts, x) => {
      people[id] = [`Overgrown ${id}`, facts, [x, 0, 0]];
      for (const dx of [-5, 0, 5]) for (const dy of [-5, 0, 5])
        if (dx || dy) people[`${id}${dx}${dy}`] = ['Weathered Gatekeeper', {}, [x + dx, dy, 0]];
    };
    crowd('hero', { hp: 0, conditions: ['unconscious', 'prone'] }, -20);
    crowd('beaten', { hp: 0 }, 20);
    const { page, errors, map } = await open(browser, fight(people));
    await map.locator('[data-tactical-entity="hero"]').scrollIntoViewIfNeeded();
    // What the page draws on top at the middle and near the corners of each mark, once marks can be pointed at,
    // and how wide the mark is on the screen.
    const marks = () => map.evaluate((panel) => {
      const style = document.createElement('style');
      style.textContent = '.map-body-mark, .map-name-label { pointer-events: auto !important }';
      document.head.append(style);
      const found = Object.fromEntries(['hero', 'beaten'].map((id) => {
        const mark = panel.querySelector(`[data-mark-of="${id}"]`);
        const box = mark.getBoundingClientRect();
        const clear = [[0.5, 0.5], [0.2, 0.2], [0.8, 0.2], [0.2, 0.8], [0.8, 0.8]].every(([x, y]) =>
          mark.contains(document.elementFromPoint(box.left + box.width * x, box.top + box.height * y)));
        return [id, { clear, seen: box.width > 11, strength: getComputedStyle(mark).opacity }];
      }));
      style.remove();
      return found;
    });
    const whole = { clear: true, seen: true, strength: '1' };
    assert.deepEqual(await marks(), { hero: whole, beaten: whole });
    if (shots) await map.screenshot({ path: path.join(shots, 'dead-crowd.png') });
    for (const _ of [1, 2]) await map.locator('[data-tactical-zoom="out"]').click();
    assert.deepEqual(await marks(), { hero: whole, beaten: whole });
    if (shots) await map.screenshot({ path: path.join(shots, 'dead-crowd-far.png') });
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test('a dead or downed one keeps its mark on a square shared with the living', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const lies = { hp: 0, conditions: ['unconscious', 'prone'] };
    const friend = { creature_kind: 'character' };
    // The one that lies there and the living one on the same spot, by the place they share.
    const pairs = [['body', 'above'], ['hero', 'helper'], ['rat', 'giant'], ['ogre', 'climber']];
    const { page, errors, map } = await open(browser, fight({
      body: ['Body', { hp: 0 }, [-20, 0, 0]], above: ['Above', {}, [-20, 0, 0]],
      hero: ['Hero', { ...friend, ...lies }, [-5, 0, 0]], helper: ['Helper', friend, [-5, 0, 0]],
      rat: ['Rat', { hp: 0 }, [10, 0, 0]], giant: ['Giant', {}, [10, 0, 0], 15],
      ogre: ['Ogre', { hp: 0 }, [30, 0, 0], 15], climber: ['Climber', friend, [30, 0, 0]],
    }));
    await map.locator('[data-tactical-entity="hero"]').scrollIntoViewIfNeeded();
    // For each pair: whether the whole mark is in view, whose figure it is nearest to, and who is picked at the
    // middle of each figure as it is drawn (a giant's own place to pick is beside the small one).
    const look = () => map.evaluate((panel, pairs) => {
      const style = document.createElement('style');
      const box = (selector) => panel.querySelector(selector).getBoundingClientRect();
      const middle = (rect) => [rect.left + rect.width / 2, rect.top + rect.height / 2];
      const found = pairs.map(([down, living]) => {
        const picked = [down, living].map((id) => {
          const rect = box(`[data-tactical-entity="${id}"]`);
          const [x, y] = rect.width > 60 ? [rect.left + rect.width / 2, rect.top + rect.height * 0.1] : middle(rect);
          return document.elementFromPoint(x, y)?.closest('[data-tactical-entity]')?.dataset.tacticalEntity;
        });
        style.textContent = '.map-body-mark { pointer-events: auto !important }';
        document.head.append(style);
        const mark = panel.querySelector(`[data-mark-of="${down}"]`);
        const rect = mark.getBoundingClientRect();
        const clear = [[0.5, 0.5], [0.2, 0.2], [0.8, 0.2], [0.2, 0.8], [0.8, 0.8]].every(([x, y]) =>
          mark.contains(document.elementFromPoint(rect.left + rect.width * x, rect.top + rect.height * y)));
        style.remove();
        // How far the mark's middle is from the middle of a figure, in that figure's half widths.
        const [x, y] = middle(rect);
        const away = (id) => {
          const figure = box(`[data-tactical-entity="${id}"]`);
          const [left, top] = middle(figure);
          return Math.hypot(x - left, y - top) / (figure.width / 2);
        };
        return { down, picked, clear, own: away(down) < 1.3, offTheLiving: away(living) > 1 || down === 'rat' };
      });
      return found;
    }, pairs);
    const right = pairs.map((pair) => ({ down: pair[0], picked: pair, clear: true, own: true, offTheLiving: true }));
    if (shots) await map.screenshot({ path: path.join(shots, 'dead-shared.png') });
    assert.deepEqual(await look(), right);
    // Pointing at a figure or reaching it by keyboard changes none of it.
    await map.locator('[data-tactical-entity="body"]').focus();
    assert.deepEqual(await look(), right);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
