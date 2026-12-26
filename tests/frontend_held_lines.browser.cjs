// Four things a ruleset can say about a control, on the shipped page: that a character keeps a line
// while something of theirs lasts, with the button that ends it; what to read before using a control;
// that a spell may be cast on its caster, whose own token then aims it; and that an action helps its
// target, who is then not drawn like the target of an attack. The ruleset here is made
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
// The rules' words are shown as they are written, markup and all.
const LAMP = 'Carrying a lit <b>lamp</b>';
const ASKED = 'Put out the <b>lamp</b>? It goes dark now.';
const WARNING = 'This puts out your <b>lamp</b>.';

const find = (renderer) => projection.surfaces.find((surface) => surface.renderer === renderer);
const map = find('coordinate_map');
const sheet = find('unit_list');
map.actions = [{ id: 'charm', intent: 'work_charm', label: 'Charm', available: true, spatial_preview: 'segment',
  bindings: { user: 'actor', at: 'target', charm: 'spell', cost: 'slot' } },
{ id: 'poke', intent: 'poke_it', label: 'Poke', available: true, spatial_preview: 'segment',
  bindings: { user: 'actor', at: 'target' } },
{ id: 'steady', intent: 'steady_them', label: 'Steady', available: true, spatial_preview: 'segment',
  bindings: { user: 'actor', at: 'target' } }];
sheet.actions = [{ id: 'douse', intent: 'put_out_lamp', label: 'Put out', available: true, bindings: { bearer: 'actor' } }];
// What the app adds to a control whose rules can check it, and to one with a line to draw.
for (const action of [...map.actions, ...sheet.actions])
  Object.assign(action, { checks_required: true, map_preview_enabled: Boolean(action.spatial_preview) });
map.data.entities.find(({ id }) => id === 'hero').castable_spells = [
  { spell: 'glow', label: 'Glow', slots: ['free'], targeting: { action: 'charm', self: true } },
  { spell: 'sting', label: 'Sting', slots: ['free'], targeting: { action: 'charm' } },
];
const OPTIONS = [
  { surface: sheet.id, action: 'douse', granted: true, asks_gm: false, cost_declared: true, available: true,
    status: { text: LAMP, confirm: ASKED } },
  { surface: map.id, action: 'charm', granted: true, asks_gm: false, cost_declared: true, available: true,
    cautions: [{ input: 'charm', value: 'glow', text: WARNING }], helps: [{ input: 'charm', value: 'glow' }] },
  { surface: map.id, action: 'steady', granted: true, asks_gm: false, cost_declared: true, available: true,
    helps: [{ input: null, value: null }] },
  { surface: map.id, action: 'poke', granted: true, asks_gm: false, cost_declared: true, available: true },
];
const OTHER = map.data.entities.find(({ id }) => id !== 'hero').id;
/** The same fight with a second creature of the player's own on the map. */
function withAFriend() {
  const shown = structuredClone(projection);
  const { entities } = shown.surfaces.find(({ id }) => id === map.id).data;
  const { castable_spells: _, ...friend } = structuredClone(entities.find(({ id }) => id === 'hero'));
  entities.push({ ...friend, id: 'friend', actor_ref: 'friend', position: [15, -10, 0] });
  shown.player_control.actors.push({ id: 'friend', name: 'Friend' });
  return shown;
}

/** What the owner draws from the character who acts to the target. */
function segment(selection, { data }) {
  const at = (id) => data.entities.find((entity) => entity.id === id).position;
  return { map_revision: data.map_revision, map_id: data.map.id,
    ray: { origin: at(selection.actor), destination: at(selection.target), contacts: [] } };
}

/** The same fight under rules that say of no spell whether it can go to its caster. */
function unmarked() {
  const shown = structuredClone(projection);
  const { entities } = shown.surfaces.find(({ id }) => id === map.id).data;
  for (const { targeting } of entities.find(({ id }) => id === 'hero').castable_spells) delete targeting.self;
  return shown;
}

