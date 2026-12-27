// The suite shows the package-declared turn-order values and spell categories exactly as projected, and
// falls back to place numbers and resource-only spell lines when an entry is absent. The fixture is a real SRD-Lite
// owner projection (tests/test_lite_panel_combat.py case: Fire Bolt caster against a guard, begin_combat_turn
// committed). Shipped shell with a synthetic bridge; not native acceptance.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));

async function open(browser, projection) {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-order.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.join(frontend, name);
    if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
    const body = frontendFile(name, { init: false, expose: { orderQA: ['state', 'wireControls', 'initSidebarResize',
      'renderRulesetPanelProjection', 'renderSidebarState', 'showSessionView', 'ensureSessionActivity', 'updateTacticalSelection'] } });
    await route.fulfill({ body, contentType: name.endsWith('.js') ? 'text/javascript' : name.endsWith('.css') ? 'text/css'
      : name.endsWith('.png') ? 'image/png' : name.endsWith('.svg') ? 'image/svg+xml' : 'text/html' });
  });
  await page.goto('https://sylvia-order.test/app.html');
  await page.evaluate((projection) => {
    const api = window.orderQA;
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    const queue = { campaign_id: projection.campaign_id, session_id: 'order-gm', sequence_id: 'q', version: 1, status: 'ready',
      expected_revision: projection.revision, committed_action_ids: [], steps: [] };
    Object.assign(api.state, { view: 'session', activeCampaignId: projection.campaign_id, activeSessionId: 'order-gm', activeSessionRole: 'dm',
      activeSnapshot: { revision: projection.revision }, actionSequence: queue,
      campaigns: [{ campaign_id: projection.campaign_id, display_name: 'Order', lifecycle: 'active', sessions: [{ session_id: 'order-gm', role: 'dm', status: 'active' }] }],
      bridge: { compose_action_sequence: async () => queue, action_sequence: async () => queue, snapshot: async () => ({ revision: projection.revision }),
        campaign_panels: async () => projection,
        player_action_availability: async (c) => ({ revision: c.expected_revision, results: c.requests.map(() => ({ available: true })) }) } });
    api.ensureSessionActivity({ sessionId: 'order-gm', sessionRole: 'dm', campaignId: projection.campaign_id });
    const map = projection.surfaces.find((item) => ['tactical_grid', 'coordinate_map'].includes(item.renderer));
    api.state.tacticalSelections[map.id] = { actor: 'hero' };
    api.state.characterInspection = { campaignId: projection.campaign_id, rulesetId: projection.ruleset_id || null, id: 'hero', unavailableId: null, expanded: [] };
    api.wireControls(); api.initSidebarResize(); api.showSessionView();
    api.renderRulesetPanelProjection(projection);
    api.updateTacticalSelection(api.state.panelProjection.surfaces.find((item) => item.id === map.id), { actor: 'hero' });
    api.renderRulesetPanelProjection(api.state.panelProjection);
    api.renderSidebarState();
  }, projection);
  return { page, errors };
}

