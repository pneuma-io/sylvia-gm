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
        'panelFeatureReason',
        'wordsReason',
        'queuedAhead',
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
  answer([{ action: 'vent', cost: 'Costs 1 Pressure' }, { action: 'sing', asks_gm: true }, { action: 'tar' }]);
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
  assert.equal(api.panelActionBlockedReason(sheet, action('vent'), 'hero'), 'Checking whether this action is available…');
  assert.ok(has(api.panelMarkup(sheet), 'vent'));
  assert.equal(has(api.panelMarkup(sheet), 'dive'), false);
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
  assert.equal(api.state.panelOptions, options);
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
  // An answer that never arrives is counted, and the panels are drawn by their hints.
  /** @type {string[]} */
  const faults = [];
  context.window.SylviaLocalDiagnostics = { record: (/** @type {string} */ category) => faults.push(category) };
  api.state.bridge.player_options = async () => Promise.reject(new Error('no such command'));
  assert.equal(await api.renderRulesetPanels(projection.campaign_id), true);
  assert.equal(api.state.panelOptions, null);
  assert.deepEqual(faults, ['panel_options_unread']);
});
