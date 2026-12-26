// What the page says while a creature the player can't see has the turn in a fight: it names nobody.
const test = require('node:test');
const assert = require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');
const sandbox = { window: {}, document: { addEventListener() {} } };
runFrontend(sandbox, {
  expose: {
    page: ['state', 'renderEncounterPanel', 'mapTurnLabelMarkup', 'otherTurnReason', 'noActorReason', 'gmCreatureTurn'],
  },
});
const { page } = sandbox.window;
const words = (html) =>
  html
    .replace(/<[^>]*>/g, ' ')
    .replace(/\s+/g, ' ')
    .trim();
const entities = { ann: { name: 'Ann', hp: 9, max_hp: 9 }, crab: { name: 'Crab', hp: 4, max_hp: 4 } };
/** The page with this fight, as the owner sends it. */
function fight(combat, more = {}) {
  const data = { combat: { encounter_active: true, round: 2, order: ['ann', 'crab'], ...combat }, entities, ...more };
  page.state.panelProjection = {
    revision: 5,
    player_control: { available: false, actors: [{ id: 'ann', name: 'Ann' }] },
    surfaces: [
      { id: 'fight', renderer: 'encounter', data },
      { id: 'status', renderer: 'key_value', data: { 'Active side': 'enemies' } },
    ],
  };
  return words(page.renderEncounterPanel(data));
}

test('an unseen creature has the turn: the round, the order from the next one, and no name', () => {
  const said = fight({ current_actor: null, active_actor: null }, { unseen_turn: { next: 'crab' } });
  assert.match(said, /^Round 2 Round 2 Up next/);
  assert.doesNotMatch(said, /Current|Acting now/);
  assert.match(said, /Crab.* in 1 .*Ann.* in 2/);
  assert.equal(words(page.mapTurnLabelMarkup()), 'Round 2');
  assert.equal(page.otherTurnReason(), 'It isn’t your turn. Your actions return on your turn.');
  assert.equal(page.noActorReason(true), 'It isn’t your turn. Your actions return on your turn.');
  assert.equal(page.gmCreatureTurn(), null);
});

test('a turn the player sees is named as before', () => {
  const said = fight({ current_actor: 'crab', active_actor: 'crab' });
  assert.match(said, /^Round 2 Round 2 · Current: Crab .*Acting now Crab .*Up next .*Ann.* in 1/);
  assert.equal(words(page.mapTurnLabelMarkup()), 'Crab’s turn · Round 2');
  assert.equal(page.otherTurnReason(), 'It’s Crab’s turn. Your actions return on your turn.');
});
