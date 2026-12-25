// A refused queued step never blocks a turn, and every off Queue in the map strip says why beside it.
// Real SRD-Lite owner projection (Fire Bolt caster against a guard) with a synthetic queue owner that runs
// steps in order and stops at a refusal, as the native one does. Shipped shell; not native acceptance.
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
const SHEET = 'dnd-character';

// refuse: { [action_id]: reason } for the owner's run; unavailable: { [action_id]: reason } for its checks;
// options: its answers for the hero's controls, the map's unless they name a surface; note: why this host has no Game Master;
// closed: why its answers say no control can be used at this moment; actor: who the map acts for;
// proposal: what the owner answers about an action before it runs, null when it can't; queueOff: a session with no queue.
async function open(browser, { queued = [], refuse = {}, unavailable = {}, options = null, projection = fixture, note = null, closed = null, actor = 'hero', proposal = null, queueOff = false } = {}) {
  const page = await browser.newPage({ viewport: { width: 1920, height: 1080 } });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-refusals.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.join(frontend, name);
    if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
    const body = frontendFile(name, { init: false, expose: { refusalQA: ['state', 'wireControls', 'initSidebarResize',
      'renderRulesetPanelProjection', 'renderSidebarState', 'showSessionView', 'ensureSessionActivity',
      'updateTacticalSelection', 'tacticalTargetSelection', 'queueAsked'] } });
    await route.fulfill({ body, contentType: name.endsWith('.js') ? 'text/javascript' : name.endsWith('.css') ? 'text/css'
      : name.endsWith('.png') ? 'image/png' : name.endsWith('.svg') ? 'image/svg+xml' : 'text/html' });
  });
  await page.goto('https://sylvia-refusals.test/app.html');
  await page.evaluate(({ projection, queued, refuse, unavailable, options, note, closed, actor, MAP, proposal, queueOff }) => {
    const api = window.refusalQA;
    const plain = (value) => JSON.parse(JSON.stringify(value));
    const calls = window.refusalCalls = { compose: [], execute: [], submitted: [], previews: [], direct: [] };
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    const actionOf = (step) => projection.surfaces.flatMap((item) => item.actions || [])
      .find((action) => action.id === step.source.action_id);
    const shape = (step) => ({ ...plain(step), label: actionOf(step)?.label || step.source.action_id, status: 'pending',
      actor: 'hero', actor_name: 'Lite caster', response_policy: actionOf(step)?.response_policy || 'on_request' });
    let saved = { campaign_id: projection.campaign_id, session_id: 'refusal-gm', sequence_id: 'q', version: 1, status: 'ready',
      confirmation: 'consent', expected_revision: projection.revision, committed_action_ids: [], steps: queued.map(shape) };
    Object.assign(api.state, { view: 'session', activeCampaignId: projection.campaign_id, activeSessionId: 'refusal-gm',
      activeSessionRole: 'dm', activeSnapshot: { revision: projection.revision }, actionSequence: plain(saved),
      campaigns: [{ campaign_id: projection.campaign_id, display_name: 'Refusals', lifecycle: 'active', turn_id: 'turn-1',
        sessions: [{ session_id: 'refusal-gm', role: 'dm', status: 'active' }] }],
      bridge: {
        action_sequence: async () => plain(saved),
        snapshot: async () => ({ campaign_id: projection.campaign_id, revision: projection.revision }),
        campaign_panels: async () => projection,
        compose_action_sequence: async (command) => {
          calls.compose.push(plain(command));
          // Like the owner, a committed step keeps its record; every other step is pending again.
          const kept = command.sequence_id === saved.sequence_id ? saved.steps.filter((step) => step.status === 'committed') : [];
          saved = { ...saved, sequence_id: command.sequence_id, version: command.expected_version + 1, status: 'ready',
            error: null, steps: command.steps.map((step) => kept.find((old) => old.step_id === step.step_id) || shape(step)) };
          return plain(saved);
        },
        execute_action_sequence: async (command) => {
          calls.execute.push(saved.steps.map((step) => [step.source.action_id, step.status]));
          let stopped = null;
          const steps = saved.steps.map((step) => {
            if (step.status === 'committed' || stopped) return step;
            if (refuse[step.source.action_id]) { stopped = refuse[step.source.action_id]; return { ...step, error: stopped }; }
            return { ...step, status: 'committed', receipt: { action_id: 'saved-' + step.step_id, status: 'committed' } };
          });
          saved = { ...saved, version: saved.version + 1, status: stopped ? 'failed' : 'completed', error: stopped, steps,
            committed_action_ids: steps.filter((step) => step.status === 'committed').map((step) => 'saved-' + step.step_id) };
          return plain(saved);
        },
        submit_session_input: async (command) => { calls.submitted.push(plain(command)); return { accepted: true }; },
        player_action_availability: async (command) => ({ campaign_id: projection.campaign_id, revision: command.expected_revision,
          results: command.requests.map((request) => unavailable[request.source.action_id]
            ? { available: false, reason: unavailable[request.source.action_id] } : { available: true }) }),
        preview_panel_action: async (command) => {
          calls.previews.push(plain(command));
          if (!proposal) throw new Error('synthetic refusal');
          return { confirmation: 'consent', confirmation_required: true, ...proposal };
        },
        execute_panel_action: async (command) => { calls.direct.push(plain(command)); return { status: 'committed' }; },
      } });
    if (queueOff) delete api.state.bridge.compose_action_sequence;
    if (note) api.state.applicationInfo = { ...api.state.applicationInfo, no_game_master_note: note };
    const answers = (options || []).map((item) => ({ surface: MAP, granted: true, asks_gm: false, cost_declared: true, available: true, ...item }));
    // The owner answers a control no character is bound to once, for all of them.
    const shared = answers.filter((item) => item.shared);
    if (options) api.state.panelOptions = { campaign_id: projection.campaign_id, revision: projection.revision, closed, shared,
      characters: [{ id: 'hero', turn: [], options: answers.filter((item) => !shared.includes(item)) }] };
    api.ensureSessionActivity({ sessionId: 'refusal-gm', sessionRole: 'dm', campaignId: projection.campaign_id });
    api.state.tacticalSelections[MAP] = { actor };
    if (options) api.state.panelOptions.queue_asked = api.queueAsked();
    api.wireControls(); api.initSidebarResize(); api.showSessionView();
    api.renderRulesetPanelProjection(projection);
    api.updateTacticalSelection(api.state.panelProjection.surfaces.find((item) => item.id === MAP), { actor });
    api.renderRulesetPanelProjection(api.state.panelProjection);
    api.renderSidebarState();
  }, { projection, queued, refuse, unavailable, options, note, closed, actor, MAP, proposal, queueOff });
  return { page, errors };
}
const launch = () => chromium.launch({ headless: true, args: ['--disable-gpu'],
  channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
const step = (id, action, selection = {}, surface = MAP) => ({ step_id: id, source: { kind: 'panel', surface_id: surface, action_id: action },
  selection: { actor: 'hero', ...selection } });
// The queue is a tab in the panel suite: open it as a player does.
const queuePanel = (page) => page.locator('.action-sequence').first();
const openQueue = (page) => page.getByRole('tab', { name: /Queued actions/ }).click();

test('cast cards switch aim modes and queue the exact group, including the caster', { timeout: TEST_TIMEOUT_MS }, async () => {
  const projection = structuredClone(fixture);
  const surface = projection.surfaces.find((item) => item.id === MAP);
  const record = JSON.parse(fs.readFileSync(path.join(__dirname, '../rulesets/srd-lite/package-record.json'), 'utf8'));
  const casts = record.ui_surfaces.find((item) => item.id === MAP).actions.filter((a) => a.bindings?.spell);
  surface.actions.push(...casts.map((action) => ({ ...action, actor_parameter: 'caster_state', response_policy: 'on_request',
    available: true, checks_required: true, map_preview_enabled: true })));
  const hero = surface.data.entities.find((body) => body.id === 'hero');
  hero.castable_spells = [
    { spell: 'bless', label: 'Bless', targeting: { action: 'cast-group', limits: { spell_slot_1: 3 } } },
    { spell: 'sleep', label: 'Sleep', targeting: { action: 'cast-point', shape: 'sphere', size: 5 } },
    { spell: 'thunderwave', label: 'Thunderwave', targeting: { action: 'cast-direction', shape: 'cube', size: 15 } },
    { spell: 'flame_strike', label: 'Flame Strike', targeting: { action: 'cast-point', shape: 'cylinder', size: 10 } },
    { spell: 'lightning_bolt', label: 'Lightning Bolt', targeting: { action: 'cast-direction', shape: 'line', size: 100 } },
    { spell: 'speak_with_animals', label: 'Speak with Animals', targeting: { action: 'cast-self' } },
  ].map((choice) => ({ ...choice, slots: ['spell_slot_1'] }));
  const browser = await launch();
  try {
    const { page, errors } = await open(browser, { projection });
    const map = page.locator(`[data-panel-id="${MAP}"]`);
    const queue = map.locator('.map-commit-strip .ruleset-panel-action');
    const ready = (spell) => map.locator(`[data-cast-spell="${spell}"]`).click({ timeout: 5000 });
    const click = (id) => map.locator(`[data-tactical-entity="${id}"]`).click({ timeout: 5000 });
    await ready('speak_with_animals');
    assert.ok(await queue.isEnabled());
    for (const [spell, shape] of [['sleep', 'sphere'], ['thunderwave', 'cube'], ['flame_strike', 'cylinder'], ['lightning_bolt', 'line']]) {
      await ready(spell);
      assert.ok(await queue.isDisabled());
      await click('guard');
      assert.ok(await map.locator(`[data-cast-area="${shape}"]`).isVisible());
      assert.ok(await queue.isEnabled());
    }
    await ready('bless');
    assert.ok(await queue.isDisabled());
    await click('hero');
    await click('guard');
    assert.match(await map.locator('.tactical-selection-summary').innerText(), /2 of 3/);
    await queue.click({ timeout: 5000 });
    await page.waitForFunction(() => window.refusalCalls.compose.length, null, { timeout: 5000 });
    const saved = await page.evaluate(() => window.refusalCalls.compose.at(-1).steps[0]);
    assert.equal(saved.source.action_id, 'cast-group');
    assert.deepEqual(saved.selection.targets, ['hero', 'guard']);
    assert.equal(saved.selection.spell, 'bless');
    assert.equal(saved.selection.slot, 'spell_slot_1');
    assert.equal('aim_point' in saved.selection, false);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('a refused cast with a move and End turn queued behind it drops both and the turn still ends', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const refusal = "Casting needs this creature's available combat action.";
    const { page, errors } = await open(browser, {
      queued: [step('cast', 'cast-fire_bolt', { target: 'guard', spell: 'fire_bolt' }), step('move', 'move-walk', { aim_point: [10, 0, 0] })],
      refuse: { 'cast-fire_bolt': refusal },
    });
    const end = page.locator(`[data-panel-id="${MAP}"] button.map-end-turn`, { hasText: 'End combat turn' }).first();
    await end.waitFor();
    assert.equal(await end.isDisabled(), false, 'a refusal waiting in the queue never turns End combat turn off');
    await end.click();
    await openQueue(page);
    const note = queuePanel(page).locator('.sequence-dropped');
    await note.waitFor();
    assert.equal(await note.innerText(), `Not done: Cast Fire Bolt. ${refusal} Also not done: Move. Your turn still ends.`);
    const calls = await page.evaluate(() => window.refusalCalls);
    assert.equal(calls.execute.length, 2, 'the refused run, then the turn end on its own');
    assert.deepEqual(calls.execute[1], [['end-turn', 'pending']]);
    assert.deepEqual(calls.compose.at(-2).steps, [], 'the refused cast and the move behind it leave the queue');
    const after = await page.evaluate(() => window.refusalQA.state.actionSequence);
    assert.deepEqual(after.steps.map((item) => [item.source.action_id, item.status]), [['end-turn', 'committed']]);
    assert.equal(after.status, 'completed');
    assert.equal(calls.submitted.length, 1, 'Sylvia answers the ended turn once');
    assert.equal(await queuePanel(page).locator('[data-sequence-reconfirm]').count(), 0, 'no stopped queue is left to review');
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('Execute stops at a refused middle step, keeps the first, drops the rest with one note, and the turn stays open', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const refusal = 'Ray of Frost needs a target within 60 feet.';
    const { page, errors } = await open(browser, {
      queued: [step('move', 'move-walk', { aim_point: [10, 0, 0] }), step('ray', 'cast-ray_of_frost', { target: 'guard', spell: 'ray_of_frost' }),
        step('attack', 'attack-melee-strength', { target: 'guard' })],
      refuse: { 'cast-ray_of_frost': refusal },
    });
    await openQueue(page);
    const execute = queuePanel(page).locator('[data-sequence-execute]');
    await execute.waitFor();
    assert.equal(await execute.isDisabled(), false);
    await execute.click();
    const note = queuePanel(page).locator('.sequence-dropped');
    await note.waitFor();
    assert.equal(await note.innerText(), `Not done: Cast Ray Of Frost. ${refusal} Also not done: Melee (Str).`);
    const calls = await page.evaluate(() => window.refusalCalls);
    assert.equal(calls.execute.length, 1, 'nothing runs past the refusal and no turn end is invented');
    const after = await page.evaluate(() => window.refusalQA.state.actionSequence);
    assert.deepEqual(after.steps.map((item) => [item.source.action_id, item.status]), [['move-walk', 'committed']]);
    assert.equal(await execute.isDisabled(), true, 'nothing is left for Execute');
    assert.equal(await queuePanel(page).locator('[data-sequence-reconfirm]').count(), 0);
    const end = page.locator(`[data-panel-id="${MAP}"] button.map-end-turn`, { hasText: 'End combat turn' }).first();
    assert.equal(await end.isDisabled(), false, 'the turn is still the player’s to end');
    // Negative: the off Execute does nothing.
    await execute.click({ force: true });
    await page.waitForTimeout(300);
    assert.equal((await page.evaluate(() => window.refusalCalls.execute.length)), 1);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('every map bar action with Queue off says why beside it, and the off Queue queues nothing', { timeout: TEST_TIMEOUT_MS }, async () => {
  const actions = fixture.surfaces.find((item) => item.id === MAP).actions.filter((action) => action.id !== 'end-turn');
  const unavailable = Object.fromEntries(actions.map((action) => [action.id, `${action.label} is spent for this turn.`]));
  const browser = await launch();
  try {
    const { page, errors } = await open(browser, { unavailable });
    const map = page.locator(`[data-panel-id="${MAP}"]`);
    const seen = [];
    for (const action of actions) {
      const choice = map.locator(`[data-tactical-action="${action.id}"]`).first();
      if (!(await choice.count())) continue;
      // A mode the character can't use at all is off in the bar itself, with its reason.
      if (await choice.isDisabled()) {
        assert.ok(await choice.getAttribute('aria-description'), `${action.id}: the off choice says why`);
        continue;
      }
      await choice.click();
      const sources = Object.values(action.bindings || {});
      await page.evaluate(({ MAP, target, aim }) => {
        const api = window.refusalQA;
        const surface = api.state.panelProjection.surfaces.find((item) => item.id === MAP);
        if (target) api.updateTacticalSelection(surface, api.tacticalTargetSelection(surface, 'guard'));
        if (aim) api.updateTacticalSelection(surface, { aim_point: [10, 0, 0], target: null, destination: null });
        api.renderRulesetPanelProjection(api.state.panelProjection);
      }, { MAP, target: sources.includes('target'), aim: sources.includes('aim_point') });
      const queue = map.locator('.map-commit-strip .ruleset-panel-action');
      const reason = map.locator('.map-commit-strip .map-commit-reason');
      await page.waitForFunction(({ MAP, text }) => document.querySelector(`[data-panel-id="${MAP}"] .map-commit-strip .map-commit-reason`)
        ?.textContent === text, { MAP, text: unavailable[action.id] }, { timeout: 10000 }).catch(async (error) => {
        throw new Error(`${action.id}: strip reads ${JSON.stringify(await map.locator('.map-commit-strip').innerText().catch(() => 'nothing'))}; ${error.message}`);
      });
      assert.equal(await queue.isDisabled(), true, `${action.id}: Queue is off`);
      assert.equal(await queue.getAttribute('aria-description'), unavailable[action.id], `${action.id}: the button carries the reason`);
      assert.equal(await reason.isVisible(), true, `${action.id}: the reason shows in the strip`);
      await queue.click({ force: true });
      seen.push(action.id);
    }
    await page.waitForTimeout(300);
    assert.ok(['move-walk', 'attack-melee-strength', 'cast-fire_bolt', 'dash'].every((id) => seen.includes(id)), JSON.stringify(seen));
    assert.deepEqual(await page.evaluate(() => window.refusalCalls.compose), [], 'no off Queue queued anything');
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

const attack = 'attack-melee-strength';
for (const [whose, options, words] of [
  ['the owner’s words', [{ action: attack, available: false, reason: 'No Action left after the steps already queued.' }],
    /^No Action left after the steps already queued\.$/],
  ['the page’s words where the Ruleset declares no cost', [{ action: attack, cost_declared: false }],
    /^Your action is already queued \(Cast Fire Bolt\)\.$/],
]) test(`an attack after a queued cast says in ${whose} that no action is left, beside its off Queue`, { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await open(browser, { queued: [step('cast', 'cast-fire_bolt', { target: 'guard', spell: 'fire_bolt' })], options });
    const map = page.locator(`[data-panel-id="${MAP}"]`);
    await map.locator(`[data-tactical-action="${attack}"]`).first().click();
    await page.evaluate((MAP) => {
      const api = window.refusalQA;
      const surface = api.state.panelProjection.surfaces.find((item) => item.id === MAP);
      api.updateTacticalSelection(surface, api.tacticalTargetSelection(surface, 'guard'));
      api.renderRulesetPanelProjection(api.state.panelProjection);
    }, MAP);
    const reason = map.locator('.map-commit-strip .map-commit-reason');
    await reason.waitFor();
    assert.match(await reason.innerText(), words);
    assert.equal(await map.locator('.map-commit-strip .ruleset-panel-action').isDisabled(), true);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

// The two rests as SRD Lite declares them, the owner's policy beside them: they need the player's yes and run at once.
const record = JSON.parse(fs.readFileSync(path.join(__dirname, '../rulesets/srd-lite/package-record.json'), 'utf8'));
const isRest = (action) => / Rest$/.test(action.label);
const CHARACTER = record.ui_surfaces.find((item) => item.actions?.some(isRest)).id;
const RESTS = record.ui_surfaces.find((item) => item.id === CHARACTER).actions.filter(isRest);
const restId = (label) => RESTS.find((action) => action.label === label).id;
function restingProjection() {
  const projection = structuredClone(fixture);
  projection.surfaces.find((item) => item.id === CHARACTER).actions = RESTS.map((action) => ({ ...action, available: true,
    actor_parameter: null, response_policy: 'automatic', checks_required: false, map_preview_enabled: false }));
  for (const surface of projection.surfaces) if (surface.data?.combat) surface.data.combat.encounter_active = false;
  return projection;
}
const restStep = step('kept', restId('Long Rest'), {}, CHARACTER);
const PASSES = { preview: { version: 1, title: 'Long Rest', subtitle: '8 hours pass for the whole party.', summary: [], details: [], actions: [] } };
const question = (page) => page.locator('dialog.ask-dialog');
const pressRest = async (page, label = 'Long Rest') => {
  await page.getByRole('tab', { name: /^Character/ }).first().click();
  await page.locator(`[data-panel-id="${CHARACTER}"] [data-panel-action-id="${restId(label)}"]`).first().click();
};
const ran = (page) => page.evaluate(() => ({ composed: window.refusalCalls.compose.length, run: window.refusalCalls.execute.length,
  direct: window.refusalCalls.direct.length }));

for (const queueOff of [false, true])
  test(`a rest asks before any time passes, with the queue ${queueOff ? 'off' : 'on'}`, { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await launch();
    try {
      const { page, errors } = await open(browser, { projection: restingProjection(), proposal: PASSES, queueOff });
      for (const answer of ['Cancel', 'Escape']) {
        await pressRest(page);
        await question(page).waitFor();
        assert.equal(await question(page).locator('h2').innerText(), 'Long Rest');
        assert.equal(await question(page).locator('.ask-dialog-message').innerText(), '8 hours pass for the whole party. This can’t be undone.');
        if (process.env.SYLVIA_REST_SHOTS && answer === 'Cancel' && !queueOff) await page.screenshot({ path: path.join(process.env.SYLVIA_REST_SHOTS, 'rest.png') });
        if (answer === 'Escape') await page.keyboard.press('Escape');
        else await question(page).getByRole('button', { name: answer }).click();
        await question(page).waitFor({ state: 'detached' });
        assert.deepEqual(await ran(page), { composed: 0, run: 0, direct: 0 }, `${answer} passes no time and queues nothing`);
      }
      // Yes: it runs once, and the queue doesn't ask a second time.
      await pressRest(page);
      await question(page).locator('button[value="confirm"]').click();
      await page.waitForFunction(() => window.refusalCalls.execute.length + window.refusalCalls.direct.length === 1);
      assert.equal(await question(page).count(), 0);
      assert.deepEqual(await ran(page), queueOff ? { composed: 0, run: 0, direct: 1 } : { composed: 1, run: 1, direct: 0 });
      assert.deepEqual(errors, []);
    } finally { await browser.close(); }
  });

test('a rest still asks when the rules have no words for it, and does not when they need no answer', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    for (const proposal of [null, { preview: null }]) {
      const { page } = await open(browser, { projection: restingProjection(), proposal });
      await pressRest(page, 'Short Rest');
      await question(page).waitFor();
      assert.equal(await question(page).locator('h2').innerText(), 'Short Rest');
      assert.equal(await question(page).locator('.ask-dialog-message').innerText(), 'This happens at once for the whole party and can’t be undone.');
      assert.deepEqual(await ran(page), { composed: 0, run: 0, direct: 0 });
      await page.close();
    }
    const { page } = await open(browser, { projection: restingProjection(), proposal: { ...PASSES, confirmation_required: false } });
    await pressRest(page);
    await page.waitForFunction(() => window.refusalCalls.execute.length === 1);
    assert.equal(await question(page).count(), 0);
  } finally { await browser.close(); }
});

test('Execute stops at the question when a rest waits in the queue, and End turn asks nothing', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await open(browser, { projection: restingProjection(), proposal: PASSES,
      queued: [step('walk', 'move-walk', { destination: [1, 1, 0] }), restStep] });
    await openQueue(page);
    const execute = queuePanel(page).locator('[data-sequence-run]');
    await execute.click();
    await question(page).getByRole('button', { name: 'Cancel' }).click();
    await question(page).waitFor({ state: 'detached' });
    assert.deepEqual(await ran(page), { composed: 0, run: 0, direct: 0 }, 'nothing in the queue ran');
    assert.equal(await queuePanel(page).locator('[data-sequence-remove]').count(), 2, 'both steps still wait');
    await execute.click();
    await question(page).locator('button[value="confirm"]').click();
    await page.waitForFunction(() => window.refusalCalls.execute.length === 1);
    assert.deepEqual(errors, []);
    await page.close();
    const fight = await open(browser, { queued: [step('end', 'end-turn')], proposal: PASSES });
    await openQueue(fight.page);
    await queuePanel(fight.page).locator('[data-sequence-run]').click();
    await fight.page.waitForFunction(() => window.refusalCalls.execute.length === 1);
    assert.equal(await question(fight.page).count(), 0, 'End turn stays one press');
    assert.deepEqual(await fight.page.evaluate(() => window.refusalCalls.previews), []);
  } finally { await browser.close(); }
});

// Every control SRD Lite declares, drawn for one character that has a use of each: refused, it looks off to the eye
// (faded, or a dashed edge) and says why; allowed, it looks lit. The look is read from the drawn page, not its markup.
for (const [name, refused, turn] of [
  ['the rules refuse looks off and says why', true, null],
  ['that can be used looks lit', false, null],
  ['looks off and says why while the Game Master works', true, 'hero'],
  ['looks off and says why on another creature’s turn', true, 'guard'],
]) test(`every control ${name}`, { timeout: TEST_TIMEOUT_MS }, async () => {
  const projection = structuredClone(fixture);
  const record = JSON.parse(fs.readFileSync(path.join(__dirname, '../rulesets/srd-lite/package-record.json'), 'utf8'));
  const declared = [MAP, SHEET].flatMap((id) => {
    const surface = projection.surfaces.find((item) => item.id === id);
    surface.actions = record.ui_surfaces.find((item) => item.id === id).actions.map((action) => ({ ...action,
      actor_parameter: Object.keys(action.bindings || {}).find((key) => action.bindings[key] === 'actor'),
      available: true, checks_required: Boolean(action.intent), response_policy: 'on_request' }));
    return surface.actions.map((action) => ({ surface: id, action }));
  });
  const uses = Object.fromEntries(declared.map(({ action }) => [action.cost?.resource, 1]).filter(([name]) => name));
  for (const { data } of projection.surfaces) if (data?.entities?.hero) for (const key of ['resources', 'resource_maxima'])
    data.entities.hero[key] = { ...data.entities.hero[key], ...uses };
  const spell = { spell: 'pep_talk', label: 'Pep Talk', slots: ['one'], targeting: { action: 'cast-self' } };
  projection.surfaces.find((item) => item.id === MAP).data.entities.find((body) => body.id === 'hero').castable_spells = [spell];
  const closed = turn ? 'Waiting for the Game Master' : null;
  const answer = (label) => ({ available: !refused, reason: refused ? closed || `${label} is refused.` : null });
  const options = declared.map(({ surface, action }) => ({ surface, action: action.id, asks_gm: !action.intent,
    shared: Boolean(action.intent) && !action.actor_parameter, ...answer(action.label),
    casts: action.id === 'cast-self' ? [{ spell: spell.spell, slot: 'one', ...answer(spell.label) }] : [] }));
  if (turn) {
    for (const { action } of declared) if (action.intent) action.available = false;
    projection.surfaces.find((item) => item.renderer === 'encounter').data.combat.active_actor = turn;
    delete projection.surfaces.find((item) => item.renderer === 'encounter').data.combat.current_actor;
    if (turn !== 'hero') projection.player_control = { available: false, focused_actor_id: null, actors: [] };
  }
  const unavailable = refused ? Object.fromEntries(declared.map(({ action }) => [action.id, `${action.label} is refused.`])) : {};
  const browser = await launch();
  try {
    const { page, errors } = await open(browser, { projection, options, unavailable, note: refused ? 'No Game Master here.' : null, closed, actor: turn || 'hero' });
    const drawn = () => page.evaluate((panels) => [...document.querySelectorAll(panels.map((id) => `[data-panel-id="${id}"] button`).join())]
      .map((button) => ({ button, id: ['castSpell', 'grimoireSpell', 'tacticalAction', 'panelActionId', 'sayAction', 'readyMapAction'].map((key) => button.dataset[key]).find(Boolean) }))
      .filter(({ id }) => id)
      .map(({ button, id }) => {
        const style = getComputedStyle(button);
        return { id, panel: button.closest('[data-panel-id]').dataset.panelId, queue: Boolean(button.closest('.map-commit-strip')), looksOff: Number(style.opacity) < 1 || style.borderTopStyle === 'dashed',
          why: button.getAttribute('aria-description') || '' };
      }), [MAP, SHEET]);
    await page.getByRole('tab', { name: /^\W*Character/ }).first().click();
    const casts = declared.filter(({ action }) => action.bindings?.spell).map(({ action }) => action.id);
    const wanted = [...new Set(declared.map(({ action }) => action.id).filter((id) => !casts.includes(id)).concat(spell.spell))];
    const says = turn ? /^Waiting for the Game Master$|’s turn\. Your actions return on your turn\.$|^No Game Master here\.$/ : / is refused\.$|^No Game Master here\.$/;
    // The checks of the sheet's own buttons arrive after the first draw.
    let controls = [];
    for (let left = 40; left > 0; left -= 1) {
      controls = (await drawn()).filter((control) => !control.queue);
      if (wanted.every((id) => controls.some((control) => control.id === id)) && !controls.some((control) => /^Checking/.test(control.why))) break;
      await page.waitForTimeout(250);
    }
    if (process.env.SYLVIA_WEBUI_QA_OUTPUT)
      await page.screenshot({ path: path.join(process.env.SYLVIA_WEBUI_QA_OUTPUT, `controls-${turn ? `${turn}-turn` : refused ? 'refused' : 'allowed'}.png`) });
    assert.deepEqual(wanted.filter((id) => !controls.some((control) => control.id === id)), [], 'every declared control is drawn');
    assert.deepEqual(controls.filter((control) => control.looksOff !== refused), [], refused ? 'each looks off' : 'each looks lit');
    if (refused) assert.deepEqual(controls.filter((control) => !says.test(control.why)), [], 'each says why');
    const turned = new Set(declared.filter(({ action }) => action.intent && action.actor_parameter).map(({ action }) => action.id));
    if (turn === 'guard') assert.deepEqual(controls.filter((control) => control.panel === MAP && !/’s turn\. Your actions return/.test(control.why) && turned.has(control.id)), [], 'the map says whose turn it is');
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});
