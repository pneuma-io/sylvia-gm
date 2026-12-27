// @ts-check
// The panels draw the owner's answer for every control: who has it, whether it can be used now and
// why not. The controls here belong to a ruleset the page has never seen, with names and costs it
// can't guess from, and carry `cost` hints that say the opposite of the owner wherever both speak.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { runFrontend } = require('./frontend_sources.cjs');

const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));
const actor = { crew: 'actor' };
const SHEET = [
  // The hint would refuse it: this character is of no such class and holds no steam.
  { id: 'vent', intent: 'vent_boiler', label: 'Vent the Boiler', cost: { class: 'stoker', resource: 'steam' } },
  { id: 'sing', say: 'I sing to the crew.', label: 'Work Song', bindings: {} },
  { id: 'dive', intent: 'dive', label: 'Dive' },
  { id: 'moor', intent: 'moor', label: 'Moor for the Night', bindings: { crew: 'party' } },
];
const MAP = [
  { id: 'row', intent: 'row_boat', label: 'Row', bindings: { ...actor, berth: 'aim_point' } },
  {
    id: 'tar',
    intent: 'tar_hull',
    say: 'I tar the hull.',
    label: 'Tar the Hull',
    bindings: { ...actor, spot: 'target' },
  },
  { id: 'hoist', intent: 'hoist', label: 'Hoist', bindings: actor },
];

let MAP_ID = 'boat';
/** @param {any} [extra] */
function setup(extra = {}) {
  /** @type {any} */
  const context = {
    window: {
      SylviaPanelHost: {
        create: () => ({
          snapshot: () => null,
          choose() {},
          effectRevision: () => null,
          effects: { preferences: () => ({ visual: 'off', volume: 0, muted: true }) },
        }),
      },
    },
    document: { addEventListener() {} },
    localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  };
  runFrontend(context, {
    expose: {
      optionsQA: [
        'state',
        'panelMarkup',
        'panelActionBlockedReason',
        'panelActionSelection',
        'controlPicks',
        'keepPick',
        'pickRowsMarkup',
        'panelFeatureReason',
        'wordsReason',
        'queuedAhead',
        'queueAsked',
        'characterActionMarkup',
        'dispatchPanelWindowRequest',
        'ensureSessionActivity',
        'queueProjection',
        'actionReadinessMarkup',
      ],
    },
    inject: [
      [
        'renderRulesetPanels',
        'window.optionsQA = { renderRulesetPanels, readRulesetPanels }; ' +
          'renderRulesetPanelProjection = (projection) => { (globalThis.drawn ||= []).push(projection); };',
      ],
    ],
  });
  const api = context.window.optionsQA;
  const projection = JSON.parse(JSON.stringify(fixture));
  const find = (/** @type {string} */ renderer) =>
    projection.surfaces.find((/** @type {any} */ surface) => surface.renderer === renderer);
  const declared = (/** @type {any[]} */ list) => list.map((item) => ({ bindings: actor, available: true, ...item }));
  const sheet = find('unit_list');
  const map = find('coordinate_map');
  sheet.actions = declared(SHEET);
  map.actions = declared(MAP);
  Object.assign(api.state, {
    activeCampaignId: projection.campaign_id,
    activeSessionId: 'gm',
    activeSessionRole: 'dm',
    panelProjection: projection,
  });
  /** @param {any[]} own @param {any} [more] */
  const answer = (own, more = {}) => {
    const owned = (/** @type {any} */ item) => ({
      surface: MAP.some((action) => action.id === item.action) ? map.id : sheet.id,
      granted: true,
      asks_gm: false,
      cost_declared: item.granted !== null && !item.asks_gm,
      available: true,
      ...item,
    });
    api.state.panelOptions = {
      campaign_id: projection.campaign_id,
      revision: projection.revision,
      closed: null,
      queue_asked: api.queueAsked(),
      queue_counted: more.counted !== false,
      characters: [{ id: 'hero', turn: more.turn || [], options: own.map(owned) }],
      shared: (more.shared || []).map(owned),
    };
  };
  const action = (/** @type {string} */ id) =>
    [...sheet.actions, ...map.actions].find((/** @type {any} */ item) => item.id === id);
  return { api, context, projection, sheet, map, answer, action, ...extra };
}
/** @param {string} html @param {string} id */
const has = (html, id) =>
  new RegExp(`data-(?:panel-action-id|say-action|ready-map-action|tactical-action)="${id}"`).test(html);