const launch = () => chromium.launch({ headless: true, args: ['--disable-gpu'],
  channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
const variant = (edit) => { const copy = JSON.parse(JSON.stringify(fixture)); edit(copy); return copy; };
const surface = (projection, id) => projection.surfaces.find((item) => item.id === id);
const ladder = (page) => page.evaluate(() => {
  const root = document.querySelector('.ladder');
  return root && {
    now: root.querySelector('.ladder-now')?.dataset.panelEntity,
    vitals: [...root.querySelectorAll('.ladder-now .ladder-vitals span')].map((node) => node.textContent),
    rungs: [...root.querySelectorAll('.ladder-rung')].map((node) => {
      const badge = node.querySelector('.ladder-init');
      return { id: node.dataset.panelEntity, text: badge.textContent, label: badge.getAttribute('aria-label'), value: badge.dataset.orderValue ?? null };
    }),
  };
});
const fireBolt = (page) => page.evaluate(() => {
  const card = document.querySelector('[data-grimoire-cast="cast-fire_bolt"]');
  return card && { category: card.dataset.spellCategory ?? null, line: card.querySelector('.grim-spell-main small')?.textContent ?? null };
});

test('real owner projection: the ladder shows each recorded order value and the place stays announced', { timeout: TEST_TIMEOUT_MS }, async () => {
  const values = surface(fixture, 'dnd-encounter').data.order_values;
  assert.deepEqual(values, { hero: 39, guard: 13 }, 'fixture carries the committed totals');
  const browser = await launch();
  try {
    const { page, errors } = await open(browser, fixture);
    const view = await ladder(page);
    assert.equal(view.now, 'hero');
    assert.ok(view.vitals.includes('Turn order 1 (39)'), JSON.stringify(view.vitals));
    assert.deepEqual(view.rungs, [{ id: 'guard', text: '13', label: 'Turn order 2, order value 13', value: '13' }]);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('an actor without a recorded value keeps its place number; no value is invented', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    for (const [name, edit] of [['absent map', (data) => { delete data.order_values; }], ['guard missing', (data) => { delete data.order_values.guard; }],
      ['non-numeric', (data) => { data.order_values.guard = '13'; }]]) {
      const { page, errors } = await open(browser, variant((copy) => edit(surface(copy, 'dnd-encounter').data)));
      const view = await ladder(page);
      assert.deepEqual(view.rungs, [{ id: 'guard', text: '2', label: 'Turn order 2', value: null }], name);
      assert.ok(view.vitals.includes(name === 'absent map' ? 'Turn order 1' : 'Turn order 1 (39)'), `${name}: ${JSON.stringify(view.vitals)}`);
      assert.deepEqual(errors, [], name);
      await page.close();
    }
  } finally { await browser.close(); }
});

// SRD Lite's fantasy character sheet reads the resource (level) first, as the sizzle reel does.
test('spell cards show the projected category beside the resource, and only the resource without one', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    let { page, errors } = await open(browser, fixture);
    assert.deepEqual(await fireBolt(page), { category: 'evocation', line: 'Cantrip · Evocation' });
    assert.deepEqual(errors, []);
    await page.close();
    // The caster's own surface lacks the map: another projected surface's map is used.
    ({ page, errors } = await open(browser, variant((copy) => { delete surface(copy, 'dnd-character').data.spell_categories; })));
    assert.deepEqual(await fireBolt(page), { category: 'evocation', line: 'Cantrip · Evocation' });
    await page.close();
    ({ page, errors } = await open(browser, variant((copy) => { for (const item of copy.surfaces) if (item.data) delete item.data.spell_categories; })));
    assert.deepEqual(await fireBolt(page), { category: null, line: 'Cantrip' });
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

// The fight's four creatures in one order, hero acting: hero, guard, other, extra. `edit` changes the encounter's
// data and the map's.
const crowd = (edit = () => {}) => variant((copy) => {
  const data = surface(copy, 'dnd-encounter').data;
  data.combat.order = ['hero', 'guard', 'other', 'extra'].map((id) => ({ entity_id: id }));
  const map = surface(copy, 'srd-coordinate-map').data;
  const guard = map.entities.find((item) => item.id === 'guard');
  for (const [at, id] of ['other', 'extra'].entries())
    map.entities.push({ ...guard, id, actor_ref: id, position: [40 + at * 10, 10, 0], display: { ...guard.display, label: id } });
  edit(data, map);
});
const kill = (data, ...ids) => { for (const id of ids) Object.assign(data.entities[id], { hp: 0, is_alive: false }); };
const order = (page) => page.evaluate(() => {
  const root = document.querySelector('.ladder');
  const now = root.querySelector('.ladder-now');
  const rows = (list) => [...(list?.querySelectorAll('.ladder-rung') || [])].map((node) =>
    [node.dataset.panelEntity, node.querySelector('.ladder-in')?.textContent ?? null]);
  return {
    now: now.dataset.panelEntity,
    nowDead: now.classList.contains('down') && now.querySelector('.ladder-now-class').textContent.endsWith('Dead'),
    nowStruck: getComputedStyle(now.querySelector('strong')).textDecorationLine === 'line-through',
    heads: [...root.querySelectorAll('.ladder-sec')].map((node) => node.textContent),
    next: rows(root.querySelector('.ladder-list:not(.ladder-dead)')),
    dead: rows(root.querySelector('.ladder-dead')),
  };
});
const LIVING = { now: 'hero', nowDead: false, nowStruck: false, heads: ['Up next'],
  next: [['guard', 'in 1'], ['other', 'in 2'], ['extra', 'in 3']], dead: [] };

test('a dead creature leaves Up next for the Dead group, and comes back when it lives again', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await open(browser, crowd());
    const draw = (projection) => page.evaluate((next) => window.orderQA.renderRulesetPanelProjection(next), projection);
    assert.deepEqual(await order(page), LIVING);
    await draw(crowd((data) => kill(data, 'guard')));
    assert.deepEqual(await order(page), { ...LIVING, heads: ['Up next', 'Dead (1)'],
      next: [['other', 'in 1'], ['extra', 'in 2']], dead: [['guard', null]] });
    await draw(crowd((data) => kill(data, 'guard', 'other', 'extra')));
    assert.deepEqual(await order(page), { ...LIVING, heads: ['Dead (3)'], next: [], dead: [['guard', null], ['other', null], ['extra', null]] });
    await draw(crowd());
    assert.deepEqual(await order(page), LIVING);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('a living creature at 0 hit points keeps its place in the order', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await open(browser, crowd((data) => { data.entities.other.hp = 0; }));
    assert.deepEqual(await order(page), LIVING);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('a death the player cannot see is neither listed nor counted', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  const hide = (map, id) => { map.entities = map.entities.filter((item) => item.id !== id); };
  try {
    // Off the map: left out. A party member off the map, and any creature in a fight without a map: listed.
    for (const [name, edit, heads, dead] of [
      ['unseen', (data, map) => { kill(data, 'guard', 'other'); hide(map, 'guard'); }, ['Up next', 'Dead (1)'], [['other', null]]],
      ['only an unseen one', (data, map) => { kill(data, 'guard'); hide(map, 'guard'); }, ['Up next'], []],
      ['party member', (data, map) => { kill(data, 'guard'); hide(map, 'guard'); data.participants.push({ id: 'guard', data: {} }); },
        ['Up next', 'Dead (1)'], [['guard', null]]],
      ['no map', (data, map) => { kill(data, 'guard'); map.entities = []; }, ['Up next', 'Dead (1)'], [['guard', null]]],
    ]) {
      const { page, errors } = await open(browser, crowd(edit));
      const view = await order(page);
      assert.deepEqual(view.heads, heads, name);
      assert.deepEqual(view.dead, dead, name);
      assert.ok(!view.next.some(([id]) => id === 'guard'), name);
      assert.deepEqual(errors, [], name);
      await page.close();
    }
  } finally { await browser.close(); }
});

test('a creature that dies on its own turn stays under Acting now, marked dead', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await open(browser, crowd((data) => { data.combat.current_actor = 'guard'; kill(data, 'guard'); }));
    assert.deepEqual(await order(page), { now: 'guard', nowDead: true, nowStruck: true, heads: ['Up next'],
      next: [['other', 'in 1'], ['extra', 'in 2'], ['hero', 'in 3']], dead: [] });
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});
