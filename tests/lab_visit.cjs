// What the built Combat Lab page (cargo xtask lab) says to a visitor the fight can't be played for,.
//
//   node tests/lab_visit.cjs PAGE [SHOTS]
//
// Each visitor is one browser page made to lack one thing. LAB_BROWSER names the browser, as in
// lab_play.cjs. SHOTS gets a screenshot of each.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const playwright = require('playwright');
const { POLICY, serve } = require('./lab_server.cjs');

const [page_, shots] = process.argv.slice(2);
assert.ok(page_, 'usage: node tests/lab_visit.cjs PAGE [SHOTS]');
const ROOT = path.resolve(page_);
const WIDE = { width: 1280, height: 800 };
const PHONE = { width: 390, height: 844 };

// The one visitor whose browser does report an error in the page's scripts.
const UNREADABLE = 'a browser that can’t read the scripts';

/** Serve `body` as one of the page's scripts. */
const script = (page, name, body) =>
  page.route(`**/${name}`, (route) =>
    route.fulfill({ contentType: 'text/javascript', body, headers: { 'Content-Security-Policy': POLICY } }),
  );
const worker = fs.readFileSync(path.join(ROOT, 'worker.js'), 'utf8');

/** The message on the page, or '' when there is none. */
const message = (page) =>
  page.evaluate(() => {
    if (!document.body.classList.contains('lab-cannot-run')) return '';
    const shown = [...document.querySelectorAll('[data-lab-why]')].filter((reason) => reason.getClientRects().length);
    return shown.map((reason) => reason.getAttribute('data-lab-why')).join(' and ');
  });
const told = async (page, why) => {
  await page.locator('.lab-cannot-run').waitFor();
  assert.equal(await message(page), why);
  // Whatever the reason: what does play it, a picture that arrived, and a way to the app.
  const rest = page.locator('.lab-unsupported');
  assert.match(await rest.innerText(), /Chrome, Edge, Firefox and Safari/);
  await rest.locator('img').scrollIntoViewIfNeeded();
  await page.waitForFunction(() => document.querySelector('.lab-unsupported img')?.naturalWidth > 0);
  assert.ok(await rest.locator('[data-lab-download]').isVisible());
  const wide = await page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
  assert.ok(wide <= 0, `the message fits the screen (${wide}px over)`);
};
const plays = async (page) => {
  await page.locator('body:not(.lab-starting)').waitFor({ timeout: 120000 });
  await page.locator('.ruleset-map-panel').first().waitFor();
  assert.equal(await message(page), '');
};