test('a control the owner says the character has is shown and open, whatever the panel’s hints say', () => {
  const { api, sheet, answer, action } = setup();
  answer([
    { action: 'vent', cost: { text: 'Costs 1 Pressure', spends: [] } },
    { action: 'sing', asks_gm: true },
    { action: 'tar' },
  ]);
  const html = api.panelMarkup(sheet);
  assert.match(html, /aria-label="Features and items"/);
  assert.match(html, /Vent the Boiler<\/span><small class="feature-why"[^>]*>Costs 1 Pressure</);
  assert.ok(has(html, 'sing'));
  assert.ok(has(html, 'tar'));
  assert.equal(api.panelActionBlockedReason(sheet, action('vent'), 'hero'), '');
});

test('a control the owner doesn’t list for the character is drawn nowhere', () => {
  const { api, sheet, map, answer } = setup();
  answer([{ action: 'row' }], { shared: [{ action: 'moor' }] });
  const [sheetHtml, mapHtml] = [api.panelMarkup(sheet), api.panelMarkup(map)];
  for (const id of ['vent', 'sing', 'dive', 'tar']) assert.equal(has(sheetHtml, id), false, id);
  assert.ok(has(sheetHtml, 'moor'), 'the whole party’s control stays');
  for (const id of ['tar', 'hoist']) assert.equal(has(mapHtml, id), false, id);
  assert.ok(has(mapHtml, 'row'));
});

test('a character’s control on the whole party stands with their features, and the party’s own with the rests', () => {
  const { api, sheet, answer } = setup();
  sheet.actions.push({ id: 'feed', label: 'Feed Everyone', bindings: { ...actor, mates: 'party' }, available: true });
  answer([{ action: 'feed' }], { shared: [{ action: 'moor' }] });
  const [, features, rests] = api.panelMarkup(sheet).split('class="feature-group"');
  assert.match(features, /aria-label="Features and items"/);
  assert.ok(has(features, 'feed'));
  assert.match(rests, /aria-label="Rest"/);
  assert.ok(has(rests, 'moor') && !has(rests, 'feed'));
  answer([], { shared: [{ action: 'moor' }] });
  assert.equal(has(api.panelMarkup(sheet), 'feed'), false, 'not a character’s without the feature');
});

test('a refusal is the owner’s sentence, on the control', () => {
  const { api, sheet, map, answer, action } = setup();
  const reason = 'The boiler is cold.';
  answer([
    { action: 'vent', available: false, reason },
    { action: 'row' },
    { action: 'hoist', available: false, reason },
  ]);
  assert.equal(api.panelActionBlockedReason(sheet, action('vent'), 'hero'), reason);
  assert.match(
    api.panelMarkup(sheet),
    /class="feature-tile ruleset-panel-action is-off"[^>]*data-panel-action-id="vent"[^>]*disabled title="The boiler is cold\."/,
  );
  assert.match(api.panelMarkup(map), /class="map-action-choice is-off" data-tactical-action="hoist"/);
});

test('what no rules place keeps the panel’s own hints', () => {
  const { api, sheet, answer, action } = setup();
  answer([
    { action: 'vent', granted: null },
    { action: 'dive', granted: null },
  ]);
  const html = api.panelMarkup(sheet);
  assert.equal(has(html, 'vent'), false, 'limited by its hint to a class this character isn’t');
  assert.ok(has(html, 'dive'));
  assert.doesNotMatch(html, /Features and items/);
  assert.equal(api.panelActionBlockedReason(sheet, action('dive'), 'hero'), '');
});

