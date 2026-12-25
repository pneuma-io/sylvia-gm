// A damaged campaign in the real page, over the real host and owner: found while Sylvia runs, put to
// one side with its card on Home, kept as a file that won't import, repaired by Builder on a copy, and
// played on. The version it replaced is kept, and repairing that one again changes nothing until it
// is applied.
//
// The browser session crates/sylvia-compare/browser/campaign-repair.session.json starts two ready
// campaigns, Last Cart Through and The Rift Awakening, and names the profile's folder here. Its
// stand-in model answers as Builder: a [call:...] marker in the player's message is the tool call it
// makes (crates/sylvia-compare/src/standin.rs).
const { test } = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const { DatabaseSync } = require('node:sqlite');
const { chromium } = require('playwright');
const { loadTolerant } = require('./browser_timeouts.cjs');

const origin = process.env.SYLVIA_TEST_WEBUI_ORIGIN;
const data = process.env.SYLVIA_TEST_DATA_ROOT;
const shots = process.env.SYLVIA_WEBUI_QA_OUTPUT;
const NAME = 'Last Cart Through';
const OTHER = 'The Rift Awakening';

/** Run `work` on the saved database, past Sylvia. */
const database = (work) => {
  const connection = new DatabaseSync(path.join(data, 'authority.sqlite3'), { timeout: 20000 });
  try { return work(connection); } finally { connection.close(); }
};
const saved = () => database((connection) => connection.prepare(
  'SELECT s.namespace, s.state_key, s.value_json FROM campaign_state s JOIN campaigns c USING (campaign_id) ' +
  'WHERE c.display_name = ? ORDER BY 1, 2').all(NAME));
const revision = () => database((connection) =>
  connection.prepare('SELECT revision FROM campaigns WHERE display_name = ?').get(NAME).revision);

