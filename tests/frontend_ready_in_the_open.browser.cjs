// A character's actions stand in two places: in the open, and folded under "N unavailable now". Only the
// rules' own no folds one away. The panels are often drawn again while the rules are still being asked, and
// an action must then stay where it is, and go where its answer puts it without another redraw.
// Both character views on the shipped page, with made-up actions, so no name on the page can matter.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');

const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));
const shots = process.env.SYLVIA_TEST_SHOTS;
const TYPES = { '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.svg': 'image/svg+xml' };
const ACTIONS = ['pull', 'signal', 'stroke', 'ship'];

/** The two views of a character's panel: SRD Lite's, with a spell list, and the plain one any new ruleset gets. */
function boat(spells) {
  const projection = structuredClone(fixture);
  delete projection.layout;
  const find = (renderer) => projection.surfaces.find((surface) => surface.renderer === renderer);
  const map = find('coordinate_map');
  if (!spells) {
    projection.ruleset_id = 'example.boat';
    map.actions = map.actions.filter(({ intent }) => intent !== 'cast_spell');
  }
  find('unit_list').actions = ACTIONS.map((id) => ({ id, intent: `${id}_oar`, label: `Do ${id}`, available: true,
    checks_required: true, bindings: { rower: 'actor' } }));
  return { projection, sheet: find('unit_list').id };
}