test('where the ruleset declares no cost, a hint still refuses, and never opens or places a control', () => {
  const { api, sheet, answer, action, projection } = setup();
  const hero = projection.surfaces.find((/** @type {any} */ item) => item.renderer === 'party').data.entities.hero;
  hero.resources = { ...hero.resources, steam: 0 };
  answer([{ action: 'vent', cost_declared: false }]);
  assert.equal(api.panelFeatureReason(sheet, action('vent'), 'hero'), 'No uses left.');
  answer([{ action: 'vent' }]);
  assert.equal(api.panelFeatureReason(sheet, action('vent'), 'hero'), '');
  hero.resources.steam = 2;
  const reason = 'The boiler is cold.';
  answer([{ action: 'vent', cost_declared: false, available: false, reason }]);
  assert.equal(api.panelFeatureReason(sheet, action('vent'), 'hero'), reason);
  answer([{ action: 'sing', asks_gm: true }]);
  assert.equal(has(api.panelMarkup(sheet), 'vent'), false, 'the owner says the character has no such control');
  // Words run no rules, so nothing declares what they cost: the hint does.
  action('sing').cost = { resource: 'breath' };
  hero.resources.breath = 0;
  assert.equal(api.wordsReason(sheet, action('sing'), 'hero'), 'No uses left.');
});

test('answers for another revision still place a control, and it stays off until the next read', () => {
  const { api, sheet, answer, action } = setup();
  answer([{ action: 'vent', available: false, reason: 'The boiler is cold.' }]);
  api.state.panelOptions.revision += 1;
  assert.equal(
    api.panelActionBlockedReason(sheet, action('vent'), 'hero'),
    'Checking whether this action is available…',
  );
  assert.ok(has(api.panelMarkup(sheet), 'vent'));
  assert.equal(has(api.panelMarkup(sheet), 'dive'), false);
});

/** @param {any} projection @param {string[]} actions a queue of these map actions, none run yet */
const waiting = (projection, actions) => ({
  campaign_id: projection.campaign_id,
  session_id: 'gm',
  sequence_id: 'q',
  version: actions.length,
  status: 'ready',
  steps: actions.map((id, index) => ({
    step_id: `${id}-${index}`,
    status: 'pending',
    actor: 'hero',
    label: id,
    source: { kind: 'panel', surface_id: MAP_ID, action_id: id },
    selection: { crew: 'hero' },
  })),
});

test('an answer counts only for the queue it was asked about, so a second quick press finds the button off', () => {
  const { api, sheet, answer, action, projection } = setup();
  const vent = () => api.panelActionBlockedReason(sheet, action('vent'), 'hero');
  answer([{ action: 'vent' }]);
  assert.equal(vent(), '');
  api.state.actionSequence = waiting(projection, ['hoist']);
  assert.equal(vent(), 'Checking whether this action is available…', 'the answer is about the queue before the press');
  assert.ok(has(api.panelMarkup(sheet), 'vent'), 'who has it doesn’t change');
  answer([{ action: 'vent' }]);
  assert.equal(vent(), '');
  api.state.actionSequence = waiting(projection, ['hoist', 'hoist']);
  assert.equal(vent(), 'Checking whether this action is available…');
  api.state.actionSequence = null;
  assert.equal(vent(), 'Checking whether this action is available…', 'nor once the queue has run');
});

test('the page adds up the queue only where the owner couldn’t count it', () => {
  const { api, map, sheet, answer, action, projection } = setup();
  action('hoist').cost = { economy: 'action' };
  action('dive').cost = { economy: 'action' };
  const dive = () => api.panelActionBlockedReason(sheet, action('dive'), 'hero');
  MAP_ID = map.id;
  api.state.actionSequence = waiting(projection, ['hoist']);
  answer([{ action: 'dive', cost_declared: false }], { counted: false });
  assert.match(dive(), /Your action is already queued/);
  // The owner ran every queued step, one that gives another action among them.
  answer([{ action: 'dive', cost_declared: false }]);
  assert.equal(dive(), '');
  answer([{ action: 'dive', cost_declared: false, available: false, reason: 'The tide is out.' }]);
  assert.notEqual(dive(), '');
});

