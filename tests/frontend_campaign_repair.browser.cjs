// A damaged campaign, its repair and the versions repairs kept, in the shipped shell over a synthetic bridge.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');

const DAMAGE = "This campaign's saved data is damaged, so it can't be opened. Your other campaigns are fine.";
const NOTE = "This version was damaged when it was saved, so it can't be played as it is. Builder can try repairing " +
  'it again. Your campaign stays as it is until you apply the repair.';

const campaign = (id, name, ordinal, extra = {}) => ({ campaign_id: id, display_name: name, revision: 12,
  session_activity_ordinal: ordinal, ruleset_id: 'rules', ruleset_label: 'Rules', campaign_setting_id: 'setting',
  campaign_setting_label: 'Setting', availability: 'ready', lifecycle: 'active',
  sessions: [{ session_id: `${id}-gm`, role: 'dm', status: 'active', provider_id: 'synthetic', model_id: 'model' }],
  ...extra });
// As the owner lists a damaged campaign: its name, and nothing read from the rest.
const damaged = (id, name, extra = {}) => campaign(id, name, 0, { availability: 'damaged', damage: DAMAGE, revision: 0,
  damaged_packages: false, sessions: [], ruleset_label: '', campaign_setting_label: '', ruleset_id: null, ...extra });

async function open(list, run, { proposal = null, backups = [], viewport = { width: 1400, height: 900 } } = {}) {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const page = await browser.newPage({ viewport });
    loadTolerant(page);
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.route('https://sylvia-repair.test/**', async (route) => {
      const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
      const file = path.join(frontend, name);
      if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
      const body = frontendFile(name, { init: false, expose: { repairTest: ['state', 'wireControls',
        'initSidebarResize', 'showHome', 'openCampaign', 'refreshCampaignIndex'] } });
      const types = { js: 'text/javascript', css: 'text/css', png: 'image/png', html: 'text/html' };
      await route.fulfill({ body, contentType: types[name.split('.').pop()] || 'application/octet-stream' });
    });
    await page.goto('https://sylvia-repair.test/app.html');
    await page.evaluate(({ list, proposal, backups }) => {
      const { state, ...api } = window.repairTest;
      localStorage.setItem('sylvia-gm-home-tutorial-v1', JSON.stringify({ status: 'completed', step: 0 }));
      document.getElementById('connecting-overlay').classList.add('hidden');
      document.getElementById('session-frame').style.display = 'flex';
      const fake = { list, proposal, backups, chats: [], calls: [], fail: {} };
      window.fake = fake;
      const entry = (id) => fake.list.find((item) => item.campaign_id === id);
      const command = (name, value = () => null) => async (...args) => {
        fake.calls.push([name, ...args]);
        if (fake.fail[name]) throw new Error(fake.fail[name]);
        return value(...args);
      };
      const start = (session_id) => {
        const chat = { display_name: 'Repair', session: { session_id, role: 'builder', status: 'active',
          provider_id: 'synthetic', model_id: 'model' } };
        fake.chats.push(chat);
        return chat;
      };
      Object.assign(state, {
        campaigns: structuredClone(list), campaignIndexStatus: 'ready',
        modelChoices: [{ provider_id: 'synthetic', provider_name: 'Synthetic', model_id: 'model', model_name: 'Model',
          supported_reasoning_efforts: [], reasoning_mode_defaults: {} }],
        bridge: {
          campaign_index: async () => structuredClone(fake.list),
          builder_chat_index: async () => structuredClone(fake.chats),
          snapshot: async (id) => ({ campaign_id: id, revision: 12, lifecycle: 'active',
            display_name: entry(id)?.display_name }),
          session_context: async () => ({ messages: [] }),
          submit_session_input: command('submit_session_input', () => ({ status: 'completed' })),
          start_campaign_repair: command('start_campaign_repair', (request) => {
            entry(request.campaign_id).repair = { session_id: 'repair-chat', state: 'open', proposed: false };
            return { ...start('repair-chat'), already_open: false };
          }),
          campaign_repair_review: async (id) => {
            const repaired = fake.list.find((item) => item.repair?.session_id === id);
            if (!repaired && id !== 'file-chat') return null;
            return { campaign_id: repaired?.campaign_id || null, open: true, state: 'open', proposal: fake.proposal };
          },
          cancel_campaign_repair: command('cancel_campaign_repair', (id) => {
            delete entry(id).repair;
            fake.chats = [];
            return { already_applied: false };
          }),
          apply_campaign_repair: command('apply_campaign_repair', (id) => {
            fake.list = fake.list.map((item) => item.campaign_id === id
              ? { ...fake.repaired, repair_backups: true } : item);
            fake.chats = [];
            return { campaign_id: id };
          }),
          campaign_file_repair_offer: command('campaign_file_repair_offer', (id) => ({ recovery_id: id,
            file_name: 'old.sylvia-gm-campaign', message: 'damaged' })),
          recover_campaign_file: command('recover_campaign_file', () => {
            throw new Error('portable_export_invalid_archive: The file is damaged');
          }),
          start_campaign_file_repair: command('start_campaign_file_repair', () => start('file-chat')),
          list_repair_backups: command('list_repair_backups', () => ({ backups: structuredClone(fake.backups) })),
          restore_repair_backup: command('restore_repair_backup', () => ({})),
          delete_repair_backup: command('delete_repair_backup', (_id, backup) => {
            fake.backups = fake.backups.filter((item) => item.backup_id !== backup);
          }),
          export_campaign_file: command('export_campaign_file', () => ({ status: 'exported', file_name: 'kept.file' })),
          install_package_file: command('install_package_file', () => {
            if (fake.rightPackage) fake.list = fake.list.map((item) => item.damaged_packages ? fake.repaired : item);
            return { status: 'installed' };
          }),
          purge_campaign: command('purge_campaign', (_operation, id) => {
            fake.list = fake.list.filter((item) => item.campaign_id !== id);
          }),
        },
      });
      api.wireControls(); api.initSidebarResize(); api.showHome();
    }, { list, proposal, backups });
    await run(page);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
}

