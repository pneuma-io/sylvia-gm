// @ts-check
// Figures that stand on one spot are drawn so that each can be seen and picked; one alone is drawn as before.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { runFrontend } = require('./frontend_sources.cjs');

const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));

/** The style of each figure's button, after `change` to the map's data. @param {(data: any) => void} change */
function drawn(change) {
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
  runFrontend(context, { expose: { spotQA: ['state', 'panelMarkup'] } });
  const api = context.window.spotQA;
  const projection = structuredClone(fixture);
  const map = projection.surfaces.find((/** @type {any} */ surface) => surface.renderer === 'coordinate_map');
  change(map.data);
  api.state.panelProjection = projection;
  const html = api.panelMarkup(map);
  /** @type {Record<string, any>} */
  const styles = {};
  for (const entity of map.data.entities) {
    const style = new RegExp(`data-tactical-entity="${entity.id}"[^>]* style="([^"]+)"`).exec(html)?.[1] || '';
    const number = (/** @type {RegExp} */ pattern) => Number(pattern.exec(style)?.[1] || 0);
    styles[entity.id] = {
      style,
      x: number(/left:([\d.]+)px/) + number(/translate\(calc\(-50% \+ ([-\d.]+)px/),
      y: number(/top:([\d.]+)px/) + number(/, calc\(-50% \+ ([-\d.]+)px/),
      size: number(/;width:([\d.]+)px/),
      reach: number(/--coordinate-hit-size:([\d.]+)px/),
      over: /z-index:9/.test(style),
    };
  }
  return styles;
}
const of = (/** @type {any} */ data, /** @type {string} */ id) =>
  data.entities.find((/** @type {any} */ item) => item.id === id);
/** Two medium figures. @param {any} data */
const medium = (data) =>
  ['hero', 'guard'].map((id) =>
    Object.assign(of(data, id), {
      occupied_space: { status: 'declared', diameter: 5 },
      footprint: { kind: 'circle', radius: 2 },
    }),
  );

test('two creatures of one size on one square stand side by side, and neither covers the other', () => {
  const { hero, guard } = drawn((data) => {
    const [one, two] = medium(data);
    two.position = [...one.position];
  });
  const apart = Math.hypot(hero.x - guard.x, hero.y - guard.y);
  assert.ok(apart >= 24, `${apart} px apart at normal zoom`);
  for (const figure of [hero, guard]) {
    assert.ok(figure.size > 0 && figure.size < apart, 'the figures are clear of each other');
    assert.ok(figure.reach <= apart + 0.1, "the place to press doesn't reach the other's");
  }
});

test('a creature on its own is drawn as before, however near the next one stands', () => {
  const { hero, guard } = drawn((data) => {
    const [one, two] = medium(data);
    two.position = [one.position[0] + 5, one.position[1], one.position[2]];
  });
  for (const { style } of [hero, guard]) {
    assert.match(style, /transform:translate\(-50%, -50%\);--coordinate-hit-size:28px$/);
  }
});

test('a small creature inside a much larger one is drawn over it', () => {
  const { hero, guard } = drawn((data) => {
    const [one, two] = medium(data);
    two.position = [...one.position];
    two.occupied_space.diameter = 10;
  });
  assert.ok(hero.over && !guard.over);
  assert.equal(hero.size * 2, guard.size);
});