test('a control a queued step brings back is open, stays in its place and can be queued from a panel window', async () => {
  const { api, sheet, answer, action, projection } = setup();
  sheet.actions.push({ bindings: actor, available: false, id: 'reload', intent: 'reload_weapon', label: 'Reload' });
  MAP_ID = 'boat';
  const waits = waiting(projection, ['hoist']);
  api.state.actionSequence = waits;
  Object.assign(api.state, { activeSnapshot: { revision: projection.revision }, view: 'session', campaigns: [] });
  api.ensureSessionActivity({ sessionId: 'gm', sessionRole: 'dm', campaignId: projection.campaign_id });
  /** @type {any[]} */
  const composed = [];
  api.state.bridge = {
    snapshot: async () => ({ revision: projection.revision }),
    action_sequence: async () => waits,
    compose_action_sequence: async (/** @type {any} */ command) => {
      composed.push(command.steps.map((/** @type {any} */ step) => step.source.action_id));
      const steps = command.steps.map((/** @type {any} */ step) => ({ ...step, status: 'pending' }));
      return { ...command, version: 2, status: 'ready', steps };
    },
  };
  const scope = { campaign_id: projection.campaign_id, session_id: 'gm', current: () => true, owns: () => true };
  const press = () =>
    api.dispatchPanelWindowRequest(
      'queue_panel_action',
      {
        campaign_id: projection.campaign_id,
        session_id: 'gm',
        surface_id: sheet.id,
        panel_action_id: 'reload',
        operation_id: 'press',
        selection: { crew: 'hero', actor: 'hero' },
      },
      scope,
    );
  const folded = () => /<details[^>]*>(?:(?!<\/details>)[\s\S])*data-panel-action-id="reload"/;
  // The tool is off offer now, and stays off with this queue.
  answer([{ action: 'reload', available: false, reason: 'No shots left.' }]);
  assert.match(api.characterActionMarkup(sheet, 'hero'), folded());
  await assert.rejects(press(), /unavailable/);
  // The step ahead of it gives it back.
  answer([{ action: 'reload' }]);
  assert.equal(api.panelActionBlockedReason(sheet, action('reload'), 'hero'), '');
  assert.doesNotMatch(api.characterActionMarkup(sheet, 'hero'), folded());
  await press();
  assert.deepEqual(JSON.parse(JSON.stringify(composed)), [['hoist', 'reload']]);
});

test('while a reply runs, the panels say whose turn is being played, not that the press is still being sent', () => {
  const { api, sheet, answer, action, projection } = setup();
  const reason = () => api.panelActionBlockedReason(sheet, action('vent'), 'hero');
  answer([{ action: 'vent' }]);
  Object.assign(api.state, { view: 'session', panelIntentPending: { campaignId: projection.campaign_id, sessionId: 'gm' } });
  const activity = api.ensureSessionActivity({ sessionId: 'gm', sessionRole: 'dm', campaignId: projection.campaign_id });
  assert.equal(reason(), 'Sending your last action…', 'until it is saved');
  activity.phase = 'working';
  assert.equal(reason(), 'Sylvia is responding. Actions return when the reply ends.');
  const encounter = projection.surfaces.find((/** @type {any} */ item) => item.renderer === 'encounter').data;
  Object.assign(encounter.combat, { encounter_active: true, current_actor: 'stoker', active_actor: 'stoker' });
  encounter.participants = [{ id: 'stoker', data: { name: 'The Stoker' } }];
  // A changed scene reaches the page as a whole new view.
  api.state.panelProjection = { ...api.state.panelProjection };
  assert.equal(reason(), 'It’s The Stoker’s turn. Your actions return on your turn.');
});

test('a panel window opens the controls the main window opens while steps are queued', () => {
  const main = setup();
  MAP_ID = main.map.id;
  Object.assign(main.api.state, { bridge: { compose_action_sequence() {}, action_sequence() {} } });
  main.api.state.actionSequence = waiting(main.projection, ['hoist']);
  main.answer([{ action: 'vent' }, { action: 'dive', available: false, reason: 'The tide is out.' }]);
  // The window has the panels and the answers the main window drew, and no queue of its own.
  const child = setup();
  child.context.window.__sylviaPanelContext = { window_id: 'sheet' };
  const draw = () => {
    const sent = JSON.stringify([main.api.queueProjection(main.projection), main.api.state.panelOptions]);
    const [projection, options] = JSON.parse(sent);
    Object.assign(child.api.state, { panelProjection: projection, panelOptions: options, actionSequence: null });
    const sheet = projection.surfaces.find((/** @type {any} */ surface) => surface.id === child.sheet.id);
    return (/** @type {string} */ id) => child.api.panelActionBlockedReason(sheet, child.action(id), 'hero');
  };
  let reason = draw();
  assert.equal(reason('vent'), '');
  assert.equal(reason('dive'), 'The tide is out.');
  // The next press in the main window: its answers are still about the queue before it.
  main.api.state.actionSequence = waiting(main.projection, ['hoist', 'hoist']);
  reason = draw();
  assert.equal(reason('vent'), 'Checking whether this action is available…');
  main.answer([{ action: 'vent' }]);
  assert.equal(draw()('vent'), '');
  main.api.state.actionSequence = null;
  assert.equal(draw()('vent'), 'Checking whether this action is available…');
  main.answer([{ action: 'vent' }]);
  assert.equal(draw()('vent'), '');
});