const called = (page, name) => page.evaluate((wanted) => window.fake.calls.filter(([entry]) => entry === wanted), name);
const card = (page, name) => page.locator('#home-damaged .damaged-campaign', { hasText: name });
const press = (scope, name) => scope.getByRole('button', { name, exact: true }).click();
const answer = (page, value) => page.locator(`.ask-dialog button[value="${value}"]`).click();
const picture = async (page, name) => {
  const folder = process.env.SYLVIA_REPAIR_SCREENSHOTS;
  if (folder) await page.screenshot({ path: path.join(folder, `${name}.png`) });
};

test('a damaged campaign has its card on Home, can be kept as a file and deleted', { timeout: TEST_TIMEOUT_MS }, async () => {
  await open([campaign('road', 'The Lantern Road', 5), damaged('mill', 'The Drowned Mill')], async (page) => {
    const mill = card(page, 'The Drowned Mill');
    assert.match(await mill.innerText(), /saved data is damaged, so it can't be opened\. Your other campaigns are fine/);
    assert.doesNotMatch(await page.locator('#home-view').innerText(), /set aside|tombstone/i);
    await picture(page, 'home-damaged');
    // It is nowhere among the campaigns that open.
    assert.equal(await page.locator('#home-campaign-count').innerText(), '1 ongoing campaign');
    assert.match(await page.locator('#home-recent').innerText(), /The Lantern Road/);
    assert.equal(await page.locator('.campaign-shelf-item').count(), 1);
    // Whatever else opens it leads to the card.
    await page.evaluate(() => window.repairTest.openCampaign('mill'));
    assert.equal(await page.evaluate(() => document.activeElement.dataset.repairCampaign), 'mill');
    assert.equal(await page.locator('#home-view').isVisible(), true);

    await press(mill, 'Save a copy for safekeeping…');
    await mill.getByRole('status').filter({ hasText: 'can’t be imported until it is repaired' }).waitFor();
    assert.equal((await called(page, 'export_campaign_file'))[0][3], 'mill');

    await press(mill, 'Delete permanently…');
    await answer(page, 'cancel');
    assert.equal(await mill.count(), 1);
    await page.evaluate(() => { window.fake.fail.purge_campaign = 'command_rejected: another campaign uses it'; });
    const remove = async () => {
      await press(mill, 'Delete permanently…');
      assert.match(await page.locator('.ask-dialog').innerText(), /“The Drowned Mill”[\s\S]*cannot be undone/);
      await page.locator('.ask-dialog input').fill('DELETE');
      await answer(page, 'confirm');
    };
    await remove();
    await mill.getByRole('status').filter({ hasText: 'still here: another campaign uses it' }).waitFor();
    await page.evaluate(() => { window.fake.fail = {}; });
    await remove();
    await page.locator('#home-damaged-status', { hasText: '“The Drowned Mill” permanently deleted.' }).waitFor();
    assert.equal(await mill.count(), 0);
    assert.deepEqual((await called(page, 'purge_campaign'))[1].slice(2), ['mill', 0, 'permanently purge mill']);
    assert.equal((await called(page, 'submit_session_input')).length, 0, 'nothing goes to a model');
  });
});

test('importing the damaged package again puts its campaign right', { timeout: TEST_TIMEOUT_MS }, async () => {
  await open([damaged('mill', 'The Drowned Mill', { damaged_packages: true })], async (page) => {
    const mill = card(page, 'The Drowned Mill');
    await press(mill, 'Import package…');
    await mill.getByRole('status').filter({ hasText: 'isn’t the one this campaign needs' }).waitFor();
    await page.evaluate((repaired) => Object.assign(window.fake, { rightPackage: true, repaired }),
      campaign('mill', 'The Drowned Mill', 1));
    await press(mill, 'Import package…');
    await page.locator('#home-damaged-status', { hasText: '“The Drowned Mill” can be opened again.' }).waitFor();
    await page.locator('.campaign-shelf-item', { hasText: 'The Drowned Mill' }).waitFor();
  });
});

const PROPOSAL = { summary: 'The hit points were text; they are a number again.',
  changes: [{ what: 'Mira', details: ['hit points: “<b>twelve</b>” → 12'] }],
  notes: ['2 saved records were rewritten in the standard form; their contents are the same.'] };

test('Fix with Builder starts one repair, shows what changes and applies it only when asked', { timeout: TEST_TIMEOUT_MS }, async () => {
  await open([campaign('road', 'The Lantern Road', 5), damaged('mill', 'The Drowned Mill')], async (page) => {
    await page.evaluate((repaired) => { window.fake.repaired = repaired; }, campaign('mill', 'The Drowned Mill', 1));
    await page.evaluate(() => { window.fake.fail.start_campaign_repair = 'command_rejected: The disk is full'; });
    const mill = card(page, 'The Drowned Mill');
    await press(mill, 'Fix with Builder');
    await mill.getByRole('status').filter({ hasText: 'Your campaign is unchanged: The disk is full' }).waitFor();
    await page.evaluate(() => { window.fake.fail = {}; });
    await press(mill, 'Fix with Builder');
    const review = page.locator('#repair-review');
    await review.getByText('Builder is working on a copy').waitFor();
    const [, request] = (await called(page, 'start_campaign_repair'))[1];
    assert.equal(request.campaign_id, 'mill');
    assert.deepEqual(request.entry, { kind: 'open_failed' });
    assert.equal((await called(page, 'submit_session_input')).length, 1, 'Builder starts by itself, once');

    // Home says so, and leads back to the chat without starting it again.
    await page.locator('#home-btn').click();
    assert.match(await mill.innerText(), /Builder is repairing this campaign on a copy/);
    assert.equal(await mill.getByRole('button', { name: 'Delete permanently…' }).count(), 0);
    await page.evaluate((proposal) => { window.fake.proposal = proposal; }, PROPOSAL);
    await press(mill, 'Open repair chat');
    await review.getByRole('button', { name: 'Repair campaign' }).waitFor();
    assert.equal((await called(page, 'submit_session_input')).length, 1);
    const text = await review.innerText();
    assert.match(text, /Repaired version of “The Drowned Mill”/);
    assert.match(text, /they are a number again/);
    assert.match(text, /Mira hit points: “<b>twelve<\/b>” → 12/);
    assert.match(text, /rewritten in the standard form/);
    await picture(page, 'repair-review');

    await press(review, 'Not yet');
    assert.equal(await review.getByRole('button', { name: 'Repair campaign' }).count(), 0);
    assert.equal((await called(page, 'apply_campaign_repair')).length, 0);
    await press(review, 'Show the repaired version');
    await page.evaluate(() => { window.fake.fail.apply_campaign_repair = 'command_rejected: The copy changed'; });
    await press(review, 'Repair campaign');
    await review.getByRole('status').filter({ hasText: 'was not applied: The copy changed' }).waitFor();
    await page.evaluate(() => { window.fake.fail = {}; });
    await press(review, 'Repair campaign');
    await page.locator('#session-title', { hasText: 'The Drowned Mill' }).waitFor();
    await page.locator('#session-status-text', { hasText: 'Repaired with Builder' }).waitFor();
    assert.equal(await review.isVisible(), false);
    assert.equal(await page.locator('#session-damaged').isVisible(), false);
  });
});

test('cancelling a repair asks first and brings the card back', { timeout: TEST_TIMEOUT_MS }, async () => {
  const repair = { session_id: null, state: null, proposed: false };
  await open([damaged('mill', 'The Drowned Mill', { repair })], async (page) => {
    // Its record can't be read, so there is no chat to open; cancelling still ends it.
    const mill = card(page, 'The Drowned Mill');
    assert.equal(await mill.getByRole('button', { name: 'Open repair chat' }).count(), 0);
    await press(mill, 'Cancel repair');
    await answer(page, 'cancel');
    assert.equal((await called(page, 'cancel_campaign_repair')).length, 0);
    await press(mill, 'Cancel repair');
    await answer(page, 'confirm');
    await mill.getByRole('button', { name: 'Fix with Builder' }).waitFor();
  });
});

test('damage found while playing keeps the story, names the campaign and closes the message box', { timeout: TEST_TIMEOUT_MS }, async () => {
  await open([campaign('road', 'The Lantern Road', 5), campaign('mill', 'The Drowned Mill', 9)], async (page) => {
    const found = (id, name) => page.evaluate(([id, entry]) => {
      window.fake.list = window.fake.list.map((item) => (item.campaign_id === id ? entry : item));
      window.dispatchEvent(new CustomEvent('campaigns-set-aside'));
    }, [id, damaged(id, name)]);
    await page.evaluate(() => window.repairTest.openCampaign('mill', 'mill-gm'));
    await page.evaluate(() => {
      document.getElementById('chronology').innerHTML = '<div id="told">The door opens.</div>';
    });
    await found('road', 'The Lantern Road');
    const line = page.locator('#session-status-text');
    await line.filter({ hasText: 'Sylvia paused to check your saved campaigns. “The Lantern Road” is damaged' }).waitFor();
    assert.equal(await page.locator('#session-damaged').isVisible(), false);

    await found('mill', 'The Drowned Mill');
    const here = page.locator('#session-damaged .damaged-campaign', { hasText: 'The Drowned Mill' });
    await here.waitFor();
    assert.match(await line.innerText(), /“The Drowned Mill” is damaged and was put to one side/);
    assert.equal(await page.locator('#told').innerText(), 'The door opens.');
    await page.evaluate(() => window.repairTest.openCampaign('mill', 'mill-gm'));
    assert.equal(await page.locator('#told').count(), 1);
    assert.equal(await page.locator('#player-input').isDisabled(), true);
    assert.match(await page.locator('#player-input').getAttribute('placeholder'), /until it is repaired/);
    await picture(page, 'damaged-while-playing');
    await page.locator('#home-btn').click();
    assert.equal(await page.locator('#home-damaged .damaged-campaign').count(), 2);
  });
});

const BACKUPS = [
  { backup_id: 'late', made_at: '2026-12-20T04:00:00Z', byte_count: 3 * 1024 * 1024, state: 'ready', note: null,
    replaced_by: { kind: 'restore', restored_made_at: '2026-12-18T04:00:00Z' } },
  { backup_id: 'early', made_at: '2026-12-18T04:00:00Z', byte_count: 2048, state: 'damaged', note: NOTE,
    replaced_by: { kind: 'repair', summary: 'The hit points were text' } },
];

test('Repair backups offers Restore only for a version that opens', { timeout: TEST_TIMEOUT_MS }, async () => {
  await open([campaign('mill', 'The Drowned Mill', 9, { repair_backups: true })], async (page) => {
    const show = async () => {
      await page.evaluate(() => window.repairTest.openCampaign('mill', 'mill-gm'));
      await page.locator('#session-menu summary').click();
      await page.locator('#repair-backups-btn').click();
      await page.locator('.repair-backup').first().waitFor();
    };
    const dialog = page.locator('.repair-backups-dialog');
    const [late, early] = [dialog.locator('[data-backup="late"]'), dialog.locator('[data-backup="early"]')];
    await show();
    await picture(page, 'repair-backups');
    assert.match(await late.innerText(), /Before you went back to the version of [\s\S]*3\.0 MB/);
    assert.match(await early.innerText(), /Before the repair: The hit points were text[\s\S]*2 KB[\s\S]*damaged when it was saved/);
    assert.equal(await early.getByRole('button', { name: 'Restore' }).count(), 0);
    assert.equal(await late.getByRole('button', { name: 'Repair this version again' }).count(), 0);
    assert.doesNotMatch(await dialog.innerText(), /late|early/);

    // One that no longer passes at the press ends in the plain sentence, and the list is read again.
    await page.evaluate((note) => { window.fake.fail.restore_repair_backup = `campaign_backup_damaged: ${note}`; }, NOTE);
    await press(late, 'Restore');
    await answer(page, 'confirm');
    await dialog.getByRole('status').filter({ hasText: 'can\'t be played as it is' }).waitFor();
    assert.equal((await called(page, 'list_repair_backups')).length, 2);
    await page.evaluate(() => { window.fake.fail = {}; });
    await press(late, 'Restore');
    await answer(page, 'confirm');
    await page.locator('#session-status-text', { hasText: 'Restored the version of' }).waitFor();
    assert.equal(await dialog.count(), 0);

    await show();
    await press(early, 'Delete…');
    assert.match(await page.locator('.ask-dialog').innerText(), /cannot be undone/);
    await answer(page, 'cancel');
    assert.equal((await called(page, 'delete_repair_backup')).length, 0);
    await press(late, 'Delete…');
    await answer(page, 'confirm');
    await dialog.getByRole('status').filter({ hasText: 'Version deleted.' }).waitFor();
    assert.equal(await late.count(), 0);
    await press(early, 'Repair this version again');
    await page.locator('#repair-review').getByText('Builder is working on a copy').waitFor();
    assert.deepEqual((await called(page, 'start_campaign_repair'))[0][1].entry, { kind: 'backup', backup_id: 'early' });
  }, { backups: BACKUPS });
});

test('a campaign that opens and a file that won’t import are repaired from their own menus', { timeout: TEST_TIMEOUT_MS }, async () => {
  await open([campaign('mill', 'The Drowned Mill', 9)], async (page) => {
    await page.locator('#rail-settings-btn').click();
    await page.locator('#settings-tab-campaign-data').click();
    assert.equal(await page.locator('#repair-campaign-file').isVisible(), false);
    await page.locator('#recover-campaign-btn').click();
    await page.locator('#repair-campaign-file').waitFor();
    assert.match(await page.locator('#campaign-data-status').innerText(), /The file is damaged/);
    await picture(page, 'file-offer');
    await page.locator('#repair-campaign-file-btn').click();
    await page.locator('#repair-review').getByText('Repairing the campaign file').waitFor();
    assert.equal(await page.locator('#repair-review').getByRole('button', { name: 'Cancel repair' }).count(), 0);

    await page.evaluate(() => window.repairTest.openCampaign('mill', 'mill-gm'));
    assert.equal(await page.locator('#repair-review').isVisible(), false);
    await page.locator('#session-menu summary').click();
    await page.locator('#repair-campaign-btn').click();
    await page.locator('.ask-dialog input').fill('The map is empty');
    await answer(page, 'confirm');
    await page.locator('#repair-review').getByText('Repairing “The Drowned Mill”').waitFor();
    assert.deepEqual((await called(page, 'start_campaign_repair'))[0][1].entry,
      { kind: 'menu', description: 'The map is empty' });
  });
});

test('the cards and the list fit a narrow window', { timeout: TEST_TIMEOUT_MS }, async () => {
  const long = 'The Exceptionally Long-Named Campaign of the Seventeen Lantern Roads Beyond the Glass Marsh';
  await open([damaged('mill', long, { repair_backups: true })], async (page) => {
    assert.equal(await page.evaluate(() => document.getElementById('home-view').scrollWidth >
      document.getElementById('home-view').clientWidth), false);
    await press(card(page, long), 'Repair backups…');
    const dialog = page.locator('.repair-backups-dialog');
    await dialog.locator('.repair-backup').first().waitFor();
    assert.equal(await dialog.evaluate((node) => node.scrollWidth > node.clientWidth), false);
    await picture(page, 'narrow-backups');
  }, { backups: BACKUPS, viewport: { width: 390, height: 844 } });
});
