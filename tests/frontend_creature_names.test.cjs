// One name for a creature on every panel, the map and the queue, from the page's own scripts.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');

const map = (entities) => ({ id: 'map', renderer: 'coordinate_map', data: { actor_reference: 'participant_ref',
  map: { grid: { cell_size: 5, unit: 'ft' } }, entities } });
const body = (id, actor_ref, label, position = [0, 0, 0]) => ({ id, actor_ref, position, display: { label, kind: 'creature' } });
const HERO = { id: 'pc-1', data: { name: 'Neri Vale' } };
const fight = (records, bodies, active = true) => ({ campaign_id: 'one', surfaces: [
  { id: 'party', renderer: 'party', data: { participants: [HERO], entities: { 'pc-1': {}, ...records } } },
  { id: 'fight', renderer: 'encounter', data: { participants: [HERO], entities: { 'pc-1': {}, ...records },
    combat: { encounter_active: active, turn_active: active, current_actor: 'foe-2', group_order: true,
      order: ['pc-1', 'foe-1', 'foe-2'].map((entity_id) => ({ entity_id })) } } },
  ...(bodies ? [map(bodies)] : []) ] });

function page(projection, target) {
  const context = { window: {}, document: { addEventListener() {} } };
  runFrontend(context, { expose: { names: ['state', 'sequenceMarkup', 'bodyName', 'creatureName', 'mapTurnHolder',
    'renderEncounterPanel'] } });
  const api = context.window.names;
  Object.assign(api.state, { activeSessionId: 'gm', activeSessionRole: 'dm', view: 'session',
    bridge: { compose_action_sequence() {} }, panelProjection: projection,
    actionSequence: { session_id: 'gm', status: 'completed', steps: [
      { step_id: 'hit', label: 'Attack', status: 'committed', source: { action_id: 'attack' }, selection: { actor: 'body-1', target } }] } });
  return api;
}
const encounter = (api) => api.renderEncounterPanel(api.state.panelProjection.surfaces[1].data);

test('an enemy the scene labels differently has its recorded name in the list, on the map and in the queue', () => {
  const records = { 'foe-1': { name: 'Scarred Raider' }, 'foe-2': { name: 'Young Raider' } };
  const bodies = [body('body-1', 'pc-1', 'Neri'), body('raider-near', 'foe-1', 'Raider (Near)'), body('raider-2', 'foe-2', 'Raider (Far)')];
  const api = page(fight(records, bodies), 'raider-2');
  assert.deepEqual(bodies.map((item) => api.bodyName(item)), ['Neri Vale', 'Scarred Raider', 'Young Raider']);
  assert.equal(api.mapTurnHolder().name, 'Young Raider');
  assert.match(api.sequenceMarkup(), /Target: Young Raider/);
  assert.match(encounter(api), /Scarred Raider/);
  assert.match(encounter(api), /Young Raider/);
  assert.doesNotMatch(encounter(api) + api.sequenceMarkup(), /Near|Far/);

  // The fight ends: the map goes, and the queue still lists the step by the map body's own id.
  api.state.panelProjection = fight(records, null, false);
  assert.match(api.sequenceMarkup(), /Target: Young Raider/);
});

test('two enemies recorded under one name keep what tells them apart, everywhere', () => {
  const records = { 'foe-1': { name: 'Raider' }, 'foe-2': { name: 'Raider' } };
  const bodies = [body('body-1', 'pc-1', 'Neri'), body('raider-1', 'foe-1', 'Raider by the door'), body('raider-2', 'foe-2', 'Raider with the lamp')];
  const api = page(fight(records, bodies), 'raider-2');
  assert.deepEqual(bodies.map((item) => api.bodyName(item)), ['Neri Vale', 'Raider by the door', 'Raider with the lamp']);
  assert.match(encounter(api), /Raider by the door/);
  assert.equal(api.mapTurnHolder().name, 'Raider with the lamp');
  assert.match(api.sequenceMarkup(), /Target: Raider with the lamp/);
  api.state.panelProjection = fight(records, null, false);
  assert.match(api.sequenceMarkup(), /Target: Raider with the lamp/);
  assert.equal(api.creatureName('foe-1'), 'Raider by the door');
});

test('a body with no record keeps its scene label, and one of another campaign is forgotten', () => {
  const door = body('door', null, 'Cellar door');
  const api = page(fight({}, [door]), 'door');
  assert.equal(api.bodyName(door), 'Cellar door');
  assert.match(api.sequenceMarkup(), /Target: Cellar door/);
  api.state.panelProjection = { ...fight({}, null, false), campaign_id: 'two' };
  assert.match(api.sequenceMarkup(), /Target: door/);
});

test('a body with a record of its own does not lend its name to the creature it stands with', () => {
  const drone = body('drone-1', 'pc-1', 'Scout drone');
  const api = page(fight({ 'drone-1': { name: 'Kestrel' } }, [drone]), 'drone-1');
  assert.equal(api.bodyName(drone), 'Scout drone');
  assert.equal(api.creatureName('pc-1'), 'Neri Vale');
});

test('a creature the panels do not list keeps the label the scene gives it, not its recorded name', () => {
  const records = { 'foe-1': { name: 'Scarred Raider' }, 'foe-2': { name: 'Young Raider' }, stranger: { name: 'Count Ossian' } };
  const cloaked = body('stranger-body', 'stranger', 'Cloaked figure');
  const api = page(fight(records, [body('raider-2', 'foe-2', 'Raider (Far)'), cloaked]), 'stranger-body');
  assert.equal(api.bodyName(cloaked), 'Cloaked figure');
  assert.equal(api.creatureName('stranger'), 'Cloaked figure');
  assert.match(api.sequenceMarkup(), /Target: Cloaked figure/);
  api.state.panelProjection = fight(records, null, false);
  assert.match(api.sequenceMarkup(), /Target: Cloaked figure/);
  assert.equal(api.creatureName('stranger'), 'Cloaked figure');
});