test('what a panel window asks about one target counts the whole queued steps', async () => {
  const { api, map, projection } = setup();
  Object.assign(api.state, { view: 'session', campaigns: [] });
  api.ensureSessionActivity({ sessionId: 'gm', sessionRole: 'dm', campaignId: projection.campaign_id });
  /** @type {any[]} */
  const asked = [];
  api.state.bridge = {
    player_action_availability: async (/** @type {any} */ command) => asked.push(JSON.parse(JSON.stringify(command))),
  };
  const scope = { campaign_id: projection.campaign_id, session_id: 'gm', current: () => true, owns: () => true };
  const requests = [{ source: { kind: 'panel', surface_id: map.id, action_id: 'tar' }, selection: { crew: 'hero' } }];
  const ask = (/** @type {any} */ queued) =>
    api.dispatchPanelWindowRequest(
      'player_action_availability',
      { campaign_id: projection.campaign_id, expected_revision: 1, requests, queued },
      scope,
    );
  const source = { kind: 'panel', surface_id: map.id, action_id: 'hoist' };
  MAP_ID = map.id;
  api.state.actionSequence = waiting(projection, ['hoist']);
  // The window sees the step without its creature.
  await ask([{ source, selection: {} }]);
  api.state.actionSequence = null;
  await ask([{ source, selection: {} }]);
  assert.deepEqual(
    asked.map(({ queued }) => queued),
    [[{ source, selection: { crew: 'hero' } }], undefined],
  );
});

test('a sheet keeps its stance and weapon groups, and Inventory its Reload, where the rules say who has them', () => {
  const { api, sheet, answer } = setup();
  const own = [
    { id: 'stance-low', intent: 'set_stance', label: 'Get Low', params: { stance: 'low' } },
    { id: 'stance-high', intent: 'set_stance', label: 'Stand Tall', params: { stance: 'high' } },
    { id: 'reload', intent: 'reload_weapon', label: 'Reload the Swivel Gun' },
    { id: 'cycle', intent: 'cycle_weapon', label: 'Cycle the Bolt' },
  ];
  sheet.actions = [...sheet.actions, ...own.map((item) => ({ bindings: actor, available: true, ...item }))];
  sheet.data.entities.hero.stance = 'low';
  const drawn = (/** @type {any[]} */ granted) => {
    answer(granted);
    return {
      sheet: api.characterActionMarkup(sheet, 'hero'),
      inventory: api.characterActionMarkup(sheet, 'hero', true),
    };
  };
  const all = own.map(({ id }) => ({ action: id }));
  const [said, hinted] = [drawn(all), drawn(all.map((item) => ({ ...item, granted: null })))];
  for (const { sheet: html, inventory } of [said, hinted]) {
    assert.match(html, /aria-label="Posture"/);
    assert.match(html, /data-panel-action-id="stance-low"[^>]*aria-current="true"/);
    assert.doesNotMatch(html, /data-panel-action-id="stance-high"[^>]*aria-current/);
    for (const id of ['reload', 'cycle']) assert.ok(has(html, id) && has(inventory, id), id);
    assert.equal(has(inventory, 'stance-low'), false);
  }
  drawn(all);
  const whole = api.panelMarkup(sheet);
  for (const { id } of own)
    assert.equal(whole.split(`data-panel-action-id="${id}"`).length - 1, 1, `${id} is drawn once`);
  const some = drawn([{ action: 'stance-low' }, { action: 'cycle' }]);
  for (const id of ['stance-high', 'reload']) assert.equal(has(some.sheet + some.inventory, id), false, id);
  assert.ok(has(some.sheet, 'stance-low') && has(some.inventory, 'cycle'));
});

