// A creature that is down or dead isn't said to have an Action, a Bonus Action or a Reaction ready.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');

/** What the panels say Bo has ready in a fight, with `bo` as Bo's record. */
function ready(/** @type {Record<string, unknown>} */ bo, /** @type {string} */ turn = 'ann') {
  /** @type {any} */
  const context = { window: {}, document: { addEventListener() {} } };
  runFrontend(context, { expose: { page: ['state', 'actionReadinessMarkup'] } });
  const { page } = context.window;
  const record = { name: 'Bo', max_hp: 9, bonus_action_available: true, reaction_available: true, ...bo };
  const combat = {
    encounter_active: true,
    turn_active: true,
    round: 1,
    current_actor: turn,
    active_actor: turn,
    action_available: true,
  };
  page.state.panelProjection = {
    surfaces: [{ id: 'fight', renderer: 'encounter', data: { combat, entities: { bo: record } } }],
  };
  return page
    .actionReadinessMarkup(record, 'bo')
    .replace(/<[^>]*>/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

test('one who stands says what is ready', () => {
  assert.equal(ready({ hp: 4 }), 'Waiting for turn Bonus ready Reaction ready');
  assert.equal(ready({ hp: 4 }, 'bo'), 'Action ready Bonus ready Reaction ready');
  assert.equal(ready({}), 'Waiting for turn Bonus ready Reaction ready', 'a record without hit points');
});

test('one who is down or dead says nothing is ready, on their turn or off it', () => {
  for (const bo of [
    { hp: 0 },
    { hp: 0, conditions: ['unconscious'] },
    { hp: 4, conditions: ['unconscious'] },
    { hp: 0, is_alive: false },
  ])
    for (const turn of ['ann', 'bo']) assert.equal(ready(bo, turn), '', JSON.stringify(bo));
});
