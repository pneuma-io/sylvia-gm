// A damaged campaign's card on Home, in the shipped shell over a synthetic bridge.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');

const DAMAGE = "This campaign's saved data is damaged, so it can't be opened. Your other campaigns are fine.";

const campaign = (id, name, ordinal, extra = {}) => ({ campaign_id: id, display_name: name, revision: 12,
  session_activity_ordinal: ordinal, ruleset_id: 'rules', ruleset_label: 'Rules', campaign_setting_id: 'setting',
  campaign_setting_label: 'Setting', availability: 'ready', lifecycle: 'active',
  sessions: [{ session_id: `${id}-gm`, role: 'dm', status: 'active', provider_id: 'synthetic', model_id: 'model' }],
  ...extra });
// As the owner lists a damaged campaign: its name, and nothing read from the rest.
const damaged = (id, name, extra = {}) => campaign(id, name, 0, { availability: 'damaged', damage: DAMAGE, revision: 0,
  damaged_packages: false, sessions: [], ruleset_label: '', campaign_setting_label: '', ruleset_id: null, ...extra });

async function open(list, run, { viewport = { width: 1400, height: 900 } } = {}) {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const page = await browser.newPage({ viewport });
    loadTolerant(page);
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.route('https://sylvia-damaged.test/**', async (route) => {
      const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
      const file = path.join(frontend, name);
      if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
      const body = frontendFile(name, { init: false, expose: { damagedTest: ['state', 'wireControls',
        'initSidebarResize', 'showHome', 'openCampaign', 'refreshCampaignIndex'] } });
      const types = { js: 'text/javascript', css: 'text/css', png: 'image/png', html: 'text/html' };
      await route.fulfill({ body, contentType: types[name.split('.').pop()] || 'application/octet-stream' });
    });
    await page.goto('https://sylvia-damaged.test/app.html');
    await page.evaluate((list) => {
      const { state, ...api } = window.damagedTest;
      localStorage.setItem('sylvia-gm-home-tutorial-v1', JSON.stringify({ status: 'completed', step: 0 }));
      document.getElementById('connecting-overlay').classList.add('hidden');
      document.getElementById('session-frame').style.display = 'flex';
      const fake = { list, calls: [], fail: {} };
      window.fake = fake;
      const entry = (id) => fake.list.find((item) => item.campaign_id === id);
      const command = (name, value = () => null) => async (...args) => {
        fake.calls.push([name, ...args]);
        if (fake.fail[name]) throw new Error(fake.fail[name]);
        return value(...args);
      };
      Object.assign(state, {
        campaigns: structuredClone(list), campaignIndexStatus: 'ready',
        modelChoices: [{ provider_id: 'synthetic', provider_name: 'Synthetic', model_id: 'model', model_name: 'Model',
          supported_reasoning_efforts: [], reasoning_mode_defaults: {} }],
        bridge: {
          campaign_index: async () => structuredClone(fake.list),
          builder_chat_index: async () => [],
          snapshot: async (id) => ({ campaign_id: id, revision: 12, lifecycle: 'active',
            display_name: entry(id)?.display_name }),
          session_context: async () => ({ messages: [] }),
          submit_session_input: command('submit_session_input', () => ({ status: 'completed' })),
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
    }, list);
    await run(page);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
}

const called = (page, name) => page.evaluate((wanted) => window.fake.calls.filter(([entry]) => entry === wanted), name);
const card = (page, name) => page.locator('#home-damaged .damaged-campaign', { hasText: name });
const press = (scope, name) => scope.getByRole('button', { name, exact: true }).click();
const answer = (page, value) => page.locator(`.ask-dialog button[value="${value}"]`).click();
const picture = async (page, name) => {
  const folder = process.env.SYLVIA_DAMAGED_SCREENSHOTS;
  if (folder) await page.screenshot({ path: path.join(folder, `${name}.png`) });
};

test('a damaged campaign has its card on Home, can be kept as a file and deleted', { timeout: TEST_TIMEOUT_MS }, async () => {
  await open([campaign('road', 'The Lantern Road', 5), damaged('mill', 'The Drowned Mill')], async (page) => {
    const mill = card(page, 'The Drowned Mill');
    assert.match(await mill.innerText(), /saved data is damaged, so it can't be opened\. Your other campaigns are fine/);
    assert.doesNotMatch(await page.locator('#home-view').innerText(), /set aside|tombstone|repair|builder works/i);
    await picture(page, 'home-damaged');
    // It is nowhere among the campaigns that open.
    assert.equal(await page.locator('#home-campaign-count').innerText(), '1 ongoing campaign');
    assert.match(await page.locator('#home-recent').innerText(), /The Lantern Road/);
    assert.equal(await page.locator('.campaign-shelf-item').count(), 1);
    // Whatever else opens it leads to the card.
    await page.evaluate(() => window.damagedTest.openCampaign('mill'));
    assert.equal(await page.evaluate(() => document.activeElement.dataset.damagedCampaign), 'mill');
    assert.equal(await page.locator('#home-view').isVisible(), true);

    await press(mill, 'Save a copy for safekeeping…');
    await mill.getByRole('status').filter({ hasText: 'It is for safekeeping and can’t be imported' }).waitFor();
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

test('the cards fit a narrow window', { timeout: TEST_TIMEOUT_MS }, async () => {
  const long = 'The Exceptionally Long-Named Campaign of the Seventeen Lantern Roads Beyond the Glass Marsh';
  await open([damaged('mill', long, { damaged_packages: true })], async (page) => {
    assert.equal(await card(page, long).getByRole('button').count(), 3);
    assert.equal(await page.evaluate(() => document.getElementById('home-view').scrollWidth >
      document.getElementById('home-view').clientWidth), false);
    await picture(page, 'narrow-damaged');
  }, { viewport: { width: 390, height: 844 } });
});