test('where the host has no Game Master, buttons that only send words are off and give its note', () => {
  const { api, sheet, map, answer, action } = setup();
  answer([{ action: 'vent' }, { action: 'sing', asks_gm: true }, { action: 'tar' }]);
  assert.equal(api.wordsReason(sheet, action('sing'), 'hero'), '');
  api.state.applicationInfo = { version: '1', no_game_master_note: 'There’s no Game Master here.' };
  assert.equal(api.wordsReason(sheet, action('sing'), 'hero'), 'There’s no Game Master here.');
  assert.equal(api.wordsReason(map, action('tar'), 'hero'), 'There’s no Game Master here.');
  assert.match(api.panelMarkup(sheet), /disabled title="There’s no Game Master here\."[^>]*data-say-action="sing"/);
  assert.equal(api.panelActionBlockedReason(sheet, action('vent'), 'hero'), '', 'a rules action needs no Game Master');
});

test('the turn’s chips are the ruleset’s own, one per name', () => {
  const { api, sheet, answer } = setup();
  const count = (/** @type {string} */ label, /** @type {number} */ left, /** @type {number} */ full) => ({
    resource: `${label}-${full}`,
    label,
    left,
    full,
  });
  answer([], {
    turn: [
      count('Stroke', 1, 1),
      count('Watch', 0, 1),
      count('Breath', 1, 2),
      count('Breath', 1, 1),
      count('Boon', 0, 0),
    ],
  });
  const chips = [...api.panelMarkup(sheet).matchAll(/data-econ-state="(on|off)">([^<]+)</g)].map((m) => [m[2], m[1]]);
  assert.deepEqual(chips.slice(0, 3), [
    ['Stroke ready', 'on'],
    ['Watch spent', 'off'],
    ['Breath: 2 left', 'on'],
  ]);
  assert.doesNotMatch(api.panelMarkup(sheet), /Boon|Bonus ready|Action ready/);
});

