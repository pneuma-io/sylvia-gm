// The Combat Lab's page draws what the desktop app draws. Each saved campaign tests/lab_play.cjs kept
// is opened twice, in the Lab's page and in the app itself (its own host and owner, on a profile
// holding that campaign), and the map, the panels and the story are compared element by element.
// One difference is meant: a button the app hands to the Game Master is off in the Lab, and says why.
//
//   node tests/lab_page.cjs PAGE PLAYS HOST [SHOTS]
//
// HOST is the app's program (sylvia-gm). LAB_BROWSER names the browser, as in lab_play.cjs.
const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const readline = require('node:readline');
const zlib = require('node:zlib');
const playwright = require('playwright');
const { serve } = require('./lab_server.cjs');

const [page_, plays, host_, shots] = process.argv.slice(2);
assert.ok(page_ && plays && host_, 'usage: node tests/lab_page.cjs PAGE PLAYS HOST [SHOTS]');
const BAR = 40;
const SIZE = { width: 1600, height: 900 };
const GAME_MASTERS = '[data-say-action]';

/** The app's host on a profile of its own that holds `saved`. */
async function app(saved) {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'sylvia-lab-app-'));
  const data = path.join(folder, 'data');
  fs.mkdirSync(data);
  fs.copyFileSync(saved, path.join(data, 'authority.sqlite3'));
  const child = spawn(path.resolve(host_), ['--webui', '--data-root', data, '--port', '0'], {
    cwd: folder,
    stdio: ['ignore', 'pipe', 'inherit'],
  });
  const origin = await new Promise((resolve, reject) => {
    child.on('exit', (code) => reject(new Error(`the app's host exited (${code})`)));
    readline.createInterface({ input: child.stdout }).on('line', (line) => {
      const ready = /^Sylvia WebUI ready: (.*)\/app\.html$/.exec(line);
      if (ready) resolve(ready[1]);
    });
  });
  const stop = async (page) => {
    const gone = child.exitCode === null ? new Promise((resolve) => child.on('exit', resolve)) : null;
    await page
      ?.evaluate(() => fetch('/api/stop', { method: 'POST', headers: { 'X-Sylvia-WebUI': '1' } }))
      .catch(() => {});
    const slow = setTimeout(() => child.kill(), 20000);
    await gone;
    clearTimeout(slow);
    fs.rmSync(folder, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
  };
  return { origin, stop };
}

/** What is drawn in `selector`, one line for each element: what it is, how it looks, what it says. */
const drawn = (page, selector) =>
  page.evaluate(
    ({ selector, gameMasters }) => {
      const lines = [];
      const state = ['disabled', 'title', 'aria-description'];
      const walk = (node, depth) => {
        if (node.nodeType === Node.TEXT_NODE) {
          const text = node.textContent.replace(/\s+/g, ' ').trim();
          if (text) lines.push(`${' '.repeat(depth)}"${text}"`);
          return;
        }
        if (node.nodeType !== Node.ELEMENT_NODE) return;
        const attributes = [...node.attributes]
          .filter(({ name }) => !['id', 'aria-labelledby', 'aria-describedby', 'aria-controls', 'for'].includes(name))
          .filter(({ name }) => !(node.matches(gameMasters) && state.includes(name)))
          .map(({ name, value }) => `${name}=${JSON.stringify(value)}`)
          .sort();
        lines.push(`${' '.repeat(depth)}<${node.localName} ${attributes.join(' ')}>`);
        for (const child of node.childNodes) walk(child, depth + 1);
      };
      const root = document.querySelector(selector);
      if (root) walk(root, 0);
      return lines;
    },
    { selector, gameMasters: GAME_MASTERS },
  );

/** How many of the Game Master's buttons the Lab draws. Each is off, with the reason. */
async function gameMastersButtons(page, reason) {
  const buttons = await page.locator(`#ruleset-panel-host ${GAME_MASTERS}`).evaluateAll((all) =>
    all.map((button) => ({
      name: button.textContent.trim(),
      off: /** @type {HTMLButtonElement} */ (button).disabled,
      says: button.getAttribute('title'),
    })),
  );
  for (const { name, off, says } of buttons)
    assert.deepEqual({ name, off, says }, { name, off: true, says: reason }, 'a Game Master’s button is off');
  return buttons.length;
}

/** The size of the play area, beside whatever else the window holds. */
async function room(page) {
  const { width, height } = await page.locator('#play-columns').boundingBox();
  return { width: Math.round(width), height: Math.round(height) };
}

/** The story from its first message: the page loads the older ones a few at a time. A long story takes a
 * while on a busy computer, so the limit is on each step. */
