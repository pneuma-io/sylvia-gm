// The cards that say what the player can do once a reply has left them no turn of their own, on the real
// page with a stand-in owner. srd_lite_next_turn_waits.cjs plays the first of them in a fight.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile, APP_PARTS } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const PARTS = [
  'state',
  'ensureSessionActivity',
  'refreshSessionInputAdmission',
  'renderDMHistory',
  'showSessionView',
  'wireControls',
];
const TYPES = { '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.html': 'text/html' };

/** The page in a campaign's story, where the owner says what is `next`. */
async function story(browser, next, width = 1366) {
  const page = await browser.newPage({ viewport: { width, height: width < 500 ? 844 : 768 } });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-next.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.resolve(frontend, name);
    if (!file.startsWith(frontend + path.sep) || !fs.existsSync(file)) return route.abort();
    const body = APP_PARTS.includes(name)
      ? frontendFile(name, { init: false, expose: { nextQA: PARTS } })
      : fs.readFileSync(file);
    await route.fulfill({ body, contentType: TYPES[path.extname(name)] || 'application/octet-stream' });
  });
  await page.goto('https://sylvia-next.test/');
  await page.evaluate((next) => {
    const { state, ensureSessionActivity, renderDMHistory, showSessionView, wireControls } = window.nextQA;
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    window.sent = [];
    const session = { session_id: 'story', role: 'dm', status: 'active', provider_id: 'test', model_id: 'test' };
    Object.assign(state, {
      view: 'session',
      activeCampaignId: 'the-watch',
      activeSessionId: 'story',
      activeSessionRole: 'dm',
      activeSnapshot: { revision: 1 },
      campaignIndexStatus: 'ready',
      campaigns: [{ campaign_id: 'the-watch', turn_id: 'turn-1', lifecycle: 'active', sessions: [session] }],
      bridge: {
        // The reply is on its way until the test ends it.
        submit_session_input: (command) => {
          window.sent.push({ text: command.user_text, note: command.ooc_text });
          return new Promise((resolve) => {
            window.replyEnds = () => resolve({ status: 'completed' });
          });
        },
      },
    });
    wireControls();
    showSessionView();
    const messages = [{ message_id: 'told', sequence: 1, kind: 'talk', content: { text: 'The fire burns low.' } }];
    const activity = ensureSessionActivity({ sessionId: 'story', sessionRole: 'dm', campaignId: 'the-watch' });
    renderDMHistory(activity, { messages, latest_sequence: 1, whats_next: next }, []);
  }, next);
  return { page, errors, card: page.locator('.whats-next-card') };
}

const launch = () =>
  chromium.launch({
    headless: true,
    args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });

for (const width of [1366, 390]) {
  test(`with nobody left in play both ways on work, at ${width} px`, { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await launch();
    try {
      const gone = { kind: 'out_of_play', names: ['Ann <b>Reed</b>'], says: 'is lost at sea' };
      const { page, errors, card } = await story(browser, gone, width);
      assert.match(await card.innerText(), /^Ann <b>Reed<\/b> is lost at sea\. The story can still go on/);
      assert.deepEqual(await card.getByRole('button').allInnerTexts(), ['Write to the Game Master', 'Go to Home']);
      await card.getByRole('button', { name: 'Write to the Game Master' }).click();
      await page.keyboard.type('Her sister finds the letter.');
      assert.equal(await page.locator('#player-input').inputValue(), 'Her sister finds the letter.');
      assert.ok(await card.isVisible(), 'the card stays while the player writes');
      await card.getByRole('button', { name: 'Go to Home' }).click();
      await page.locator('#home-character-chat-btn').waitFor({ state: 'visible' });
      assert.ok(!(await card.isVisible()), 'the story is left');
      assert.deepEqual(await page.evaluate(() => window.sent), [], 'neither button sends anything');
      assert.deepEqual(errors, []);
    } finally {
      await browser.close();
    }
  });
}

test('Go on sends one message however often it is pressed', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors, card } = await story(browser, { kind: 'next_turn' });
    assert.match(await card.innerText(), /^The next turn waits for you\. Say something, or let it begin\./);
    // Both clicks land before the page draws anything again.
    await card.getByRole('button', { name: 'Go on' }).evaluate((button) => {
      button.click();
      button.click();
    });
    await page.waitForFunction(() => window.sent.length);
    const left = !(await card.isVisible());
    await page.evaluate(() => window.replyEnds());
    // A message waiting its turn would be sent now, as the reply ends.
    await page.waitForFunction(() => window.sent.length > 1 || !document.getElementById('send-btn').hidden);
    await page.waitForTimeout(500);
    assert.deepEqual(await page.evaluate(() => window.sent), [{ text: 'Go on.', note: null }]);
    assert.ok(left, 'the card goes with the press');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test('Go on leaves an unfinished note in its box', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors, card } = await story(browser, { kind: 'next_turn' });
    await page.locator('#ooc-note summary').click();
    await page.locator('#ooc-input').fill('Could we ta');
    await page.locator('#player-input').fill('I open my ey');
    await card.getByRole('button', { name: 'Go on' }).click();
    await page.waitForFunction(() => window.sent.length);
    assert.deepEqual(await page.evaluate(() => window.sent), [{ text: 'Go on.', note: null }]);
    assert.equal(await page.locator('#ooc-input').inputValue(), 'Could we ta');
    assert.equal(await page.locator('#player-input').inputValue(), 'I open my ey');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test('where nobody reads a message, the next turn can still begin', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors, card } = await story(browser, { kind: 'next_turn' });
    // The Lab's host: no model, so no message box, and it says that there is no Game Master.
    const without = (note) =>
      page.evaluate((note) => {
        Object.assign(window.nextQA.state.campaigns[0].sessions[0], { provider_id: null, model_id: null });
        window.nextQA.state.applicationInfo = note ? { no_game_master_note: note } : null;
        window.nextQA.refreshSessionInputAdmission();
      }, note);
    await without('');
    assert.ok(!(await card.isVisible()), 'a campaign that only lacks its model has a message box to open first');
    await without('Nobody reads a message here.');
    await card.getByRole('button', { name: 'Go on' }).click();
    await page.waitForFunction(() => window.sent.length);
    assert.deepEqual(await page.evaluate(() => window.sent), [{ text: 'Go on.', note: null }]);
    assert.ok(!(await card.isVisible()), 'the card goes with the press');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test('the card shows only while the player can write', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors, card } = await story(browser, { kind: 'next_turn' });
    assert.ok(await card.isVisible());
    const session = (status) =>
      page.evaluate((status) => {
        window.nextQA.state.campaigns[0].sessions[0].status = status;
        window.nextQA.refreshSessionInputAdmission();
      }, status);
    await session('stopped');
    assert.match(await page.locator('#player-input').getAttribute('placeholder'), /^Session stopped\./);
    assert.ok(!(await card.isVisible()), 'a stopped session offers nothing to say');
    await session('active');
    assert.ok(await card.isVisible(), 'it is back once the session goes on');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
