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

// The page's overlay opens on any cast, as the window does (src/splash/scene.rs, Order::scenes): every
// category opens, about as often as its share of the casts. Runs the page's own `shuffled` with a
// seeded Math.random.
test('a page load opens on any cast, so every category opens about as often as its casts share', () => {
  const vm = require('node:vm');
  const source = read('loading-screen.js').match(/  const shuffled = \(count, first\) => \{[\s\S]*?\n  \};\n/);
  assert(source, 'shuffled not found in loading-screen.js');
  assert.match(read('loading-screen.js'), /const nextCast = shuffled\(casts\.length, casts\.length\);/);
  const page = { window: {} };
  vm.runInNewContext(read('loading-messages.js'), page);
  const casts = page.window.SylviaStartCasts;
  assert.ok(casts.length >= 34);
  const category = (name) => name.split('-')[0];
  const categories = [...new Set(casts.map(category))];
  assert.equal(categories.length, 6);

  let state = 950;
  const random = () => {
    // mulberry32
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const context = { Math: Object.create(Math, { random: { value: random } }), Array };
  const shuffled = vm.runInNewContext(`${source[0]}; shuffled`, context);

  const loads = 6800;
  const byCast = new Map();
  const byCategory = new Map();
  for (let load = 0; load < loads; load++) {
    const first = casts[shuffled(casts.length, casts.length)()];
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