test('the options are read with the panels, after the queue’s waiting steps, and a host without them still draws', async () => {
  const { api, context, projection } = setup();
  const step = (/** @type {string} */ id, /** @type {string} */ status) => ({
    step_id: id,
    status,
    actor: 'hero',
    source: { kind: 'panel', surface_id: 'boat', action_id: id },
    selection: { crew: 'hero' },
  });
  const sequence = {
    session_id: 'gm',
    sequence_id: 'q',
    version: 3,
    status: 'ready',
    steps: [step('done', 'committed'), step('row', 'pending')],
  };
  /** @type {any[]} */
  const asked = [];
  const options = {
    campaign_id: projection.campaign_id,
    revision: projection.revision,
    closed: null,
    characters: [],
    shared: [],
  };
  api.state.bridge = {
    campaign_panels: async () => projection,
    action_sequence: async () => sequence,
    compose_action_sequence() {},
    player_options: async (/** @type {any} */ command) => (asked.push(JSON.parse(JSON.stringify(command))), options),
  };
  assert.equal(await api.renderRulesetPanels(projection.campaign_id, true), true);
  assert.deepEqual(asked, [
    {
      campaign_id: projection.campaign_id,
      queued: [{ source: { kind: 'panel', surface_id: 'boat', action_id: 'row' }, selection: { crew: 'hero' } }],
    },
  ]);
  assert.deepEqual(JSON.parse(JSON.stringify(api.state.panelOptions)), { queue_asked: api.queueAsked(), ...options });
  // Another answer at the same revision draws again.
  const draws = context.drawn.length;
  let give = (/** @type {any} */ _answer) => {};
  api.state.bridge.player_options = () => new Promise((resolve) => (give = resolve));
  const drawing = api.renderRulesetPanels(projection.campaign_id);
  await new Promise((resolve) => setImmediate(resolve));
  assert.equal(context.drawn.length, draws, 'nothing new is drawn before the owner has answered');
  give({ ...options, closed: 'The tide is out.' });
  await drawing;
  assert.equal(context.drawn.length, draws + 1);
  // While the queue runs and its reply is told, what a finished step changed is drawn without waiting for an
  // answer. The answers follow: the acting creature's turn says what the step spent before the reply ends.
  const encounter = projection.surfaces.find((/** @type {any} */ item) => item.renderer === 'encounter');
  Object.assign(encounter.data.combat, { encounter_active: true, turn_active: true, active_actor: 'hero' });
  const turn = (/** @type {number} */ left) => [
    { id: 'hero', turn: [{ label: 'Oar stroke', left, full: 1 }], options: [] },
  ];
  api.state.panelOptions = { ...api.state.panelOptions, characters: turn(1) };
  let reads = 0;
  api.state.bridge.player_options = () => ((reads += 1), new Promise((resolve) => (give = resolve)));
  api.state.sequencePending = {};
  const settled = () => new Promise((resolve) => setImmediate(resolve));
  projection.revision += 1;
  assert.equal(await api.renderRulesetPanels(projection.campaign_id), true);
  assert.equal(context.drawn.length, draws + 2, 'drawn before the owner has answered');
  assert.match(api.actionReadinessMarkup({}, 'hero'), /Oar stroke ready/);
  // The page draws again and again through a reply: that neither repeats the read nor loses its answer.
  assert.equal(await api.renderRulesetPanels(projection.campaign_id, true), true);
  assert.equal(await api.renderRulesetPanels(projection.campaign_id, true), true);
  assert.equal(reads, 1);
  give({ ...options, revision: projection.revision, characters: turn(0) });
  await settled();
  assert.equal(context.drawn.length, draws + 5, 'the answers draw the panels once more');
  assert.match(api.actionReadinessMarkup({}, 'hero'), /Oar stroke spent/);
  assert.equal(await api.renderRulesetPanels(projection.campaign_id, true), true);
  assert.equal(reads, 1, 'nothing has changed since');
  // Answers about an earlier step never replace what a later one drew, and the end of the run reads its own.
  projection.revision += 1;
  await api.renderRulesetPanels(projection.campaign_id);
  const early = give;
  projection.revision += 1;
  await api.renderRulesetPanels(projection.campaign_id);
  assert.equal(reads, 3);
  early({ ...options, revision: projection.revision - 1, characters: turn(1) });
  await settled();
  assert.match(api.actionReadinessMarkup({}, 'hero'), /Oar stroke spent/);
  const late = give;
  api.state.sequencePending = false;
  api.state.bridge.player_options = async () => ((reads += 1), { ...options, revision: projection.revision });
  assert.equal(await api.renderRulesetPanels(projection.campaign_id, true), true);
  assert.equal(reads, 4);
  const ended = api.state.panelOptions;
  assert.equal(ended.revision, projection.revision);
  late({ ...options, revision: projection.revision, characters: turn(1) });
  await settled();
  assert.equal(api.state.panelOptions, ended);
  // An answer that never arrives is counted, and the panels are drawn by their hints.
  /** @type {string[]} */
  const faults = [];
  context.window.SylviaLocalDiagnostics = { record: (/** @type {string} */ category) => faults.push(category) };
  api.state.bridge.player_options = async () => Promise.reject(new Error('no such command'));
  assert.equal(await api.renderRulesetPanels(projection.campaign_id), true);
  assert.equal(api.state.panelOptions, null);
  assert.deepEqual(faults, ['panel_options_unread']);
});

// ---- What a control asks the player to pick ----
/** @param {any} choices @param {any} [more] */
function asking(choices, more = {}) {
  const page = setup();
  page.answer([{ action: 'dive', choices, ...more }]);
  const { api, sheet, action } = page;
  const dive = action('dive');
  const picks = () => api.controlPicks(sheet, dive, 'hero', { actor: 'hero' });
  return {
    ...page,
    picks,
    rows: () => api.pickRowsMarkup(picks().picks, 'dive'),
    reason: () => api.panelActionBlockedReason(sheet, dive, 'hero'),
    // Values made in the page's own realm compare by what they say.
    sent: () => JSON.parse(JSON.stringify(api.panelActionSelection(sheet, dive, 'hero'))),
    pick: (/** @type {string} */ input, /** @type {string} */ written) => api.keepPick(picks(), input, written),
  };
}
const REEF = { value: 'reef', label: 'The Reef', available: true };
const WRECK = {
  value: 'wreck',
  label: 'The Wreck',
  available: true,
  cost: { text: '1 Air', spends: [{ alternatives: [{ amount: 1, label: 'Air' }] }] },
};
const TRENCH = { value: 'trench', label: 'The Trench', available: false, reason: 'Too deep.' };