async function open(browser, projection) {
  const page = loadTolerant(await browser.newPage({ viewport: { width: 1920, height: 1080 } }));
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-boat.test/**', async (route) => {
    const file = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    if (!fs.existsSync(path.join(frontend, file))) return route.abort();
    const body = frontendFile(file, { init: false, expose: { boatQA: ['state', 'wireControls', 'initSidebarResize',
      'renderRulesetPanelProjection', 'renderSidebarState', 'showSessionView', 'ensureSessionActivity', 'queueAsked'] } });
    await route.fulfill({ body, contentType: TYPES[path.extname(file)] || 'text/html' });
  });
  await page.goto('https://sylvia-boat.test/app.html');
  await page.evaluate((projection) => {
    const api = window.boatQA;
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    window.composed = [];
    window.asked = [];
    Object.assign(api.state, { view: 'session', activeCampaignId: projection.campaign_id, activeSessionId: 'gm',
      activeSessionRole: 'dm',
      campaigns: [{ campaign_id: projection.campaign_id, display_name: 'Boat', lifecycle: 'active', turn_id: 'turn-1',
        sessions: [{ session_id: 'gm', role: 'dm', status: 'active' }] }],
      bridge: {
        snapshot: async () => ({ campaign_id: projection.campaign_id, revision: api.state.panelProjection.revision }),
        campaign_panels: async () => api.state.panelProjection,
        action_sequence: async () => null,
        compose_action_sequence: async (command) => {
          window.composed.push(command.steps.map(({ source }) => source.action_id));
          return { campaign_id: projection.campaign_id, session_id: 'gm', sequence_id: 'q', version: 1, status: 'ready',
            expected_revision: command.expected_revision, steps: command.steps.map((step) => ({ ...step, status: 'pending' })) };
        },
        // Held until the test answers, as a busy owner holds it.
        player_action_availability: (command) =>
          new Promise((resolve, reject) => window.asked.push({ command, resolve, reject })),
      } });
    api.ensureSessionActivity({ sessionId: 'gm', sessionRole: 'dm', campaignId: projection.campaign_id });
    // The panels at one revision, as they arrive after an action. The same revision again is a plain redraw.
    window.draw = (revision) => {
      if (api.state.panelProjection?.revision !== revision)
        api.state.panelProjection = { ...structuredClone(projection), revision };
      api.state.activeSnapshot = { revision };
      api.state.panelOptions = { campaign_id: projection.campaign_id, revision, closed: null,
        queue_asked: api.queueAsked(), queue_counted: true, characters: [], shared: [] };
      api.renderRulesetPanelProjection(api.state.panelProjection);
    };
    // Every open question gets its answer: refused, if the rules say no to that action.
    window.answer = async (no) => {
      for (const { command, resolve, reject } of window.asked.splice(0))
        if (no === null) reject(new Error('gone'));
        else
          resolve({ campaign_id: command.campaign_id, revision: command.expected_revision,
            results: command.requests.map(({ source }) => (no.includes(source.action_id)
              ? { available: false, reason: 'Your oar is lost.' } : { available: true })) });
      await new Promise((done) => setTimeout(done));
    };
    api.wireControls(); api.initSidebarResize(); api.showSessionView();
    window.draw(1); api.renderSidebarState();
  }, projection);
  return { page, errors };
}
const launch = () => chromium.launch({ headless: true, args: ['--disable-gpu'],
  channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });

for (const [view, spells] of [['beside a spell list', true], ['in the plain view', false]])
  test(`an action goes where its answer puts it, and waits where it was: ${view}`, { timeout: TEST_TIMEOUT_MS }, async () => {
    const { projection, sheet } = boat(spells);
    const browser = await launch();
    try {
      const { page, errors } = await open(browser, projection);
      const panel = page.locator(`.ruleset-panel[data-panel-id="${sheet}"]`);
      assert.equal(await panel.locator('.character-hero.operator').count(), spells ? 0 : 1, 'the view this case is about');
      const fold = panel.locator('details.character-handling');
      const draw = (revision) => page.evaluate((at) => window.draw(at), revision);
      const answer = (no) => page.evaluate((refused) => window.answer(refused), no);
      const shot = (name) => shots && panel.screenshot({ path: path.join(shots, `ready-${spells ? 'spells' : 'plain'}-${name}.png`) });
      /** What the player sees: the actions in each place, an action that is off in brackets. */
      const seen = () => panel.evaluate((node) => {
        const list = (place) => [...node.querySelectorAll(`${place} [data-panel-action-id]`)]
          .map((button) => (button.disabled ? `(${button.dataset.panelActionId})` : button.dataset.panelActionId)).join(' ');
        const details = node.querySelector('details.character-handling');
        const shown = Boolean(details?.checkVisibility());
        return { open: list('.character-ready-actions'), folded: list('details.character-handling'),
          fold: shown ? details.querySelector('summary').textContent + (details.open ? ', open' : '') : '',
          heading: Boolean(node.querySelector('.character-ready-actions')?.checkVisibility()),
          keyboard: shown && document.activeElement === details.querySelector('summary') };
      });
      const ALL = 'pull signal stroke ship';
      const asking = () => page.evaluate(() => window.asked.length);

      // Drawn again while the rules are asked: still in the open. With the queue on, they can be pressed meanwhile.
      await draw(1);
      assert.ok(await asking(), 'no answer yet');
      assert.deepEqual(await seen(), { open: ALL, folded: '', fold: '', heading: true, keyboard: false });
      await shot('asking');
      await page.evaluate(() => { window.kept = document.querySelector('[data-panel-action-id="signal"]'); });
      await answer(['signal', 'ship']);
      assert.deepEqual(await seen(), { open: 'pull stroke', folded: '(signal) (ship)', fold: '2 unavailable now', heading: true, keyboard: false });
      assert.ok(await page.evaluate(() => window.kept.isConnected), 'moved, not drawn again');
      await shot('answered');

      // A fold the player opened, with the keyboard on it, through the next action's redraw and its answers.
      await fold.locator('summary').click();
      await fold.locator('summary').focus();
      await draw(2);
      await draw(2);
      assert.deepEqual(await seen(), { open: 'pull stroke', folded: 'signal ship', fold: '2 unavailable now, open', heading: true, keyboard: true });
      assert.ok(await asking(), 'no answer yet');
      await answer(['pull', 'ship']);
      assert.deepEqual(await seen(), { open: 'signal stroke', folded: '(pull) (ship)', fold: '2 unavailable now, open', heading: true, keyboard: true });
      await shot('changed');

      // No answer at all says nothing about an action, so none moves.
      await draw(3);
      await answer(null);
      assert.deepEqual(await seen(), { open: '(signal) (stroke)', folded: '(pull) (ship)', fold: '2 unavailable now, open', heading: true, keyboard: true });

      // Everything refused leaves only the fold; everything given leaves none, and the keyboard goes on in the open.
      await draw(4);
      await answer(ACTIONS);
      assert.deepEqual(await seen(), { open: '', folded: '(pull) (signal) (stroke) (ship)', fold: '4 unavailable now, open', heading: false, keyboard: true });
      await draw(5);
      await answer([]);
      assert.deepEqual(await seen(), { open: ALL, folded: '', fold: '', heading: true, keyboard: false });
      assert.equal(await page.evaluate(() => document.activeElement.dataset.panelActionId), 'pull');

      // The keyboard is on an action that is refused, then on the fold's line, then on an action that comes back.
      await draw(6);
      await panel.locator('[data-panel-action-id="stroke"]').focus();
      await answer(['stroke']);
      assert.equal((await seen()).keyboard, true);
      await draw(7);
      await panel.locator('[data-panel-action-id="stroke"]').focus();
      await answer(['pull']);
      assert.equal((await seen()).open, 'signal stroke ship');
      assert.equal(await page.evaluate(() => document.activeElement.dataset.panelActionId), 'stroke');

      // A player who has moved on from an action by the time it is refused stays where they went.
      await draw(8);
      await panel.locator('[data-panel-action-id="stroke"]').focus();
      await panel.locator('[data-panel-action-id="signal"]').focus();
      await answer(['stroke']);
      assert.equal((await seen()).open, 'pull signal ship');
      assert.equal(await page.evaluate(() => document.activeElement.dataset.panelActionId), 'signal');

      // An action that moved still works.
      await panel.locator('[data-panel-action-id="ship"]').click();
      await page.waitForFunction(() => window.composed.length > 0);
      assert.deepEqual(await page.evaluate(() => window.composed), [['ship']]);
      assert.deepEqual(errors, []);
    } finally {
      await browser.close();
    }
  });
