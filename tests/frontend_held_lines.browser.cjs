// Three things a ruleset can say about a control, on the shipped page: that a character keeps a line
// while something of theirs lasts, with the button that ends it; what to read before using a control;
// and that a spell may be cast on its caster, whose own token then aims it. The ruleset here is made
// up (a lamp and two charms), so nothing on the page can come from a name it knows.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');

const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const projection = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));
const shots = process.env.SYLVIA_TEST_SHOTS;
const TYPES = { '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.svg': 'image/svg+xml' };
const LAMP = 'Carrying a lit lamp';
const ASKED = 'Put out the lamp? It goes dark now.';
const WARNING = 'This puts out your lamp.';

const find = (renderer) => projection.surfaces.find((surface) => surface.renderer === renderer);
const map = find('coordinate_map');
const sheet = find('unit_list');
map.actions = [{ id: 'charm', intent: 'work_charm', label: 'Charm', available: true, spatial_preview: 'segment',
  bindings: { user: 'actor', at: 'target', charm: 'spell', cost: 'slot' } }];
sheet.actions = [{ id: 'douse', intent: 'put_out_lamp', label: 'Put out', available: true, bindings: { bearer: 'actor' } }];
map.data.entities.find(({ id }) => id === 'hero').castable_spells = [
  { spell: 'glow', label: 'Glow', slots: ['free'], targeting: { action: 'charm', self: true } },
  { spell: 'sting', label: 'Sting', slots: ['free'], targeting: { action: 'charm' } },
];
const OPTIONS = [
  { surface: sheet.id, action: 'douse', granted: true, asks_gm: false, cost_declared: true, available: true,
    status: { text: LAMP, confirm: ASKED } },
  { surface: map.id, action: 'charm', granted: true, asks_gm: false, cost_declared: true, available: true,
    cautions: [{ input: 'charm', value: 'glow', text: WARNING }] },
];