test('a list asks, shows an off value with its reason, and sends the value picked', () => {
  const { rows, reason, sent, pick } = asking({ site: { values: [REEF, WRECK, TRENCH] } });
  assert.match(rows(), /<span>site<\/span><select/);
  assert.match(rows(), /<option value="2" disabled>The Trench · Too deep\.<\/option>/);
  assert.match(rows(), /<option value="1">The Wreck · 1 Air<\/option>/);
  assert.equal(reason(), 'Choose the site first.');
  assert.deepEqual(sent(), { actor: 'hero', choices: {} });
  pick('site', '1');
  assert.equal(reason(), '');
  assert.match(rows(), /<option value="1" selected>/);
  assert.deepEqual(sent(), { actor: 'hero', choices: { site: 'wreck' } });
});

test('a value that goes off after it was picked is not sent', () => {
  const { answer, reason, sent, pick } = asking({ site: { values: [REEF, WRECK] } });
  pick('site', '1');
  answer([{ action: 'dive', choices: { site: { values: [REEF, { ...WRECK, available: false }] } } }]);
  assert.equal(reason(), 'Choose the site first.');
  assert.deepEqual(sent().choices, {});
});

test('a value the rules give no name reads as words', () => {
  const { rows } = asking({ kit: { values: [{ ...REEF, label: 'wardens_old_coat' }, WRECK] } });
  assert.match(rows(), />Wardens Old Coat<[\s\S]*>The Wreck · /);
});

test('one value draws nothing and is still sent; one that is off gives its reason', () => {
  const one = asking({ site: { values: [REEF] }, depth: { range: { min: 3, max: 3 } } });
  assert.equal(one.rows(), '');
  assert.equal(one.reason(), '');
  assert.deepEqual(one.sent().choices, { site: 'reef', depth: 3 });
  const off = asking({ site: { values: [TRENCH] } });
  assert.equal(off.rows(), '');
  assert.equal(off.reason(), 'Too deep.');
});

test('a number starts at its least and is held to its bounds', () => {
  const { rows, reason, sent, pick } = asking({ depth: { range: { min: 1, max: 4 } } });
  assert.match(rows(), /type="number"[^>]*min="1" max="4" value="1"/);
  assert.deepEqual(sent().choices, { depth: 1 });
  for (const wrong of ['5', '0', '2.5', '']) {
    pick('depth', wrong);
    assert.equal(reason(), 'Choose from 1 to 4.', wrong);
    assert.deepEqual(sent().choices, {}, wrong);
  }
  pick('depth', '4');
  assert.equal(reason(), '');
  assert.deepEqual(sent().choices, { depth: 4 });
  const none = asking({ depth: { range: { min: 1, max: 0 } } });
  assert.equal(none.reason(), 'There is nothing to choose now.');
});

test('words are trimmed, and asked for while there are none', () => {
  const { rows, reason, sent, pick } = asking({ signal: { text: { max: 12 } } });
  assert.match(rows(), /type="text"[^>]*maxlength="12"/);
  assert.equal(reason(), 'Write the signal first.');
  pick('signal', '  <b>Up</b> ');
  assert.deepEqual(sent().choices, { signal: '<b>Up</b>' });
  assert.match(rows(), /value="  &lt;b&gt;Up&lt;\/b&gt; "/);
});

test('an input that follows another is asked for that one’s value, and not where it asks nothing', () => {
  const { rows, reason, sent, pick } = asking({
    // The owner answers by name, so the one that follows can come first.
    cave: { per: { input: 'site', values: { reef: { values: [REEF, WRECK] } } } },
    site: { values: [REEF, WRECK] },
  });
  assert.doesNotMatch(rows(), /<span>cave/);
  pick('site', '0');
  assert.match(rows(), /<span>site<[\s\S]*<span>cave</);
  assert.equal(reason(), 'Choose the cave first.');
  pick('cave', '1');
  assert.deepEqual(sent().choices, { site: 'reef', cave: 'wreck' });
  pick('site', '1');
  assert.equal(reason(), '');
  assert.deepEqual(sent().choices, { site: 'wreck' });
});

test('the picks stay while the owner’s answer is being read again', () => {
  const { api, projection, rows, reason, pick } = asking({ site: { values: [REEF, WRECK] } });
  pick('site', '0');
  api.state.panelOptions.revision = projection.revision - 1;
  assert.match(rows(), /<option value="0" selected>The Reef/);
  assert.equal(reason(), 'Checking whether this action is available…');
});
