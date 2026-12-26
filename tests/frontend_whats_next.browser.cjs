// The card after the death of every character the player controls, on the real page with a stand-in owner:
// both its buttons are pressed. srd_lite_next_turn_waits.cjs presses the other card's, in a played fight.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile, APP_PARTS } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const PARTS = ['state', 'ensureSessionActivity', 'renderDMHistory', 'showSessionView', 'wireControls'];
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
      campaigns: [{ campaign_id: 'the-watch', display_name: 'The Watch', lifecycle: 'active', sessions: [session] }],
      bridge: {
        submit_session_input: async (command) => {
          window.sent.push(command.user_text);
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
  test(`after a death both ways on work, at ${width} px`, { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await launch();
    try {
      const gone = { kind: 'out_of_play', names: ['Ann <b>Reed</b>'] };
      const { page, errors, card } = await story(browser, gone, width);
      assert.match(await card.innerText(), /^Ann <b>Reed<\/b> has died\. The story can still go on/);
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