async function open(browser) {
  const page = loadTolerant(await browser.newPage({ viewport: { width: 1920, height: 1080 } }));
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-lamp.test/**', async (route) => {
    const file = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    if (!fs.existsSync(path.join(frontend, file))) return route.abort();
    const body = frontendFile(file, { init: false, expose: { lampQA: ['state', 'wireControls', 'initSidebarResize',
      'renderRulesetPanelProjection', 'renderSidebarState', 'showSessionView', 'ensureSessionActivity', 'queueAsked', 'panelMarkup'] } });
    await route.fulfill({ body, contentType: TYPES[path.extname(file)] || 'text/html' });
  });
  await page.goto('https://sylvia-lamp.test/app.html');
  await page.evaluate(({ projection, options }) => {
    const api = window.lampQA;
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    window.composed = [];
    Object.assign(api.state, { view: 'session', activeCampaignId: projection.campaign_id, activeSessionId: 'gm',
      activeSessionRole: 'dm', activeSnapshot: { revision: projection.revision },
      campaigns: [{ campaign_id: projection.campaign_id, display_name: 'Lamp', lifecycle: 'active', turn_id: 'turn-1',
        sessions: [{ session_id: 'gm', role: 'dm', status: 'active' }] }],
      bridge: {
        snapshot: async () => ({ campaign_id: projection.campaign_id, revision: projection.revision }),
        campaign_panels: async () => projection,
        action_sequence: async () => null,
        compose_action_sequence: async (command) => {
          window.composed.push(command.steps.map(({ source, selection }) => ({ source, selection })));
          return { campaign_id: projection.campaign_id, session_id: 'gm', sequence_id: 'q', version: 1, status: 'ready',
            expected_revision: projection.revision, steps: command.steps.map((step) => ({ ...step, status: 'pending', label: 'Put out' })) };
        },
        player_action_availability: async (command) => ({ campaign_id: projection.campaign_id,
          revision: command.expected_revision, results: command.requests.map(() => ({ available: true })) }),
      } });
    api.ensureSessionActivity({ sessionId: 'gm', sessionRole: 'dm', campaignId: projection.campaign_id });
    api.state.panelProjection = projection;
    api.state.panelOptions = { campaign_id: projection.campaign_id, revision: projection.revision, closed: null,
      queue_asked: api.queueAsked(), queue_counted: true, characters: [{ id: 'hero', turn: [], options }], shared: [] };
    api.wireControls(); api.initSidebarResize(); api.showSessionView();
    api.renderRulesetPanelProjection(projection); api.renderSidebarState();
  }, { projection, options: OPTIONS });
  return { page, errors, panel: (id) => page.locator(`.ruleset-panel[data-panel-id="${id}"]`) };
}
const launch = () => chromium.launch({ headless: true, args: ['--disable-gpu'],
  channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
const composed = (page) => page.evaluate(() => window.composed);

test('a character keeps a line, and its button asks before it runs', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors, panel } = await open(browser);
    const line = (id) => panel(id).locator('.panel-status-line');
    for (const id of [sheet.id, find('encounter').id]) {
      assert.equal(await line(id).count(), 1, `${id}: once, on the character who has it`);
      assert.match(await line(id).textContent(), new RegExp(LAMP), id);
    }
    assert.equal(await panel(sheet.id).locator('[data-panel-action-id="douse"]').count(), 1, 'not among the ordinary buttons too');
    // A party of one has no party panel; its card carries the line all the same.
    const card = await page.evaluate((party) => window.lampQA.panelMarkup(party), find('party'));
    assert.equal(card.split(LAMP + '</span>').length, 2);
    if (shots) await panel(sheet.id).screenshot({ path: path.join(shots, 'held-line.png') });
    if (shots) await panel(find('encounter').id).screenshot({ path: path.join(shots, 'held-line-turn.png') });
    // From another panel than the control's own, so the button must know whose control it runs.
    const button = line(find('encounter').id).getByRole('button', { name: 'Put out' });
    const dialog = page.locator('dialog.ask-dialog');
    await button.click();
    assert.equal(await dialog.locator('p').textContent(), ASKED);
    if (shots) await page.screenshot({ path: path.join(shots, 'held-line-asked.png') });
    await dialog.getByRole('button', { name: 'Keep it' }).click();
    await dialog.waitFor({ state: 'detached' });
    assert.deepEqual(await composed(page), [], 'kept: nothing runs');
    await button.click();
    await dialog.getByRole('button', { name: 'Put out' }).click();
    await page.waitForFunction(() => window.composed.length > 0);
    assert.deepEqual(await composed(page), [[
      { source: { kind: 'panel', surface_id: sheet.id, action_id: 'douse' }, selection: { actor: 'hero' } },
    ]]);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test('a charm that may be used on its user is aimed there by one click, and warns first', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors, panel } = await open(browser);
    const board = panel(map.id);
    const hero = board.locator('[data-tactical-entity="hero"]').first();
    const ready = (charm) => board.locator(`[data-tactical-action="charm"][data-cast-spell="${charm}"]`).first().click();
    const seen = async () => ({
      target: await board.locator('.tactical-entity.target').evaluateAll((nodes) => nodes.map((node) => node.dataset.tacticalEntity)),
      acts: await board.locator('.tactical-entity.actor').evaluateAll((nodes) => nodes.map((node) => node.dataset.tacticalEntity)),
      warned: await board.locator('[data-tactical-preview] .control-caution').allTextContents(),
      tooltip: await hero.getAttribute('title'),
    });
    await ready('glow');
    const before = await seen();
    assert.deepEqual([before.target, before.acts, before.warned], [[], ['hero'], [WARNING]]);
    assert.equal(before.tooltip, 'Cast on yourself');
    if (shots) await board.screenshot({ path: path.join(shots, 'on-yourself.png') });
    await hero.click();
    const aimed = await seen();
    assert.deepEqual([aimed.target, aimed.acts, aimed.warned], [['hero'], ['hero'], [WARNING]]);
    const queue = board.locator('.map-commit-strip [data-panel-action-id="charm"]:not([disabled])');
    await queue.waitFor();
    await queue.click();
    await page.waitForFunction(() => window.composed.length > 0);
    const [[{ selection }]] = await composed(page);
    assert.deepEqual([selection.actor, selection.target, selection.spell], ['hero', 'hero', 'glow']);
    // A charm that doesn't say so keeps the old meaning of the click: act with this character.
    const again = await open(browser);
    const other = again.panel(map.id);
    await other.locator('[data-tactical-action="charm"][data-cast-spell="sting"]').first().click();
    assert.equal(await other.locator('[data-tactical-preview] .control-caution').count(), 0);
    const token = other.locator('[data-tactical-entity="hero"]').first();
    assert.doesNotMatch(await token.getAttribute('title'), /yourself/);
    await token.click();
    assert.equal(await other.locator('.tactical-entity.target').count(), 0);
    assert.deepEqual([...errors, ...again.errors], []);
  } finally {
    await browser.close();
  }
});