async function wholeStory(page) {
  for (let step = 'older'; step !== 'all';) {
    const next = await page.waitForFunction(
      () => {
        const older = document.querySelector('#chronology [data-chronology-key="older-history"]');
        if (!older) return 'all';
        const button = /** @type {HTMLButtonElement | null} */ (older.querySelector('[data-load-older]'));
        if (!button) return false;
        if (/Could not/.test(button.innerText)) return 'refused';
        button.click();
        return 'older';
      },
      null,
      { timeout: 60000, polling: 100 },
    );
    step = await next.jsonValue();
    assert.notEqual(step, 'refused', 'the page loads its older messages');
  }
}

async function steady(page) {
  await page.locator('.ruleset-map-panel [data-tactical-entity], .lab-cannot-run').first().waitFor({ timeout: 60000 });
  assert.equal(await page.locator('.lab-cannot-run').count(), 0, 'the page can run the fight');
  await page.waitForFunction(
    () => {
      const w = /** @type {any} */ (window);
      const now = document.querySelector('#ruleset-panel-host')?.innerHTML || '';
      if (now !== w.labDrawn) w.labSince = performance.now();
      w.labDrawn = now;
      return performance.now() - w.labSince > 2500;
    },
    null,
    { timeout: 120000, polling: 250 },
  );
}

async function main() {
  const lab = await serve(path.resolve(page_));
  const manifest = JSON.parse(fs.readFileSync(path.join(page_, 'lab.json'), 'utf8'));
  const saves = manifest.files.find((file) => file.name === 'saved');
  const name = process.env.LAB_BROWSER || (process.platform === 'win32' ? 'msedge' : 'chromium');
  const kind = name === 'firefox' || name === 'webkit' ? name : 'chromium';
  const browser = await playwright[kind].launch({ channel: kind === name ? undefined : name });
  if (shots) fs.mkdirSync(shots, { recursive: true });
  let different = 0;
  try {
    for (const moment of ['opened', 'middle', 'lost', 'won']) {
      const saved = path.join(plays, `${moment}.sqlite3`);
      const inLab = await browser.newPage({ viewport: { ...SIZE, height: SIZE.height + BAR } });
      await inLab.route(`**/${saves.url}`, (route) =>
        route.fulfill({ body: zlib.gzipSync(fs.readFileSync(saved)), contentType: 'application/octet-stream' }),
      );
      await inLab.goto(lab.origin);
      await steady(inLab);

      const host = await app(saved);
      let inApp;
      // A page that fails must still stop its app: the check waits for as long as the app runs.
      try {
        const open = async (viewport) => {
          const page = await browser.newPage({ viewport });
          await page.goto(`${host.origin}/app.html`);
          await page.locator('[data-home-campaign-id]').last().click();
          await page.locator('.ruleset-map-panel [data-tactical-entity]').first().waitFor({ timeout: 60000 });
          return page;
        };
        // The app has a side rail and a bar of its own. Its window is that much larger, so the play
        // area is the same size in both. The first page only measures that: the app fits the map once
        // and remembers it, so the second is a new visitor's.
        const measured = await open(SIZE);
        const [want, has] = [await room(inLab), await room(measured)];
        await measured.close();
        inApp = await open({
          width: SIZE.width + want.width - has.width,
          height: SIZE.height + want.height - has.height,
        });
        await steady(inApp);
        assert.deepEqual(await room(inApp), want, 'the play area is the same size in both');

        await Promise.all([inLab, inApp].map(wholeStory));
        assert.ok(await gameMastersButtons(inLab, manifest.note), 'the Lab draws a button the Game Master decides');
        for (const part of ['.ruleset-map-panel', '#ruleset-panel-host', '#chronology']) {
          const [one, two] = [await drawn(inLab, part), await drawn(inApp, part)];
          const at = one.findIndex((line, index) => line !== two[index]);
          if (!one.length || at >= 0 || one.length !== two.length) {
            different += 1;
            const from = at < 0 ? Math.min(one.length, two.length) : at;
            console.log(
              `${moment} ${part}: ${one.length} lines in the Lab, ${two.length} in the app; first different, line ${from}:`,
            );
            console.log(
              `  Lab: ${one.slice(from, from + 3).join('\n       ')}\n  app: ${two.slice(from, from + 3).join('\n       ')}`,
            );
          } else console.log(`${moment} ${part}: the same, ${one.length} lines`);
        }
        if (shots) {
          await inLab.screenshot({ path: path.join(shots, `${moment}-lab.png`) });
          await inApp.screenshot({ path: path.join(shots, `${moment}-app.png`) });
        }
      } finally {
        await host.stop(inApp);
      }
      await inApp.close();
      await inLab.close();
    }
  } finally {
    await browser.close();
    lab.close();
  }
  assert.equal(different, 0, 'the Lab draws what the app draws');
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