const phone = {
  context: { viewport: PHONE, hasTouch: true },
  // Playwright gives a page touch and leaves the mouse there; a phone has none.
  before: (page) =>
    page.addInitScript(() => {
      const real = window.matchMedia.bind(window);
      window.matchMedia = (query) =>
        /any-pointer/.test(query) ? /** @type {any} */ ({ matches: /coarse/.test(query) }) : real(query);
    }),
};
/** @type {Record<string, { context?: any, before?: (page: any) => any, then: (page: any, asked: string[]) => any }>} */
const VISITORS = {
  'a phone': {
    ...phone,
    then: async (page, asked) => {
      await told(page, 'computer');
      assert.ok(!asked.some((name) => name.startsWith('engine-')), 'a phone downloads no engine');
    },
  },
  'a narrow window, then a wider one': {
    context: { viewport: { width: 700, height: 800 } },
    then: async (page, asked) => {
      await told(page, 'window');
      assert.ok(!asked.some((name) => name.startsWith('engine-')), 'nothing is downloaded yet');
      await page.setViewportSize(WIDE);
      await plays(page);
    },
  },
  'a page loaded again in the middle of an action': {
    // What the app keeps in the browser until it knows an action was saved. That fight is gone.
    before: (page) =>
      page.addInitScript(
        ([campaign, session]) =>
          localStorage.setItem(
            `sylvia-panel-recovery-v1:${campaign}:${session}`,
            JSON.stringify({ campaign_id: campaign, session_id: session, operation_id: 'an-earlier-fight' }),
          ),
        ['combat-lab-fight', 'combat-lab-session'],
      ),
    then: async (page) => {
      await plays(page);
      await page.locator('.map-end-turn:enabled').first().waitFor();
      assert.equal(await page.getByText('An earlier action is still being confirmed').count(), 0);
    },
  },
  'a page loaded again during the enemies’ turn': {
    // What the app keeps in the tab, to pick up a reply still being made. That reply ended with its page.
    before: (page) =>
      page.addInitScript(
        ([campaign, session]) =>
          sessionStorage.setItem(
            'sylvia-gm-disconnected-stream',
            JSON.stringify({
              version: 2,
              streams: [
                { campaign_id: campaign, session_id: session, session_role: 'dm', attempt_id: 'an-earlier-reply' },
              ],
            }),
          ),
        ['combat-lab-fight', 'combat-lab-session'],
      ),
    then: async (page) => {
      await plays(page);
      await page.locator('.map-end-turn:enabled').first().waitFor();
    },
  },
  'no WebAssembly': {
    before: (page) => page.addInitScript(() => delete (/** @type {any} */ (window).WebAssembly)),
    then: (page) => told(page, 'browser'),
  },
  [UNREADABLE]: {
    before: (page) => script(page, 'lab.js', 'this is not a script'),
    then: (page) => told(page, 'browser'),
  },
  'too little memory': {
    before: (page) =>
      script(
        page,
        'worker.js',
        `${worker}\nWebAssembly.instantiate = async () => { throw new RangeError('could not allocate memory'); };\n`,
      ),
    then: (page) => told(page, 'memory'),
  },
  'a download that fails': {
    before: (page) => page.route('**/rules-*', (route) => route.abort()),
    then: (page) => told(page, 'download'),
  },
  'a fight that takes too long, and a visitor who waits': {
    before: async (page) => {
      await page.clock.install();
      await script(
        page,
        'worker.js',
        "addEventListener('message', () => postMessage({ progress: 100, stage: 'start' }));",
      );
    },
    then: async (page) => {
      await page.getByText('Setting up the fight').waitFor();
      await page.clock.fastForward(30000);
      assert.equal(await message(page), '', 'a slow start is not a failure');
      await page.clock.fastForward(20000);
      await told(page, 'slow');
      await page.getByRole('button', { name: 'Keep waiting' }).click();
      assert.equal(await message(page), '');
    },
  },
};

async function visit(browser, origin, name) {
  const { context: options, before, then } = VISITORS[name];
  const context = await browser.newContext({ viewport: WIDE, ...options });
  const page = await context.newPage();
  page.setDefaultTimeout(30000);
  page.setDefaultNavigationTimeout(60000);
  const asked = [];
  page.on('request', (request) => asked.push(path.basename(new URL(request.url()).pathname)));
  const errors = [];
  if (name !== UNREADABLE) page.on('pageerror', (error) => errors.push(error.message));
  let problem = '';
  try {
    await before?.(page);
    await page.goto(origin);
    await then(page, asked);
    assert.deepEqual(errors, [], 'the page’s scripts ran without an error');
  } catch (error) {
    problem = error.message;
  }
  if (shots) await page.screenshot({ path: path.join(shots, `${name.replace(/[^a-z]+/gi, '-')}.png`) }).catch(() => {});
  await context.close();
  console.log(`${name}: ${problem || 'told'}`);
  return !problem;
}

async function main() {
  if (shots) fs.mkdirSync(shots, { recursive: true });
  const { origin, close } = await serve(ROOT);
  const name = process.env.LAB_BROWSER || (process.platform === 'win32' ? 'msedge' : 'chromium');
  const kind = name === 'firefox' || name === 'webkit' ? name : 'chromium';
  const browser = await playwright[kind].launch({ channel: kind === name ? undefined : name });
  let results = [];
  try {
    results = await Promise.all(Object.keys(VISITORS).map((visitor) => visit(browser, origin, visitor)));
  } finally {
    await browser.close();
    close();
  }
  assert.ok(results.length && results.every(Boolean), 'every visitor was told what they need to know');
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