/** @param refuses what the rules answer for a cast on this creature, or nothing @param lined with the line to the target */
async function open(browser, shown = projection, refuses = null, lined = false) {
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
  await page.exposeFunction('segment', (selection) => (lined && selection?.target
    ? segment(selection, shown.surfaces.find(({ id }) => id === map.id)) : null));
  await page.goto('https://sylvia-lamp.test/app.html');
  await page.evaluate(({ projection, options, refuses }) => {
    const api = window.lampQA;
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    window.composed = [];
    // What the owner answers on every read, as the app's does: the page reads again after each queued step.
    const answers = { campaign_id: projection.campaign_id, revision: projection.revision, closed: null,
      queue_counted: true, characters: [{ id: 'hero', turn: [], options }], shared: [] };
    Object.assign(api.state, { view: 'session', activeCampaignId: projection.campaign_id, activeSessionId: 'gm',
      activeSessionRole: 'dm', activeSnapshot: { revision: projection.revision },
      campaigns: [{ campaign_id: projection.campaign_id, display_name: 'Lamp', lifecycle: 'active', turn_id: 'turn-1',
        sessions: [{ session_id: 'gm', role: 'dm', status: 'active' }] }],
      bridge: {
        snapshot: async () => ({ campaign_id: projection.campaign_id, revision: projection.revision }),
        campaign_panels: async () => projection,
        player_options: async () => structuredClone(answers),
        action_sequence: async () => null,
        compose_action_sequence: async (command) => {
          window.composed.push(command.steps.map(({ source, selection }) => ({ source, selection })));
          return { campaign_id: projection.campaign_id, session_id: 'gm', sequence_id: 'q', version: 1, status: 'ready',
            expected_revision: projection.revision, steps: command.steps.map((step) => ({ ...step, status: 'pending', label: 'Put out' })) };
        },
        player_action_availability: async (command) => ({ campaign_id: projection.campaign_id,
          revision: command.expected_revision, results: await Promise.all(command.requests.map(async ({ selection }) => (
            refuses && selection?.target === refuses.target ? { available: false, reason: refuses.reason }
              : { available: true, map_preview: await window.segment(selection) }))) }),
      } });
    api.ensureSessionActivity({ sessionId: 'gm', sessionRole: 'dm', campaignId: projection.campaign_id });
    api.state.panelProjection = projection;
    api.state.panelOptions = { ...structuredClone(answers), queue_asked: api.queueAsked() };
    api.wireControls(); api.initSidebarResize(); api.showSessionView();
    api.renderRulesetPanelProjection(projection); api.renderSidebarState();
  }, { projection: shown, options: OPTIONS, refuses });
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
    assert.equal(card.split('Carrying a lit &lt;b&gt;lamp&lt;/b&gt;</span>').length, 2);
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
    // A charm that doesn't say so isn't aimed at its user by that click.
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

test('rules that mark no spell for its caster answer the click themselves', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const REFUSED = 'Nobody may sting themselves.';
    for (const refuses of [null, { target: 'hero', reason: REFUSED }]) {
      const { page, errors, panel } = await open(browser, unmarked(), refuses);
      const board = panel(map.id);
      const aimed = () => board.locator('.tactical-entity.target').evaluateAll((nodes) => nodes.map((node) => node.dataset.tacticalEntity));
      await board.locator('[data-tactical-action="charm"][data-cast-spell="sting"]').first().click();
      assert.equal(await board.locator('[data-tactical-self]').count(), 0, 'nothing is offered that the rules don’t say');
      await board.locator(`[data-tactical-entity="${OTHER}"]`).first().click();
      await board.locator('[data-tactical-entity="hero"]').first().click();
      assert.deepEqual(await aimed(), ['hero'], 'the click is taken, not the older target');
      assert.equal(await page.getByText('can’t target your own character').count(), 0, 'the page doesn’t answer for the rules');
      const queue = board.locator('.map-commit-strip [data-panel-action-id="charm"]');
      if (refuses) {
        await board.locator('.map-commit-strip').getByText(REFUSED).waitFor();
        assert.ok(await queue.evaluate((button) => button.disabled || button.getAttribute('aria-disabled') === 'true'));
        if (shots) await board.screenshot({ path: path.join(shots, 'the-rules-refuse-yourself.png') });
      } else {
        await board.locator('.map-commit-strip [data-panel-action-id="charm"]:not([disabled]):not([aria-disabled="true"])').click();
        await page.waitForFunction(() => window.composed.length > 0);
        assert.equal((await composed(page)).at(-1).at(-1).selection.target, 'hero');
      }
      assert.deepEqual(errors, []);
      await page.close();
    }
  } finally {
    await browser.close();
  }
});

