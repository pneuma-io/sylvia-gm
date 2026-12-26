// @ts-check
// The Combat map tells a creature that is down from one that stands and from a dead one: by its figure's marks
// and by what a screen reader says. The map is a real SRD Lite owner projection.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { runFrontend } = require('./frontend_sources.cjs');

const fixture = JSON.parse(
  fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'),
);

/** The hero's and the guard's figure and mark, once `change` was made to the projection. */
function figures(/** @type {(entities: any, projection: any) => void} */ change) {
  const projection = structuredClone(fixture);
  const surface = (/** @type {string} */ renderer) =>
    projection.surfaces.find((/** @type {any} */ item) => item.renderer === renderer);
  // Every surface that carries a creature's record carries the same one.
  const entities = surface('encounter').data.entities;
  for (const { renderer, data } of projection.surfaces)
    if (renderer !== 'encounter' && data.entities && !Array.isArray(data.entities))
      for (const id of Object.keys(data.entities)) if (entities[id]) data.entities[id] = entities[id];
  change(entities, projection);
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
  runFrontend(context, { expose: { downQA: ['state', 'renderTacticalGridPanel'] } });
  const api = context.window.downQA;
  api.state.panelProjection = projection;
  const map = surface('coordinate_map');
  const html = api.renderTacticalGridPanel(map.data, map.id);
  return Object.fromEntries(
    [...html.matchAll(/<button type="button" class="tactical-entity[\s\S]*?<\/button>/g)].map(([button]) => [
      button.match(/data-tactical-entity="([^"]+)"/)?.[1],
      {
        said: button.match(/aria-label="([^"]+)"/)?.[1].split(/[,;] /)[1],
        down: / data-down=""/.test(button),
        dead: / data-defeated=""/.test(button),
      },
    ]).map(([id, look]) => {
      // The mark is drawn beside the figures, over their names.
      const [, beneath, mark] =
        html.match(new RegExp(`class="map-body-mark( beneath)?" data-body-mark="(\\w+)" data-mark-of="${id}"`)) || [];
      assert.equal(mark, look.dead ? 'dead' : look.down ? 'down' : undefined, id);
      return [id, beneath ? { ...look, beneath: true } : look];
    }),
  );
}

test('a creature at 0 hit points is down, a dead one is defeated, and a standing one is neither', () => {
  const standing = figures(() => {});
  assert.deepEqual([standing.hero.down, standing.hero.dead], [false, false]);
  assert.doesNotMatch(standing.hero.said || '', /down|unconscious|dead/);

  const down = figures(({ hero }) => Object.assign(hero, { hp: 0, conditions: ['unconscious', 'prone'] }));
  assert.deepEqual(down.hero, { said: 'down at 0 HP', down: true, dead: false });
  assert.equal(down.guard.down, false);

  const dead = figures(({ hero }) => Object.assign(hero, { hp: 0, is_alive: false, conditions: ['unconscious'] }));
  assert.deepEqual(dead.hero, { said: 'dead', down: false, dead: true });
  const beaten = figures(({ guard }) => Object.assign(guard, { hp: 0, conditions: ['unconscious'] }));
  assert.deepEqual(beaten.guard, { said: 'dead', down: false, dead: true });
});

test('an unconscious creature is down while it still has hit points, whichever side it is on', () => {
  const put = figures(({ hero, guard }) => {
    guard.conditions = ['unconscious'];
    Object.assign(hero, { conditions: ['unconscious'], rest_added_unconscious: true });
  });
  assert.deepEqual(put.guard, { said: 'unconscious', down: true, dead: false });
  assert.deepEqual(put.hero, { said: 'asleep', down: true, dead: false });
  assert.equal(figures(({ hero }) => { hero.conditions = ['prone']; }).hero.down, false);
});

test('a party member who is down shows it when no fight lists them', () => {
  const after = figures(({ hero }, projection) => {
    Object.assign(hero, { hp: 0, conditions: ['unconscious'] });
    projection.surfaces.find((/** @type {any} */ item) => item.renderer === 'encounter').data.entities = {};
  });
  assert.deepEqual(after.hero, { said: 'down at 0 HP', down: true, dead: false });
});

test('a creature the map does not show, or whose record gives no hit points, shows nothing', () => {
  const unseen = figures(({ guard }, projection) => {
    guard.conditions = ['unconscious'];
    const { data } = projection.surfaces.find((/** @type {any} */ item) => item.renderer === 'coordinate_map');
    data.entities = data.entities.filter((/** @type {any} */ body) => body.id !== 'guard');
  });
  assert.deepEqual(Object.keys(unseen), ['hero']);
  assert.equal(unseen.hero.down, false);
  const unstated = figures(({ hero }) => { delete hero.hp; delete hero.conditions; });
  assert.equal(unstated.hero.down, false);
});

test('a mark goes beneath a living figure that lies over its own, so nobody living seems dead', () => {
  const place = (/** @type {number[]} */ hero, /** @type {number[]} */ guard, /** @type {any} */ facts, wide = {}) =>
    figures((entities, projection) => {
      Object.assign(entities.guard, facts);
      const { data } = projection.surfaces.find((/** @type {any} */ item) => item.renderer === 'coordinate_map');
      for (const body of data.entities) {
        if (body.id === 'hero') body.position = hero;
        if (body.id === 'guard') body.position = guard;
        if (body.id in wide) body.occupied_space.diameter = wide[body.id];
      }
    });
  const dead = { hp: 0 };
  const seen = { said: 'dead', down: false, dead: true };
  assert.deepEqual(place([2.25, 0, 0], [0, 0, 0], dead).guard, { ...seen, beneath: true });
  assert.deepEqual(place([5, 0, 0], [0, 0, 0], dead).guard, seen);
  // On one spot the two are drawn side by side, or the small one over the large one: the mark stays in view.
  assert.deepEqual(place([0, 0, 0], [0, 0, 0], dead).guard, seen);
  assert.deepEqual(place([0, 0, 0], [0, 0, 0], dead, { hero: 15 }).guard, seen);
  assert.deepEqual(place([0, 0, 0], [0, 0, 0], dead, { guard: 15 }).guard, seen);
  const both = figures(({ hero, guard }, projection) => {
    Object.assign(hero, { hp: 0, is_alive: false });
    Object.assign(guard, dead);
    const { data } = projection.surfaces.find((/** @type {any} */ item) => item.renderer === 'coordinate_map');
    for (const body of data.entities) body.position = [0, 0, 0];
  });
  assert.deepEqual([both.hero.beneath, both.guard.beneath], [undefined, undefined]);
});
