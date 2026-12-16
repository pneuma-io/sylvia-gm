const {test} = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const { section } = require('./frontend_sources.cjs');
const defeated = new Set();
const context = {creatureDefeated: (id) => defeated.has(id)};
vm.runInNewContext(section('  function tacticalInitialScroll(', '  function wireTacticalGrid('), context);
const camera = context.tacticalInitialScroll;
const dimensions = {lower: [-100, -100, -100], upper: [100, 100, 100], cellSize: 5};
const viewport = {width: 400, height: 300};
const view = {zoom: 1};

test('public bodies at the origin are visible immediately inside large negative map bounds', () => {
  const data = {entities: [{id: 'hero', position: [0, 0, 0]}, {id: 'guard', position: [5, 0, 3]}]};
  const offset = camera(data, dimensions, view, viewport);
  assert(offset.left > 400 && offset.top > 400, 'The camera must leave the empty minimum-bound corner.');
  for (const entity of data.entities) {
    const x = (entity.position[0] + 100) * 6.4 - offset.left;
    const y = (entity.position[1] + 100) * 6.4 - offset.top;
    assert(x > 0 && x < viewport.width && y > 0 && y < viewport.height);
  }
});

test('widely separated bodies focus the declared actor instead of an empty midpoint', () => {
  const data = {selection: {actor: 'hero'}, entities: [
    {id: 'guard', position: [-90, -90, 0]}, {id: 'hero', position: [90, 90, 0]}]};
  const offset = camera(data, dimensions, view, viewport);
  assert.equal((190 * 6.4 - offset.left), viewport.width / 2);
  assert.equal((190 * 6.4 - offset.top), viewport.height / 2);
});

test('without a projected actor, distant drones listed first do not take the camera from preferred units', () => {
  const data = {entities: [{id: 'drone', position: [80, 80, 0]}, {id: 'far', position: [-90, 90, 0]},
    {id: 'vesper', position: [2, 2, 0]}, {id: 'hex', position: [2, 8, 0]}]};
  const offset = camera(data, dimensions, view, viewport, ['vesper', 'hex', 'far', 'drone']);
  for (const id of ['vesper', 'hex']) {
    const entity = data.entities.find((item) => item.id === id);
    const x = (entity.position[0] + 100) * 6.4 - offset.left;
    const y = (entity.position[1] + 100) * 6.4 - offset.top;
    assert(x > 0 && x < viewport.width && y > 0 && y < viewport.height, id + ' is framed');
  }
  assert.equal(((2 + 100) * 6.4 - offset.left), viewport.width / 2, 'unfit preferred bodies do not move the frame');
});

test('empty, malformed or hidden-sized maps do not invent a camera target', () => {
  assert.equal(camera({entities: []}, dimensions, view, viewport), null);
  assert.equal(camera({entities: [{position: [NaN, 0]}, {position: [999, 0]}]}, dimensions, view, viewport), null);
  assert.equal(camera({entities: [{position: [0, 0]}]}, dimensions, view, {width: 0, height: 0}), null);
});

test('a new map zooms to frame the fight in quarter steps, never past the zoom buttons', () => {
  const fit = context.tacticalFitZoom;
  const grid = {lower: [-60, -60, 0], upper: [60, 60, 20], cellSize: 5};
  const pair = {entities: [{id: 'hero', position: [0, 0, 0]}, {id: 'wolf', position: [20, 0, 0]}]};
  // Four squares apart plus three spare on each side: 320 px wide at 100%.
  assert.equal(fit(pair, grid, {width: 1000, height: 600}), 2);
  assert.equal(fit(pair, grid, {width: 560, height: 600}), 1.75);
  const spread = {entities: [{id: 'hero', position: [-50, 0, 0]}, {id: 'wolf', position: [50, 0, 0]}]};
  assert.equal(fit(spread, grid, {width: 400, height: 600}), 0.5);
  assert.equal(fit({entities: []}, grid, {width: 400, height: 600}), null);
  // A defeated body far off doesn't pull the frame away from the living fight.
  const fallen = {entities: [...pair.entities, {id: 'fallen', position: [-55, 0, 0]}]};
  assert.equal(fit(fallen, grid, {width: 1000, height: 600}), 1.25);
  defeated.add('fallen');
  assert.equal(fit(fallen, grid, {width: 1000, height: 600}), 2);
  defeated.clear();
});