test('a target already used is never what the next charm goes to, and a click that can’t aim says so', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors, panel } = await open(browser, withAFriend());
    const board = panel(map.id);
    const strip = board.locator('.map-commit-strip');
    const ready = (charm) => board.locator(`[data-tactical-action="charm"][data-cast-spell="${charm}"]`).first().click();
    const poke = () => board.locator('[data-tactical-action="poke"]').first().click();
    const pick = (id) => board.locator(`[data-tactical-entity="${id}"]`).first().click();
    const aimed = () => board.locator('.tactical-entity.target').evaluateAll((nodes) => nodes.map((node) => node.dataset.tacticalEntity));
    const act = async (id) => {
      const before = (await composed(page)).length;
      await strip.locator(`[data-panel-action-id="${id}"]:not([disabled]):not([aria-disabled="true"])`).click();
      await page.waitForFunction((count) => window.composed.length > count, before);
      return (await composed(page)).at(-1).at(-1).selection.target;
    };
    // The card aims at its user by itself.
    await ready('glow');
    await board.locator('[data-tactical-self]').click();
    assert.deepEqual(await aimed(), ['hero']);
    assert.equal(await act('charm'), 'hero');
    // Used, so the next one is aimed anew.
    assert.deepEqual(await aimed(), [], 'after the charm went');
    await ready('glow');
    assert.deepEqual(await aimed(), [], 'the same charm again');
    // A creature the player controls too is a target here, not a change of who acts.
    await pick('friend');
    assert.deepEqual(await aimed(), ['friend']);
    assert.deepEqual(await board.locator('.tactical-entity.actor').evaluateAll((nodes) => nodes.map((node) => node.dataset.tacticalEntity)), ['hero']);
    // A charm that can't be aimed at its user: the click there says so and keeps the target already chosen.
    await ready('sting');
    assert.equal(await board.locator('[data-tactical-self]').count(), 0);
    await pick(OTHER);
    assert.deepEqual(await aimed(), [OTHER]);
    await pick('hero');
    await page.getByText('This can’t target your own character. Choose another target.').waitFor();
    assert.deepEqual(await aimed(), [OTHER]);
    if (shots) await page.screenshot({ path: path.join(shots, 'cant-target-yourself.png') });
    // An ordinary action keeps its target for the next one, but a charm doesn't take it over.
    await poke();
    await pick(OTHER);
    assert.equal(await act('poke'), OTHER);
    assert.deepEqual(await aimed(), [OTHER], 'to poke again');
    await ready('sting');
    assert.deepEqual(await aimed(), [], 'a charm after the poke');
    // Picked before the charm and not used yet, it stays.
    await poke();
    await pick(OTHER);
    await ready('sting');
    assert.deepEqual(await aimed(), [OTHER]);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test('a friend chosen for a help is not drawn like the target of an attack', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors, panel } = await open(browser, withAFriend(), null, true);
    const board = panel(map.id);
    const pick = (id) => board.locator(`[data-tactical-entity="${id}"]`).first().click();
    const ready = (charm) => board.locator(`[data-tactical-action="charm"][data-cast-spell="${charm}"]`).first().click();
    const use = (id) => board.locator(`[data-tactical-action="${id}"]`).first().click();
    const drawn = async (id) => {
      await board.locator('.tactical-preview-ray').waitFor({ state: 'attached' });
      return board.evaluate((node, id) => {
        const token = node.querySelector(`[data-tactical-entity="${id}"]`);
        const ring = getComputedStyle(token, '::after');
        const line = getComputedStyle(node.querySelector('.tactical-preview-ray'));
        return { target: token.classList.contains('target'), ring: ring.borderTopStyle, sign: ring.content,
          color: ring.borderTopColor, line: line.stroke, dashes: line.strokeDasharray,
          outline: getComputedStyle(token).outlineStyle, spoken: /chosen to help/i.test(token.getAttribute('aria-label')),
          words: node.querySelector('.tactical-selection-summary').textContent,
          key: [...node.querySelectorAll('.map-legend-item')].some((item) => item.textContent === 'Chosen to help') };
      }, id);
    };
    const queue = async (id) => {
      const before = (await composed(page)).length;
      await board.locator(`.map-commit-strip [data-panel-action-id="${id}"]:not([disabled]):not([aria-disabled="true"])`).click();
      await page.waitForFunction((count) => window.composed.length > count, before);
    };
    await ready('sting');
    await pick(OTHER);
    const harm = await drawn(OTHER);
    if (shots) await board.screenshot({ path: path.join(shots, 'chosen-to-harm.png') });
    assert.deepEqual([harm.target, harm.spoken, harm.key], [true, false, false]);
    assert.match(harm.words, /^Target: /);
    await ready('glow');
    await pick('friend');
    const help = await drawn('friend');
    if (shots) await board.screenshot({ path: path.join(shots, 'chosen-to-help.png') });
    assert.deepEqual([help.target, help.spoken, help.key], [true, true, true]);
    assert.match(help.words, /^Chosen to help: /);
    // Told apart without colour: the ring, its sign and the line's dashes all differ.
    for (const part of ['ring', 'sign', 'color', 'line', 'dashes']) assert.notEqual(help[part], harm[part], part);
    assert.equal(help.outline, 'none');
    // The mark follows the readied action: the same creature under a charm that hurts.
    await ready('sting');
    assert.equal((await drawn('friend')).ring, harm.ring);
    await ready('glow');
    assert.equal((await drawn('friend')).ring, help.ring);
    await queue('charm');
    assert.equal(await board.locator('.tactical-entity.target').count(), 0, 'gone once the charm went');
    // An action that isn't a charm and always helps: the same mark, gone when it is done.
    // The click aims it at a companion the player controls too, and the one who acts stays: on the map, and in
    // what is queued.
    const acting = () => board.locator('[data-tactical-actor]').inputValue();
    await use('steady');
    await pick('hero');
    assert.deepEqual([await acting(), await board.locator('.tactical-entity.target').count()], ['hero', 0]);
    await pick('friend');
    assert.equal(await acting(), 'hero');
    assert.equal((await drawn('friend')).ring, help.ring);
    await queue('steady');
    const steadied = (await composed(page)).at(-1).at(-1).selection;
    assert.deepEqual([steadied.actor, steadied.target], ['hero', 'friend']);
    assert.equal(await board.locator('.tactical-entity.target').count(), 0, 'gone once the help went');
    // An action that helps nobody leaves the click as it was: it chooses who acts.
    await use('poke');
    await pick('friend');
    assert.equal(await acting(), 'friend');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