test('a damaged campaign is put to one side, repaired on a copy and played on', { timeout: 900000 }, async () => {
  fs.mkdirSync(shots, { recursive: true });
  const kept = path.join(shots, 'kept.sylvia-gm-campaign');
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const context = await browser.newContext({ viewport: { width: 1400, height: 1000 }, acceptDownloads: true });
    await context.addInitScript(() =>
      localStorage.setItem('sylvia-gm-home-tutorial-v1', JSON.stringify({ status: 'completed', step: 0 })));
    const errors = [];
    let page;
    const load = async () => {
      if (page) await page.close();
      page = await context.newPage();
      loadTolerant(page);
      page.on('pageerror', (error) => errors.push(error.message));
      await page.goto(`${origin}/app.html`);
      await page.locator('#connecting-overlay').waitFor({ state: 'hidden' });
      await page.locator('.campaign-shelf-item').first().waitFor();
    };
    const shot = (name) => page.screenshot({ path: path.join(shots, `${name}.png`) });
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
    const card = () => page.locator('#home-damaged .damaged-campaign', { hasText: NAME });
    const press = (scope, name) => scope.getByRole('button', { name, exact: true }).click();
    const answer = (value) => page.locator(`.ask-dialog button[value="${value}"]`).click();
    const review = () => page.locator('#repair-review');
    // The dialog that chooses the model is the player's word to start: nothing is sent before it.
    const startBuilder = async () => {
      await page.locator('#chat-start-confirm', { hasText: 'Start repair' }).click();
      await review().getByText('Builder is working on a copy').waitFor({ timeout: 120000 });
      await builderDone();
    };
    const builderDone = () =>
      page.waitForFunction(() => document.getElementById('stop-btn').hidden &&
        !document.getElementById('player-input').disabled, null, { timeout: 180000 });
    /** Builder mends the copy: one edit, then the proposal. */
    const mend = async (from, to) => {
      const chats = fs.readdirSync(path.join(data, 'builder-chats'))
        .map((name) => path.join(data, 'builder-chats', name, 'authority', 'campaign_state.jsonl'))
        .filter((file) => fs.existsSync(file) && fs.readFileSync(file, 'utf8').includes(from));
      assert.equal(chats.length, 1, 'one copy holds the damage');
      const version = crypto.createHash('sha256').update(fs.readFileSync(chats[0])).digest('hex');
      const edit = { path: 'authority/campaign_state.jsonl', old_text: from, new_text: to, expected_version: version };
      const summary = { summary: 'The saved state could not be read; it is as it was before.' };
      await page.locator('#player-input').fill(
        `Mend it [call:edit_file ${JSON.stringify(edit)}] [call:propose_campaign_repair ${JSON.stringify(summary)}]`);
      await page.locator('#send-btn').click();
      await review().getByRole('button', { name: 'Repair campaign' }).waitFor({ timeout: 180000 });
      await builderDone();
    };

    await load();
    await plays(NAME);
    await home();
    const healthy = saved();
    const at = revision();
    const row = healthy.find((entry) => entry.value_json.length > 2);
    assert.ok(row, 'the campaign has saved state');
    const damage = `"value_json":"{"`;
    database((connection) => connection.prepare(
      'UPDATE campaign_state SET value_json = ? WHERE namespace = ? AND state_key = ? AND campaign_id = ' +
      '(SELECT campaign_id FROM campaigns WHERE display_name = ?)').run('{', row.namespace, row.state_key, NAME));

    // Met when it is opened: the card, one line for the pause, and the other campaign plays on.
    await shelf(NAME).click();
    await page.locator('#home-damaged-status', { hasText: `“${NAME}” is damaged and was put to one side` })
      .waitFor({ state: 'attached', timeout: 120000 });
    await home();
    await card().getByText("This campaign's saved data is damaged, so it can't be opened.").waitFor();
    await shot('damaged-on-home');
    assert.equal(await shelf(NAME).count(), 0);
    await plays(OTHER);
    await load();
    await card().waitFor();

    // Kept as a file. It can't be imported, and Builder is offered for it.
    const download = page.waitForEvent('download');
    await press(card(), 'Save a copy for safekeeping…');
    await (await download).saveAs(kept);
    await page.locator('#rail-settings-btn').click();
    await page.locator('#settings-tab-campaign-data').click();
    const chooser = page.waitForEvent('filechooser');
    await page.locator('#recover-campaign-btn').click();
    await (await chooser).setFiles(kept);
    await page.locator('#repair-campaign-file').waitFor({ timeout: 120000 });
    await shot('file-offer');
    await home();

    // Cancelled: the campaign is exactly as damaged as before, and no copy is left.
    const damaged = saved();
    await press(card(), 'Fix with Builder');
    await page.locator('#chat-start-cancel').click();
    assert.equal(fs.existsSync(path.join(data, 'campaign-repairs')), false, 'nothing starts before the player says so');
    await press(card(), 'Fix with Builder');
    await startBuilder();
    await press(review(), 'Cancel repair');
    await answer('confirm');
    await card().getByRole('button', { name: 'Fix with Builder' }).waitFor();
    assert.deepEqual(saved(), damaged);

    // The page closed half-way: Home still has the repair, and its chat goes on.
    await press(card(), 'Fix with Builder');
    await startBuilder();
    await load();
    await press(card(), 'Open repair chat');
    await review().getByText('Builder is working on a copy').waitFor();
    await mend(damage, `"value_json":${JSON.stringify(row.value_json)}`);
    await shot('repair-review');
    assert.deepEqual(saved(), damaged, 'proposing changes nothing');
    await press(review(), 'Repair campaign');
    await page.locator('#session-title', { hasText: NAME }).waitFor({ timeout: 180000 });
    await page.waitForFunction(() => !document.getElementById('player-input').disabled);
    assert.deepEqual(saved(), healthy);
    assert.equal(revision(), at + 1);
    await shot('repaired');

    // The version it replaced is damaged, so it is offered as a new repair and never put back.
    await page.locator('#session-menu summary').click();
    await page.locator('#repair-backups-btn').click();
    const backup = page.locator('.repair-backup');
    await backup.getByText('damaged when it was saved').waitFor({ timeout: 120000 });
    assert.equal(await backup.count(), 1);
    assert.equal(await backup.getByRole('button', { name: 'Restore' }).count(), 0);
    await shot('repair-backups');
    await press(backup, 'Repair this version again');
    await startBuilder();
    assert.deepEqual(saved(), healthy, 'the campaign is as it was');
    await load();
    await press(card(), 'Cancel repair');
    await answer('confirm');
    await card().waitFor({ state: 'detached' });
    await plays(NAME);
    assert.deepEqual(saved(), healthy);
    assert.equal(revision(), at + 1);

    // Repaired again after all, which keeps the campaign it replaces; that one opens, so it can be put back.
    await page.locator('#session-menu summary').click();
    await page.locator('#repair-backups-btn').click();
    await press(backup, 'Repair this version again');
    await startBuilder();
    await mend(damage, `"value_json":${JSON.stringify(row.value_json)}`);
    await press(review(), 'Repair campaign');
    await page.locator('#session-title', { hasText: NAME }).waitFor({ timeout: 180000 });
    await page.locator('#session-menu summary').click();
    await page.locator('#repair-backups-btn').click();
    const ready = backup.filter({ has: page.getByRole('button', { name: 'Restore' }) });
    await ready.waitFor({ timeout: 120000 });
    assert.equal(await backup.count(), 2);
    await press(ready, 'Restore');
    await answer('confirm');
    await page.locator('#session-status-text', { hasText: 'Restored the version of' }).waitFor({ timeout: 180000 });
    assert.deepEqual(saved(), healthy);
    await plays(OTHER);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});
