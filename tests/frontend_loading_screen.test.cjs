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
