// A damaged campaign in the real page, over the real host and owner: one campaign's saved data is
// damaged while Sylvia is closed. Sylvia starts all the same, Home has the campaign's card, the other
// campaign plays, a copy of the damaged one is kept as a file, and it is deleted.
//
// The browser session crates/sylvia-compare/browser/damaged-campaign.session.json starts two ready
// campaigns, Last Cart Through and The Rift Awakening, names the profile's folder here and starts
// Sylvia again between the parts.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');
const { chromium } = require('playwright');
const { loadTolerant } = require('./browser_timeouts.cjs');

const origin = process.env.SYLVIA_TEST_WEBUI_ORIGIN;
const data = process.env.SYLVIA_TEST_DATA_ROOT;
const shots = process.env.SYLVIA_WEBUI_QA_OUTPUT;
const NAME = 'Last Cart Through';
const DAMAGE = "This campaign's saved data is damaged, so it can't be opened. Your other campaigns are fine.";

/** Run `work` on the saved database, past Sylvia. */
const database = (work) => {
  const connection = new DatabaseSync(path.join(data, 'authority.sqlite3'), { timeout: 20000 });
  try { return work(connection); } finally { connection.close(); }
};
/** The other saved campaign, which nothing happens to. */
const OTHER = database((connection) =>
  connection.prepare('SELECT display_name FROM campaigns WHERE display_name <> ?').get(NAME)).display_name;
const saved = () => database((connection) => connection.prepare(
  'SELECT s.namespace, s.state_key, s.value_json FROM campaign_state s JOIN campaigns c USING (campaign_id) ' +
  'WHERE c.display_name = ? ORDER BY 1, 2').all(NAME));

/** The real page on Home, and what each part does there. */
async function open(run) {
  fs.mkdirSync(shots, { recursive: true });
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const page = await browser.newPage({ viewport: { width: 1400, height: 1000 }, acceptDownloads: true });
    loadTolerant(page);
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.addInitScript(() =>
      localStorage.setItem('sylvia-gm-home-tutorial-v1', JSON.stringify({ status: 'completed', step: 0 })));
    const shelf = (name) => page.locator('.campaign-shelf-item', { hasText: name });
    const home = async () => {
      if (await page.locator('#settings-overlay').isVisible()) await page.locator('#close-settings-btn').click();
      if (!await page.locator('#home-view').isVisible()) await page.locator('#home-btn').click();
      await page.locator('#home-view').waitFor();
    };
    const plays = async (name) => {
      await home();
      await shelf(name).click();
      await page.locator('#session-title', { hasText: name }).waitFor();
      await page.waitForFunction(() => !document.getElementById('player-input').disabled);
    };
    await page.goto(`${origin}/app.html`);
    await page.locator('#connecting-overlay').waitFor({ state: 'hidden' });
    await shelf(OTHER).waitFor();
    await run({ page, shelf, home, plays, card: page.locator('#home-damaged .damaged-campaign', { hasText: NAME }) });
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
}

const PARTS = {
  healthy: () => open(async ({ page, plays }) => {
    await plays(NAME);
    await plays(OTHER);
    assert.equal(await page.locator('#home-damaged').isVisible(), false);
  }),

  damage: async () => {
    // Sylvia is stopping: wait until nothing answers, so that it is closed when its data is damaged.
    for (let tries = 0; tries < 300; tries += 1) {
      if (!await fetch(`${origin}/app.html`).then(() => true, () => false)) break;
      await new Promise((resolve) => setTimeout(resolve, 200));
    }
    const row = saved().find((entry) => entry.value_json.length > 2);
    assert.ok(row, 'the campaign has saved state');
    const { changes } = database((connection) => connection.prepare(
      'UPDATE campaign_state SET value_json = ? WHERE namespace = ? AND state_key = ? AND campaign_id = ' +
      '(SELECT campaign_id FROM campaigns WHERE display_name = ?)').run('{', row.namespace, row.state_key, NAME));
    assert.equal(changes, 1);
  },

  damaged: () => open(async ({ page, shelf, home, plays, card }) => {
    const damaged = saved();
    assert.ok(damaged.some((entry) => entry.value_json === '{'), 'the damage is still there');
    await card.getByText(DAMAGE).waitFor();
    await page.screenshot({ path: path.join(shots, 'damaged-on-home.png') });
    assert.equal(await shelf(NAME).count(), 0);
    await plays(OTHER);
    await home();

    // Kept as a file, which can't be imported; nothing the campaign holds has changed.
    const kept = path.join(shots, 'kept.sylvia-gm-campaign');
    const download = page.waitForEvent('download');
    await card.getByRole('button', { name: 'Save a copy for safekeeping…' }).click();
    await (await download).saveAs(kept);
    await card.getByRole('status').filter({ hasText: 'can’t be imported' }).waitFor();
    assert.ok(fs.statSync(kept).size > 0);
    assert.deepEqual(saved(), damaged);

    await card.getByRole('button', { name: 'Delete permanently…' }).click();
    await page.locator('.ask-dialog input').fill('DELETE');
    await page.locator('.ask-dialog button[value="confirm"]').click();
    await page.locator('#home-damaged-status', { hasText: `“${NAME}” permanently deleted.` }).waitFor({ timeout: 120000 });
    assert.equal(await card.count(), 0);
    assert.deepEqual(saved(), []);

    // With the campaign gone, only its damage stands between the copy and an import.
    await page.locator('#rail-settings-btn').click();
    await page.locator('#settings-tab-campaign-data').click();
    const chooser = page.waitForEvent('filechooser');
    await page.locator('#recover-campaign-btn').click();
    await (await chooser).setFiles(kept);
    await page.locator('#campaign-data-status', { hasText: 'Recovery failed' }).waitFor({ timeout: 120000 });
    assert.deepEqual(saved(), []);
    await plays(OTHER);
  }),

  deleted: () => open(async ({ page, shelf, plays }) => {
    assert.equal(await page.locator('#home-damaged').isVisible(), false);
    assert.equal(await shelf(NAME).count(), 0);
    await plays(OTHER);
  }),
};

test(`a damaged campaign: ${process.env.SYLVIA_TEST_PART}`, { timeout: 600000 }, () =>
  PARTS[process.env.SYLVIA_TEST_PART]());
