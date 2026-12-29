// @ts-check
// A coordinate map's cast template: one map button and one character-sheet card per spell the selected
// actor can cast (the map projects `castable_spells` per actor), and the chosen spell and slot reach the
// player's selection.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { runFrontend } = require('./frontend_sources.cjs');

const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));

function setup() {
  /** @type {any} */
  const context = {
    window: {
      SylviaPanelHost: {
        create: () => ({
          snapshot: () => null,
          effects: { preferences: () => ({ visual: 'off', volume: 0, muted: true }) },
        }),
      },
    },
    document: { addEventListener() {} },
  };
  runFrontend(context, {
    expose: { castQA: ['state', 'panelMarkup', 'tacticalActionSelection', 'tacticalSelectionGuidance'] },
  });
  const api = context.window.castQA;
  const projection = JSON.parse(JSON.stringify(fixture));
  const map = projection.surfaces.find((/** @type {any} */ surface) => surface.renderer === 'coordinate_map');
  map.actions = map.actions.filter((/** @type {any} */ action) => action.intent !== 'cast_spell');
  map.actions.push({
    id: 'cast',
    intent: 'cast_spell',
    label: 'Cast',
    actor_reference: 'participant_ref',
    target_reference: 'participant_ref',
    bindings: { caster: 'actor', caster_state: 'actor', target: 'target', spell: 'spell', slot_resource: 'slot' },
    params: { verbal_component_available: true },
    spatial_preview: 'segment',
  });
  const hero = map.data.entities.find((/** @type {any} */ entity) => entity.id === 'hero');
  hero.castable_spells = [
    { spell: 'vicious_mockery', label: 'Vicious Mockery', slots: ['cantrip'] },
    { spell: 'healing_word', label: 'Healing Word', slots: ['spell_slot_1', 'spell_slot_2'] },
  ];
  api.state.panelProjection = projection;
  api.state.tacticalSelections[map.id] = { map_revision: map.data.map_revision, actor: 'hero', target: 'guard' };
  api.state.tacticalViews[map.id] = { previewActionId: 'cast' };
  return { api, map, cast: map.actions.find((/** @type {any} */ action) => action.id === 'cast') };
}

test('the map offers one cast button per spell the selected actor can cast, and no fixed spells', () => {
  const { api, map } = setup();
  const html = api.panelMarkup(map);
  const spells = [
    ...html.matchAll(/data-tactical-action="cast" data-cast-spell="([^"]+)" data-cast-slot="([^"]+)"/g),
  ].map((match) => [match[1], match[2]]);
  assert.deepEqual(spells, [
    ['vicious_mockery', 'cantrip'],
    ['healing_word', 'spell_slot_1'],
  ]);
  assert.match(html, /Vicious Mockery/);
  assert.doesNotMatch(html, /Fire Bolt|Ray of Frost|Magic Missile/);
});

test('without a chosen spell the guidance asks for one, and the selection leaves the spell out', () => {
  const { api, map, cast } = setup();
  assert.match(api.tacticalSelectionGuidance(map, cast), /Choose a spell the character can cast/);
  const selection = api.tacticalActionSelection(map, cast);
  assert.equal(selection.spell, undefined);
});

test('a chosen spell and slot reach the selection; a spell the actor cannot cast does not', () => {
  const { api, map, cast } = setup();
  api.state.tacticalViews[map.id].castChoice = { spell: 'healing_word', slot: 'spell_slot_2' };
  assert.deepEqual(
    { ...api.tacticalActionSelection(map, cast), map_revision: undefined },
    { map_revision: undefined, actor: 'hero', target: 'guard', spell: 'healing_word', slot: 'spell_slot_2' },
  );
  assert.equal(api.tacticalSelectionGuidance(map, cast), null);
  api.state.tacticalViews[map.id].castChoice = { spell: 'fire_bolt', slot: 'cantrip' };
  assert.equal(api.tacticalActionSelection(map, cast).spell, undefined);
});

test('an area is drawn at the size the chosen slot gives', () => {
  const { api, map } = setup();
  // A cast at a point, not at a creature.
  const { target, ...bindings } = map.actions.find((/** @type {any} */ action) => action.id === 'cast').bindings;
  map.actions.find((/** @type {any} */ action) => action.id === 'cast').bindings = { ...bindings, origin: 'aim_point' };
  const hero = map.data.entities.find((/** @type {any} */ entity) => entity.id === 'hero');
  const targeting = { action: 'cast', shape: 'sphere', size: 20 };
  hero.castable_spells = [
    { spell: 'fog', label: 'Fog', slots: ['one', 'two'], targeting: { ...targeting, sizes: { one: 20, two: 40 } } },
    { spell: 'fire', label: 'Fire', slots: ['one', 'two'], targeting },
  ];
  api.state.tacticalSelections[map.id].aim_point = [...hero.position];
  const drawn = (/** @type {string} */ spell, /** @type {string} */ slot) => {
    api.state.tacticalViews[map.id].castChoice = { spell, slot };
    const html = api.panelMarkup(map);
    const radius = Number(/data-cast-area="sphere"[^>]* r="([^"]+)"/.exec(html)?.[1]);
    return { feet: (radius * map.data.map.grid.cell_size) / 32, words: /Choose a center · (\d+)/.exec(html)?.[1] };
  };
  assert.deepEqual(drawn('fog', 'one'), { feet: 20, words: '20' });
  assert.deepEqual(drawn('fog', 'two'), { feet: 40, words: '40' });
  assert.deepEqual(drawn('fire', 'two'), { feet: 20, words: '20' });
});

test('the character sheet shows one card per castable spell, each naming its spell and slot', () => {
  const { api } = setup();
  const sheet = api.state.panelProjection.surfaces.find(
    (/** @type {any} */ surface) => surface.renderer === 'unit_list',
  );
  const html = api.panelMarkup(sheet);
  const cards = [
    ...html.matchAll(/data-grimoire-cast="cast"[^>]*data-grimoire-spell="([^"]+)" data-grimoire-slot="([^"]+)"/g),
  ].map((match) => [match[1], match[2]]);
  assert.deepEqual(cards, [
    ['vicious_mockery', 'cantrip'],
    ['healing_word', 'spell_slot_1'],
  ]);
});
