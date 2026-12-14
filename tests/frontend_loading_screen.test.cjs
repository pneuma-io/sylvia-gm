const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const frontend = path.join(__dirname, '..', 'src-tauri', 'frontend');
const read = (name) => fs.readFileSync(path.join(frontend, name), 'utf8');

// loading-screen.js shows its scene only while the overlay says one of its ordinary starting
// lines. Those lines are set elsewhere (app.html and app.js), so a rewording there must fail here
// rather than silently stop the scene from ever showing.
test("the starting scene's lines are the overlay's ordinary starting lines", () => {
  const list = read('loading-screen.js').match(/const STARTING = \[([^\]]*)\];/);
  assert(list, 'STARTING list not found in loading-screen.js');
  const starting = [...list[1].matchAll(/'([^']*)'/g)].map((m) => m[1]);
  assert.equal(starting.length, 2);

  const html = read('app.html');
  const first = html.match(/<div class="connecting-text">([^<]*)<\/div>/);
  assert(first, 'the overlay text not found in app.html');
  assert(starting.includes(first[1]), `app.html opens on ${JSON.stringify(first[1])}, not in STARTING`);

  const js = read('app.js');
  const set = [...js.matchAll(/querySelector\('\.connecting-text'\)\.textContent\s*=\s*'([^']*)'/g)].map((m) => m[1]);
  for (const line of starting) {
    assert(line === first[1] || set.includes(line), `${JSON.stringify(line)} is no longer set on the overlay`);
  }
});

// The page's overlay orders its casts as the window does (src/splash/scene.rs, Order::scenes): it
// opens on any cast, so every category opens about as often as its share of the casts; every
// round shows each cast once; no two casts of one category come in a row. Runs the page's own
// `shuffled` with a seeded Math.random.
const vm = require('node:vm');

function pageOrder() {
  const text = read('loading-screen.js');
  const source = text.match(/  const shuffled = \(groups, first\) => \{[\s\S]*?\n  \};\n/);
  assert(source, 'shuffled not found in loading-screen.js');
  assert.match(
    text,
    /const nextCast = shuffled\(\s*casts\.map\(\(name\) => name\.split\('-'\)\[0\]\),\s*casts\.length,\s*\);/,
  );
  const page = { window: {} };
  vm.runInNewContext(read('loading-messages.js'), page);
  const casts = page.window.SylviaStartCasts;
  const category = (/** @type {string} */ name) => name.split('-')[0];
  // One context for every load; each load reseeds its Math.random (mulberry32).
  let state = 0;
  const random = () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const context = { Math: Object.create(Math, { random: { value: random } }), Array, Map };
  const shuffled = vm.runInNewContext(`${source[0]}; shuffled`, context);
  /** A fresh page load with its own seed. */
  const load = (/** @type {number} */ seed) => {
    state = seed;
    return shuffled(casts.map(category), casts.length);
  };
  return { casts, category, load };
}

test('a page load opens on any cast, so every category opens about as often as its casts share', () => {
  const { casts, category, load } = pageOrder();
  assert.ok(casts.length >= 34);
  const categories = [...new Set(casts.map(category))];
  assert.equal(categories.length, 6);
  const loads = 6800;
  const byCast = new Map();
  const byCategory = new Map();
  for (let seed = 0; seed < loads; seed++) {
    const first = casts[load(seed * 7919 + 950)()];
    byCast.set(first, (byCast.get(first) || 0) + 1);
    byCategory.set(category(first), (byCategory.get(category(first)) || 0) + 1);
  }
  for (const name of casts) assert.ok(byCast.get(name) > 0, `${name} never opens`);
  for (const name of categories) {
    const expected = (loads * casts.filter((cast) => category(cast) === name).length) / casts.length;
    const share = (byCategory.get(name) || 0) / expected;
    assert.ok(share > 0.8 && share < 1.2, `${name} opens ${byCategory.get(name)} times, not about ${expected}`);
  }
});

test('the page shows every cast once a round, never two of one category in a row', () => {
  const { casts, category, load } = pageOrder();
  for (let seed = 0; seed < 200; seed++) {
    const next = load(seed * 104729 + 1);
    const shown = Array.from({ length: 3 * casts.length }, () => next());
    for (let round = 0; round < 3; round++) {
      const names = shown.slice(round * casts.length, (round + 1) * casts.length).map((k) => casts[k]);
      assert.deepEqual([...names].sort(), [...casts].sort(), `seed ${seed}, round ${round}`);
    }
    for (let k = 1; k < shown.length; k++) {
      assert.notEqual(category(casts[shown[k]]), category(casts[shown[k - 1]]), `seed ${seed}, cast ${k}`);
    }
  }
});
