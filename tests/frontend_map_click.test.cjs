// @ts-check
// Where a click on open ground puts the chosen point, for creatures of each width and at the map's edges.
// frontend_map_click.browser.cjs clicks the shipped page.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');

/** The point for a click at `clicked`, by a creature `diameter` feet wide (none: its space isn't declared). */
function place(/** @type {number[]} */ clicked, /** @type {number | null} */ diameter, map = {}) {
  /** @type {any} */
  const context = { window: {}, document: { addEventListener() {} } };
  runFrontend(context, { expose: { clickQA: ['state', 'tacticalDimensions', 'tacticalGroundPoint'] } });
  const api = context.window.clickQA;
  const space = diameter === null ? {} : { occupied_space: { status: 'declared', kind: 'circle', diameter } };
  const data = {
    map: { id: 'm', bounds: { min: [0, 0, 0], max: [60, 60, 20] }, grid: { cell_size: 5, unit: 'ft', origin: [0, 0] }, ...map },
    map_revision: 1,
    entities: [{ id: 'hero', position: [2.5, 2.5, 0], height: 6, ...space }],
  };
  const surface = { id: 'map', renderer: 'coordinate_map', actions: [], data };
  api.state.panelProjection = { surfaces: [surface], player_control: null };
  api.state.tacticalSelections.map = { map_revision: 1, actor: 'hero' };
  return [...api.tacticalGroundPoint(surface, clicked, api.tacticalDimensions(data, true))];
}

test('a creature stands in the middle of the squares it fills', () => {
  // The place in #1519: the middle of a square stays where it was clicked.
  assert.deepEqual(place([47.5, 32.5, 0], 5), [47.5, 32.5, 0]);
  assert.deepEqual(place([45.1, 34.9, 0], 5), [47.5, 32.5, 0]);
  assert.deepEqual(place([45.1, 34.9, 0], 2.5), [47.5, 32.5, 0], 'a tiny creature');
  assert.deepEqual(place([45.1, 34.9, 0], null), [47.5, 32.5, 0], 'a creature with no declared space');
  assert.deepEqual(place([46, 34, 0], 10), [45, 35, 0], 'two squares wide');
  assert.deepEqual(place([46, 34, 0], 15), [47.5, 32.5, 0], 'three squares wide');
});

test('it stays whole on the map, and on a grid that starts elsewhere', () => {
  assert.deepEqual(place([60, 0, 0], 5), [57.5, 2.5, 0]);
  assert.deepEqual(place([60, 0, 0], 10), [55, 5, 0]);
  assert.deepEqual(place([46, 34, 3], 5, { grid: { cell_size: 5, unit: 'ft', origin: [2, 1] } }), [44.5, 33.5, 3]);
});
