// The Trash in the real page, over the real host and owner: a campaign moved to the Trash is found
// again on Home with another campaign open and after a reload, comes back from there, and is deleted
// from there; recovering its exported file says where it is.
//
// The browser session crates/sylvia-compare/browser/campaign-trash.session.json starts two ready
// campaigns, Last Cart Through and The Rift Awakening, and names the profile's folder here.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant } = require('./browser_timeouts.cjs');

const origin = process.env.SYLVIA_TEST_WEBUI_ORIGIN;
const data = process.env.SYLVIA_TEST_DATA_ROOT;
const shots = process.env.SYLVIA_WEBUI_QA_OUTPUT;
const NAME = 'Last Cart Through';
const OTHER = 'The Rift Awakening';

test('a campaign in the Trash is listed, restored, deleted and recovered', { timeout: 600000 }, async () => {
  const exported = path.join(shots, 'exported.sylvia-gm-campaign');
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
    const load = async () => {
      await page.goto(`${origin}/app.html`);
      await page.locator('#connecting-overlay').waitFor({ state: 'hidden' });
      await page.locator('.campaign-shelf-item').first().waitFor();
    };
    const shelf = (name) => page.locator('.campaign-shelf-item', { hasText: name });
    const open = async (name) => {
      await shelf(name).click();
      await page.locator('#session-title', { hasText: name }).waitFor();
    };
    const campaignData = async () => {
      await page.locator('#rail-settings-btn').click();
      await page.locator('#settings-tab-campaign-data').click();
    };
    const home = async () => {
      if (await page.locator('#settings-overlay').isVisible()) await page.locator('#close-settings-btn').click();
      if (!await page.locator('#home-view').isVisible()) await page.locator('#home-btn').click();
      await page.locator('#home-view').waitFor();
    };
    const trash = async () => {
      if (!await page.locator('#trash-items').evaluate((node) => node.open))
        await page.locator('#trash-items summary').click();
      return page.locator('#trash-items-list .archived-item', { hasText: NAME });
    };
    const moveToTrash = async () => {
      await open(NAME);
      await campaignData();
      await page.locator('#trash-campaign-btn').click();
      await page.locator('#campaign-management-status', { hasText: 'moved to Trash' }).waitFor();
    };
    const recover = async () => {
      const chooser = page.waitForEvent('filechooser');
      await page.locator('#recover-campaign-btn').click();
      await (await chooser).setFiles(exported);
    };

    await load();
    assert.equal(await page.locator('#trash-items-count').innerText(), '(0)');
    await open(NAME);
    await campaignData();
    const download = page.waitForEvent('download');
    await page.locator('#export-campaign-btn').click();
    await (await download).saveAs(exported);
    await page.locator('#campaign-data-status', { hasText: 'Exported' }).waitFor();
    await page.locator('#close-settings-btn').click();
    await home();
    await moveToTrash();
    // The page says it in the player's words, and says where the campaign went.
    const context = await page.locator('#settings-campaign-context').innerText();
    assert.match(context, /in the Trash/);
    assert.doesNotMatch(await page.locator('#settings-panel-campaign-data').innerText(), /tombstone/i);
    assert.match(await page.locator('#campaign-management-status').innerText(), /under Trash on Home/);

    // With another campaign open, nothing about the first is left standing, and Home still has it.
    await home();
    assert.equal(await shelf(NAME).count(), 0);
    await open(OTHER);
    await campaignData();
    assert.equal(await page.locator('#campaign-management-status').innerText(), '');
    assert.equal(await page.locator('#campaign-data-status').innerText(), '', 'nor its export');
    await home();
    assert.equal(await page.locator('#trash-items-count').innerText(), '(1)');
    await load();
    assert.equal(await page.locator('#trash-items-count').innerText(), '(1)', 'after a reload too');
    await (await trash()).waitFor();
    await page.screenshot({ path: path.join(shots, 'trash.png') });

    // Its exported file says where the campaign is; while the file is read, the page says so.
    await campaignData();
    let release = () => {};
    const held = new Promise((resolve) => { release = () => resolve(undefined); });
    await page.route('**/api/upload/recovery', async (route) => { await held; await route.continue(); });
    await recover();
    await page.locator('#campaign-data-status', { hasText: 'Reading exported.sylvia-gm-campaign' }).waitFor();
    release();
    const refused = page.locator('#campaign-data-status', { hasText: `“${NAME}” is in the Trash` });
    await refused.waitFor();
    assert.match(await refused.innerText(), /Restore it from the Trash on Home/);
    await page.screenshot({ path: path.join(shots, 'recover-refused.png') });

    // Restored from the list, it opens and plays on.
    await home();
    await (await trash()).getByRole('button', { name: `Restore ${NAME}` }).click();
    await shelf(NAME).waitFor();
    assert.match(await page.locator('#archive-action-status').innerText(), /restored/);
    await open(NAME);
    await page.waitForFunction(() => !document.getElementById('player-input').disabled);
    await home();

    // Deleted from the list; Cancel keeps it. This barely played campaign takes under 1 MB, which stays
    // in the file for later: purge_recovered_campaign.rs checks that a long one makes the file smaller.
    await moveToTrash();
    await home();
    const remove = async (word) => {
      await (await trash()).getByRole('button', { name: `Delete ${NAME} permanently` }).click();
      const dialog = page.locator('.ask-dialog');
      if (word) await dialog.locator('input').fill(word);
      await dialog.locator(`button[value="${word ? 'confirm' : 'cancel'}"]`).click();
    };
    const database = path.join(data, 'authority.sqlite3');
    const size = () => fs.statSync(database).size + (fs.existsSync(`${database}-wal`) ? fs.statSync(`${database}-wal`).size : 0);
    await remove('');
    assert.equal(await page.locator('#trash-items-count').innerText(), '(1)');
    const before = size();
    await remove('DELETE');
    await page.locator('#archive-action-status', { hasText: 'permanently deleted' }).waitFor();
    assert.equal(await page.locator('#trash-items-count').innerText(), '(0)');
    const after = size();
    console.log(`the profile went from ${before} to ${after} bytes`);
    assert.ok(after <= before, `deleting never makes the profile larger: ${before} to ${after} bytes`);

    // The exported file now recovers, and the other campaign was never touched.
    await campaignData();
    await recover();
    await page.locator('#campaign-data-status', { hasText: 'Recovered' }).waitFor({ timeout: 120000 });
    await home();
    await shelf(NAME).waitFor();
    await open(OTHER);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});
