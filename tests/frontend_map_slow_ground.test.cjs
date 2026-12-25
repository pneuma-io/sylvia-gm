// @ts-check
// The map says which ground costs more to cross: once on each patch, and in the key under Map tools.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');

/** The map's markup and key for `cells` ([x, y, cost]). */
function drawn(/** @type {number[][]} */ cells, unit = 'ft') {
  /** @type {any} */
  const context = { window: {}, document: { addEventListener() {} } };
  runFrontend(context, { expose: { groundQA: ['tacticalTerrainMarkup', 'tacticalTerrainKeys', 'tacticalZoneLegend'] } });
  const api = context.window.groundQA;
  const terrain = cells.map(([x, y, cost]) => ({ cell: [x, y], layer_id: 'ground', cost }));
  const data = { map: { grid: { cell_size: 5, unit } }, terrain };
  const html = api.tacticalTerrainMarkup(terrain);
  return {
    squares: (html.match(/class="tactical-terrain"/g) || []).length,
    names: [...html.matchAll(/tactical-terrain-name" style="([^"]+)">([^<]+)</g)].map((match) => [match[1], match[2]]),
    key: api.tacticalZoneLegend([], api.tacticalTerrainKeys(data)).replace(/<[^>]+>/g, '|'),
  };
}

test('each patch of slow ground is named once, across its first row', () => {
  // A patch in the shape of an L, and a square that touches it only at a corner.
  const map = drawn([[2, 1, 2], [3, 1, 2], [2, 2, 2], [4, 2, 2]]);
  assert.equal(map.squares, 4);
  assert.deepEqual(map.names, [
    ['left:64px;top:32px;width:64px', 'Slow ground'],
    ['left:128px;top:64px;width:32px', 'Slow ground'],
  ]);
  assert.match(map.key, /Slow ground\|+each foot costs 2\|/);
});

test('the key gives each cost once, in the map’s own unit; ordinary ground is not called slow', () => {
  const map = drawn([[0, 0, 2], [1, 0, 3], [5, 5, 2], [9, 9, 1]], 'm');
  assert.equal(map.names.length, 2);
  assert.equal((map.key.match(/Slow ground/g) || []).length, 2);
  assert.match(map.key, /each m costs 2.*each m costs 3/);
  assert.deepEqual(drawn([[9, 9, 1]]).names, []);
  assert.equal(drawn([[9, 9, 1]]).key, '');
  assert.deepEqual(drawn([]).names, []);
});
