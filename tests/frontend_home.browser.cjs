// Home in the shipped shell over a synthetic bridge and synthetic campaigns.
// Browser composition proof only: not native window, provider or installed acceptance.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');

const LONG_NAME = 'The Exceptionally Long-Named Campaign of the Seventeen Lantern Roads Beyond the Glass Marsh';

function campaigns() {
  const session = (session_id, role = 'dm', status = 'active') => ({ session_id, role, status,
    provider_id: 'synthetic', model_id: 'synthetic-model' });
  const srd = { ruleset_id: 'srd', ruleset_label: 'D&D 5e SRD Lite Alpha-3 Package', campaign_setting_id: 'sandbox',
    campaign_setting_label: 'SRD Sandbox Campaign Setting', availability: 'ready', lifecycle: 'active' };
  const td = { ruleset_id: 'td', ruleset_label: 'Trigger Discipline 0.1.24', campaign_setting_id: 'siren',
    campaign_setting_label: 'Siren Protocol 0.2.0', availability: 'ready', lifecycle: 'active' };
  return [
    { ...srd, campaign_id: 'lantern', display_name: 'The Lantern Road', revision: 41, session_activity_ordinal: 90,
      sessions: [session('lantern-gm')] },
    { ...srd, campaign_id: 'long', display_name: LONG_NAME, revision: 7, session_activity_ordinal: 40,
      sessions: [session('long-gm')] },
    { ...td, campaign_id: 'siren', display_name: 'Siren Night Shift', revision: 12, session_activity_ordinal: 70,
      sessions: [session('siren-gm')] },
    { ...td, campaign_id: 'orphan', display_name: 'Missing Session Check', revision: 2, session_activity_ordinal: 5,
      sessions: [] },
    { campaign_id: 'draft', display_name: 'New Campaign', lifecycle: 'active', availability: 'draft', revision: 1,
      session_activity_ordinal: 60, sessions: [session('draft-builder', 'builder')] },
    { ...srd, campaign_id: 'barrow', display_name: 'Old Barrow Crawl', lifecycle: 'archived', revision: 19,
      session_activity_ordinal: 1, sessions: [session('barrow-gm')] },
    { ...srd, campaign_id: 'mill', display_name: 'The Drowned Mill', lifecycle: 'tombstoned', revision: 23,
      session_activity_ordinal: 2, sessions: [session('mill-gm', 'dm', 'stopped')] },
  ];
}

async function openHome(browser, viewport, { empty = false, recap = null } = {}) {
  const page = await browser.newPage({ viewport });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-home.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.join(frontend, name);
    if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
    const body = frontendFile(name, { init: false, expose: { homeTest: ['state', 'wireControls', 'initSidebarResize',
      'showHome', 'renderHome', 'ensureSessionActivity', 'refreshModelChoices'] } });
    await route.fulfill({ body, contentType: name.endsWith('.js') ? 'text/javascript' : name.endsWith('.css')
      ? 'text/css' : name.endsWith('.png') ? 'image/png' : 'text/html' });
  });
  await page.goto('https://sylvia-home.test/app.html');
  await page.evaluate(({ list, empty, recap }) => {
    const api = window.homeTest;
    localStorage.setItem('sylvia-gm-home-tutorial-v1', JSON.stringify({ status: 'completed', step: 0 }));
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    window.calls = [];
    window.trashCalls = [];
    const call = (name, value = () => null) => async (...args) => { window.calls.push(name); return value(...args); };
    const campaign = (id) => api.state.campaigns.find((entry) => entry.campaign_id === id);
    const chats = [{ display_name: 'Goblin stat blocks', session: { session_id: 'chat-a', role: 'builder', status: 'active' } }];
    Object.assign(api.state, {
      campaigns: empty ? [] : list, builderChats: empty ? [] : chats, campaignIndexStatus: 'ready',
      modelChoices: [{ provider_id: 'synthetic', provider_name: 'Synthetic', model_id: 'synthetic-model',
        model_name: 'Synthetic model', supported_reasoning_efforts: [], reasoning_mode_defaults: {} }],
      bridge: {
        campaign_index: call('campaign_index', () => api.state.campaigns),
        builder_chat_index: call('builder_chat_index', () => api.state.builderChats),
        snapshot: call('snapshot', (id) => ({ campaign_id: id, revision: campaign(id)?.revision || 1,
          lifecycle: 'active', display_name: campaign(id)?.display_name })),
        archive_campaign: call('archive_campaign', (_op, id) => { campaign(id).lifecycle = 'archived'; }),
        restore_archived_campaign: call('restore_archived_campaign', (_op, id) => { campaign(id).lifecycle = 'active'; }),
        restore_trashed_campaign: call('restore_trashed_campaign', (_op, id, revision) => {
          window.trashCalls.push([id, revision]);
          campaign(id).lifecycle = window.trashedFrom || 'active';
        }),
        purge_campaign: call('purge_campaign', (_op, id, revision, confirmation) => {
          window.trashCalls.push([id, revision, confirmation]);
          if (window.failPurge) throw new Error('command_rejected: another campaign still uses a character of it');
          api.state.campaigns = api.state.campaigns.filter((entry) => entry.campaign_id !== id);
        }),
        submit_session_input: call('submit_session_input'),
        session_context: call('session_context', () => ({ messages: [] })),
        ready_campaign_catalog: call('ready_campaign_catalog', () => []),
        start_ready_campaign: call('start_ready_campaign'),
        create_builder_chat: call('create_builder_chat', () => {
          const chat = { display_name: 'New chat', session: { session_id: 'chat-new', role: 'builder', status: 'active' } };
          api.state.builderChats.push(chat);
          return chat;
        }),
        create_guided_campaign_draft: call('create_guided_campaign_draft', () => {
          if (window.failDraft) throw new Error('synthetic draft failure');
          api.state.campaigns.push({ campaign_id: 'draft-2', display_name: 'New campaign interview',
            lifecycle: 'active', availability: 'draft', revision: 1, session_activity_ordinal: 95,
            sessions: [{ session_id: 'draft-2-builder', role: 'builder', status: 'active' }] });
          return { campaign_id: 'draft-2', builder_session_id: 'draft-2-builder', construction_revision: 1 };
        }),
      },
    });
    if (recap) {
      // The reads the Continue card makes, answering from window.recapData so a test can change them.
      window.recapData = recap;
      window.recapReads = [];
      const read = (name) => async (...args) => {
        window.recapReads.push([name, ...args]);
        if (window.recapData.fail) throw new Error('synthetic read failure');
        return window.recapData[name];
      };
      Object.assign(api.state.bridge, {
        campaign_panels: read('campaign_panels'),
        session_history_page: read('session_history_page'),
        player_projection_page: read('player_projection_page'),
      });
    }
    api.wireControls(); api.initSidebarResize(); api.showHome();
  }, { list: campaigns(), empty, recap });
  return { page, errors };
}

const launch = () => chromium.launch({ headless: true, args: ['--disable-gpu'],
  channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
const view = (page) => page.evaluate(() => {
  const { state } = window.homeTest;
  return { view: state.view, campaign: state.activeCampaignId, session: state.activeSessionId };
});
const goHome = async (page) => { await page.locator('#home-btn').click(); assert.equal((await view(page)).view, 'home'); };

test('Home Builder stays available to explain model setup after real model refresh', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await openHome(browser, { width: 1400, height: 900 }, { empty: true });
    await page.evaluate(async () => {
      window.homeTest.state.bridge.model_choices = async () => [];
      await window.homeTest.refreshModelChoices();
    });
    assert.equal(await page.locator('#home-new-campaign-btn').isEnabled(), true);
    assert.equal(await page.locator('#home-build-btn').isEnabled(), true,
      'Home can explain model setup instead of leaving Build Something disabled');
    await page.locator('#home-build-btn').click();
    assert.equal(await page.locator('#settings-overlay').isVisible(), true);
    assert.match(await page.locator('#models-action-status').innerText(), /Configure a provider before starting Builder/);
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('#home-view').isVisible(), true);
    assert.equal(await page.locator('.campaign-shelf-item').count(), 0);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('Home groups campaigns by Ruleset and Setting and explains each state', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await openHome(browser, { width: 1400, height: 900 });
    await page.evaluate(() => {
      window.homeTest.ensureSessionActivity({ sessionId: 'siren-gm', sessionRole: 'dm', campaignId: 'siren' }).phase = 'working';
      window.homeTest.renderHome();
    });
    assert.equal(await page.locator('#home-recent-title').innerText(), 'The Lantern Road', 'latest activity first');
    assert.equal(await page.locator('.home-continue').getAttribute('data-home-session-id'), 'lantern-gm');
    assert.match(await page.locator('.home-recent-path').innerText(), /D&D 5e SRD Lite\s*·\s*SRD Sandbox/);
    assert.equal(await page.locator('#home-campaign-count').innerText(), '5 ongoing campaigns');
    assert.deepEqual(await page.locator('.ruleset-shelf-heading h3').allInnerTexts(),
      ['D&D 5e SRD Lite', 'Trigger Discipline 0.1.24', 'Campaign Drafts'], 'index order of Rulesets is kept');
    assert.deepEqual(await page.locator('.ruleset-shelf').first().locator('.campaign-shelf-name').allInnerTexts(),
      [LONG_NAME, 'The Lantern Road'], 'names sort within a Setting');
    const orphan = page.locator('.campaign-shelf-item[data-home-campaign-id="orphan"]');
    assert.equal(await orphan.locator('.campaign-shelf-meta').innerText(), 'No saved session');
    assert.notEqual(await orphan.locator('.campaign-shelf-meta').evaluate((node) => getComputedStyle(node).color),
      await page.locator('.campaign-shelf-item[data-home-campaign-id="siren"] .campaign-shelf-meta').evaluate((node) => getComputedStyle(node).color),
      'a missing session is shown as a warning');
    assert.match(await page.locator('.campaign-shelf-item[data-home-campaign-id="siren"]').innerText(), /Working…/);
    assert.match(await page.locator('.campaign-shelf-item[data-home-campaign-id="draft"]').innerText(), /Builder session/);
    assert.equal(await page.locator('#archived-items-count').innerText(), '(1)');

    // Long names wrap to two lines inside their card instead of widening the page.
    const long = await page.locator('.campaign-shelf-item[data-home-campaign-id="long"] .campaign-shelf-name').evaluate((node) => ({
      lines: Math.round(node.getBoundingClientRect().height / parseFloat(getComputedStyle(node).lineHeight)),
      inside: node.getBoundingClientRect().right <= node.closest('.campaign-shelf-item').getBoundingClientRect().right }));
    assert.deepEqual(long, { lines: 2, inside: true });
    assert.equal(await page.locator('.campaign-shelf-item[data-home-campaign-id="long"]').getAttribute('title'), LONG_NAME);

    // A recent campaign without a session cannot be continued and says why.
    await page.evaluate(() => {
      window.homeTest.state.campaigns.find((c) => c.campaign_id === 'orphan').session_activity_ordinal = 99;
      window.homeTest.renderHome();
    });
    assert.equal(await page.locator('.home-continue').isDisabled(), true);
    assert.match(await page.locator('#home-recent .settings-note-warn').innerText(), /no saved session/);

    // An index failure must not read as "no campaigns".
    await page.evaluate(() => {
      Object.assign(window.homeTest.state, { campaigns: [], campaignIndexStatus: 'error' });
      window.homeTest.renderHome();
    });
    assert.equal(await page.locator('#home-recent').isHidden(), true);
    assert.match(await page.locator('#campaign-shelves').innerText(), /couldn’t load your campaign list/);
    assert.doesNotMatch(await page.locator('#campaign-shelves').innerText(), /No ongoing campaigns/);
    await page.evaluate(() => { window.homeTest.state.campaignIndexStatus = 'ready'; window.homeTest.renderHome(); });
    assert.match(await page.locator('#campaign-shelves').innerText(), /No ongoing campaigns yet/);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('Home navigation keeps session selection and drafts, and dialogs cancel cleanly', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await openHome(browser, { width: 1400, height: 900 });
    await page.locator('.home-continue').click();
    assert.deepEqual(await view(page), { view: 'session', campaign: 'lantern', session: 'lantern-gm' });
    assert.equal(await page.locator('#rail-play-btn').getAttribute('aria-current'), 'page');
    await page.waitForFunction(() => !document.getElementById('player-input').disabled);
    await page.locator('#player-input').fill('I raise the lantern.');
    await page.evaluate(() => { document.getElementById('ooc-note').open = true; });
    await page.locator('#ooc-input').fill('Out of character: short session today.');

    await goHome(page);
    assert.equal(await page.locator('#home-view').isVisible(), true);
    assert.equal(await page.locator('#home-btn').getAttribute('aria-current'), 'page');
    await page.locator('.campaign-shelf-item[data-home-campaign-id="siren"]').click();
    assert.deepEqual(await view(page), { view: 'session', campaign: 'siren', session: 'siren-gm' });
    assert.equal(await page.locator('#player-input').inputValue(), '', 'drafts stay with their own session');
    await goHome(page);
    await page.locator('.campaign-shelf-item[data-home-campaign-id="lantern"]').click();
    assert.equal(await page.locator('#player-input').inputValue(), 'I raise the lantern.');
    assert.equal(await page.locator('#ooc-input').inputValue(), 'Out of character: short session today.');
    await goHome(page);
    await page.locator('.home-continue').click();
    assert.equal(await page.locator('#player-input').inputValue(), 'I raise the lantern.', 'repeat navigation keeps it');

    // Settings opens over Home and returns focus to its button.
    await goHome(page);
    await page.locator('#home-settings-btn').focus();
    await page.keyboard.press('Enter');
    assert.equal(await page.locator('#settings-overlay').isVisible(), true);
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('#settings-overlay').isHidden(), true);
    assert.equal(await page.evaluate(() => document.activeElement.id), 'home-settings-btn');

    // Ready campaigns closes without starting anything.
    await page.locator('#home-ready-campaign-btn').click();
    assert.equal(await page.locator('#ready-campaign-dialog').isVisible(), true);
    await page.locator('#ready-campaign-close').click();
    assert.equal(await page.locator('#ready-campaign-dialog').isVisible(), false);
    assert.equal((await view(page)).view, 'home');
    assert.equal(await page.evaluate(() => window.calls.includes('start_ready_campaign')), false);

    // A failed New Campaign stays on Home and says so; a successful one opens its Interview.
    await page.evaluate(() => { window.failDraft = true; });
    await page.locator('#home-new-campaign-btn').click();
    await page.locator('#home-action-status').waitFor();
    assert.match(await page.locator('#home-action-status').innerText(), /Campaign Draft could not be created/);
    assert.equal((await view(page)).view, 'home');
    await page.evaluate(() => { window.failDraft = false; });
    await page.locator('#home-new-campaign-btn').click();
    await page.waitForFunction(() => window.homeTest.state.activeCampaignId === 'draft-2');
    assert.deepEqual(await view(page), { view: 'session', campaign: 'draft-2', session: 'draft-2-builder' });
    await goHome(page);
    assert.match(await page.locator('.ruleset-shelf').last().innerText(), /New campaign interview/,
      'leaving the Interview keeps the draft on Home');
    assert.equal(await page.evaluate(() => window.calls.filter((c) => c === 'create_guided_campaign_draft').length), 2);

    // With no model at all Build Something explains itself in Settings. With a saved model but no
    // default it opens a Builder session on that model.
    const savedChoices = await page.evaluate(() => {
      const saved = window.homeTest.state.modelChoices;
      window.homeTest.state.modelChoices = [];
      return saved;
    });
    await page.locator('#home-build-btn').click();
    assert.equal(await page.locator('#settings-overlay').isVisible(), true);
    assert.match(await page.locator('#models-action-status').innerText(), /Configure a provider before starting Builder/);
    await page.keyboard.press('Escape');
    assert.equal((await view(page)).view, 'home');
    await page.evaluate((choices) => {
      const { state } = window.homeTest;
      state.modelChoices = choices;
      state.providerSettings = { default_model: null };
      const create = state.bridge.create_builder_chat;
      state.bridge.create_builder_chat = async (command) => { window.builderCommand = command; return create(command); };
    }, savedChoices);
    await page.locator('#home-build-btn').click();
    await page.waitForFunction(() => window.homeTest.state.activeSessionId === 'chat-new');
    assert.equal(await page.locator('#rail-builder-btn').getAttribute('aria-current'), 'page');
    assert.deepEqual(await page.evaluate(() => [window.builderCommand.provider_id, window.builderCommand.model_id]),
      ['synthetic', 'synthetic-model']);
    await goHome(page);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('Ready campaign start offers the default saved in Settings, not the open chat model (#280)', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await openHome(browser, { width: 1280, height: 800 });
    await page.evaluate(() => {
      const { state } = window.homeTest;
      const choice = (provider_id, provider_name, model_id, model_name) => ({ provider_id, provider_name, model_id,
        model_name, supported_reasoning_efforts: [], reasoning_mode_defaults: {} });
      // The open chat still uses the earlier model; Settings now names another as the default.
      state.modelChoices = [choice('chatgpt', 'ChatGPT subscription', 'chatgpt/gpt-6.2-sol', 'GPT-6.2-Sol'),
        choice('claude', 'Claude (local runtime)', 'claude/opus', 'opus')];
      state.providerSettings = { ...(state.providerSettings || {}),
        default_model: { provider_id: 'claude', model_id: 'claude/opus' } };
      const chatPicker = document.getElementById('chat-model-choice');
      chatPicker.replaceChildren(...state.modelChoices.map((item, index) =>
        Object.assign(document.createElement('option'), { value: String(index), textContent: item.model_name })));
      chatPicker.value = '0';
      state.bridge.ready_campaign_catalog = async () => [{ id: 'last-cart-through', content_sha256: 'a'.repeat(64),
        title: 'Last Cart Through', summary: 'A synthetic ready campaign.', party: [
          { name: 'Bram Alder', role: 'player_character', level: 2, classes: [{ id: 'fighter', level: 2 }],
            summary: 'Prepared Fighter' }] }];
    });
    await page.locator('#home-ready-campaign-btn').click();
    await page.locator('#ready-campaign-start').click();
    assert.equal(await page.locator('#chat-start-dialog').isVisible(), true);
    const offered = await page.evaluate(() => {
      const select = document.getElementById('chat-start-model');
      return select.options[select.selectedIndex]?.textContent || '';
    });
    assert.match(offered, /opus/, `the start dialog offered "${offered}"`);
    await page.locator('#chat-start-cancel').click();
    assert.equal(await page.evaluate(() => window.calls.includes('start_ready_campaign')), false);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('Home and Play return to a stopped Game Master before the campaign Builder', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await openHome(browser, { width: 1400, height: 900 });
    // Stop Session (as Update campaign rules asks) leaves the GM stopped and the campaign Builder active.
    await page.evaluate(() => {
      const lantern = window.homeTest.state.campaigns.find((c) => c.campaign_id === 'lantern');
      lantern.sessions = [
        { session_id: 'lantern-builder', role: 'builder', status: 'active' },
        { session_id: 'lantern-gm', role: 'dm', status: 'stopped', provider_id: 'synthetic',
          model_id: 'synthetic-model' },
      ];
      window.homeTest.state.bridge.resume_agent_session = async (id) => {
        window.calls.push('resume_agent_session');
        lantern.sessions.find((session) => session.session_id === id).status = 'active';
      };
      window.homeTest.renderHome();
    });
    assert.equal(await page.locator('.home-continue').getAttribute('data-home-session-id'), 'lantern-gm');
    const card = page.locator('.campaign-shelf-item[data-home-campaign-id="lantern"]');
    assert.equal(await card.getAttribute('data-home-session-id'), 'lantern-gm');
    assert.equal(await card.locator('.campaign-shelf-meta').innerText(), 'Game Master session · stopped');
    await card.click();
    assert.deepEqual(await view(page), { view: 'session', campaign: 'lantern', session: 'lantern-gm' });
    assert.equal(await page.evaluate(() => window.homeTest.state.activeSessionRole), 'dm');
    await page.locator('#resume-session-btn').waitFor({ state: 'visible' });
    assert.equal(await page.locator('#finalize-construction-btn').isHidden(), true,
      'the played campaign does not offer Admit Plan & Start DM');
    // The unavailable message box says why and how to continue; Send stays unavailable.
    const composer = () => page.evaluate(() => ({ disabled: document.getElementById('player-input').disabled,
      placeholder: document.getElementById('player-input').placeholder,
      send: document.getElementById('send-btn').disabled }));
    assert.deepEqual(await composer(), { disabled: true, send: true,
      placeholder: 'Session stopped. Press Resume Session to keep playing.' });
    // Resume Session, clicked as a player would, brings back the ordinary message box.
    await page.locator('#resume-session-btn').click();
    await page.waitForFunction(() => !document.getElementById('player-input').disabled);
    assert.deepEqual(await composer(), { disabled: false, send: false, placeholder: 'Type your action…' });
    assert.equal(await page.evaluate(() => window.calls.includes('resume_agent_session')), true);

    await goHome(page);
    await page.locator('#rail-play-btn').click();
    assert.deepEqual(await view(page), { view: 'session', campaign: 'lantern', session: 'lantern-gm' });
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('Campaign data offers no export or campaign actions on Home', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await openHome(browser, { width: 1400, height: 900 });
    const campaignData = () => page.evaluate(() => ({
      exportEnabled: !document.getElementById('export-campaign-btn').disabled,
      renameEnabled: !document.getElementById('rename-campaign-btn').disabled,
      archiveEnabled: !document.getElementById('archive-campaign-btn').disabled,
      context: document.getElementById('settings-campaign-context').textContent,
    }));
    await page.locator('.home-continue').click();
    await page.waitForFunction(() => !document.getElementById('export-campaign-btn').disabled);
    assert.equal((await campaignData()).exportEnabled, true, 'an open campaign can be exported');

    // Home has no open campaign: the export would have nothing to act on, so it must not be offered.
    await goHome(page);
    assert.deepEqual(await campaignData(), {
      exportEnabled: false, renameEnabled: false, archiveEnabled: false,
      context: 'Select a campaign to export, rename, archive, or delete.',
    });
    await page.locator('.home-continue').click();
    await page.waitForFunction(() => !document.getElementById('export-campaign-btn').disabled);
    assert.match((await campaignData()).context, /^Selected: The Lantern Road/);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('Home archive, restore, keyboard focus and narrow layout', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await openHome(browser, { width: 1400, height: 900 });
    // Keyboard reaches the header actions first (including the tutorial entry points added by the
    // tutorial suite), then the Continue card.
    await page.locator('#home-new-campaign-btn').focus();
    const order = [];
    for (let i = 0; i < 8; i += 1) {
      if (i) await page.keyboard.press('Tab');
      order.push(await page.evaluate(() => document.activeElement.id || document.activeElement.className));
    }
    assert.deepEqual(order, ['home-new-campaign-btn', 'home-ready-campaign-btn', 'home-character-chat-btn', 'home-build-btn',
      'home-settings-btn', 'home-tutorials-btn', 'home-get-started-btn', 'btn btn-primary home-continue']);
    assert.notEqual(await page.locator('.home-continue').evaluate((node) => getComputedStyle(node).outlineStyle), 'none',
      'focused controls show a visible outline');
    await page.evaluate(() => window.homeTest.renderHome());
    assert.equal(await page.locator('.home-continue').evaluate((node) => document.activeElement === node), true,
      'navigation index refresh preserves keyboard focus on Continue');
    const campaignFocus = page.locator('.campaign-shelf-item[data-home-campaign-id="long"]');
    await campaignFocus.focus();
    await page.evaluate(() => window.homeTest.renderHome());
    assert.equal(await campaignFocus.evaluate((node) => document.activeElement === node), true,
      'navigation index refresh preserves keyboard focus on the same campaign');

    const archive = page.locator('[data-archive-campaign="siren"]');
    assert.equal(await archive.getAttribute('aria-label'), 'Archive campaign Siren Night Shift');
    await archive.focus();
    await page.keyboard.press('Enter');
    await page.locator('#archive-action-status').waitFor();
    assert.match(await page.locator('#archive-action-status').innerText(), /“Siren Night Shift” archived/);
    assert.equal(await page.locator('.campaign-shelf-item[data-home-campaign-id="siren"]').count(), 0);
    assert.equal(await page.locator('#home-campaign-count').innerText(), '4 ongoing campaigns');

    await page.locator('#archived-items summary').focus();
    await page.keyboard.press('Enter');
    assert.equal(await page.locator('#archived-items').evaluate((node) => node.open), true);
    const restore = page.getByRole('button', { name: 'Restore Siren Night Shift' });
    await restore.focus();
    await page.keyboard.press('Enter');
    await page.locator('.campaign-shelf-item[data-home-campaign-id="siren"]').waitFor();
    assert.match(await page.locator('#archive-action-status').innerText(), /“Siren Night Shift” restored/);
    assert.equal(await page.locator('#home-campaign-count').innerText(), '5 ongoing campaigns');
    assert.deepEqual(await page.evaluate(() => window.calls.filter((c) => /archive/.test(c))),
      ['archive_campaign', 'restore_archived_campaign']);

    // Narrow: two-column actions, full-width Continue, one card per row, no sideways scroll, and Home scrolls.
    await page.setViewportSize({ width: 390, height: 844 });
    const layout = await page.evaluate(() => {
      const box = (selector) => document.querySelector(selector).getBoundingClientRect();
      const home = document.getElementById('home-view');
      const cards = [...document.querySelectorAll('.ruleset-shelf:first-child .campaign-shelf-item')].map((n) => n.getBoundingClientRect());
      return {
        actionsSideBySide: Math.abs(box('#home-new-campaign-btn').top - box('#home-ready-campaign-btn').top) < 1,
        continueFullWidth: Math.abs(box('.home-continue').width - box('.home-recent-copy').width) < 2,
        oneCardPerRow: cards[1].top > cards[0].bottom,
        overflow: document.documentElement.scrollWidth > innerWidth || home.scrollWidth > home.clientWidth,
        scrolls: home.scrollHeight > home.clientHeight,
      };
    });
    assert.deepEqual(layout, { actionsSideBySide: true, continueFullWidth: true, oneCardPerRow: true,
      overflow: false, scrolls: true });
    await page.locator('#archived-items summary').scrollIntoViewIfNeeded();
    assert.equal(await page.locator('#archived-items summary').isVisible(), true);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('the Trash on Home lists, restores and deletes a campaign that is not open', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await openHome(browser, { width: 1400, height: 900 });
    const status = page.locator('#archive-action-status');
    const list = page.locator('#trash-items-list');
    assert.equal(await page.locator('#trash-items-count').innerText(), '(1)');
    assert.equal(await page.locator('.campaign-shelf-item[data-home-campaign-id="mill"]').count(), 0);
    await page.locator('#trash-items summary').focus();
    await page.keyboard.press('Enter');
    assert.match(await list.innerText(), /The Drowned Mill/);

    await page.getByRole('button', { name: 'Restore The Drowned Mill' }).click();
    await page.locator('.campaign-shelf-item[data-home-campaign-id="mill"]').waitFor();
    assert.equal(await status.innerText(), '“The Drowned Mill” restored.');
    assert.match(await list.innerText(), /The Trash is empty/);

    // One that was archived before the Trash goes back there, and the line says where.
    await page.evaluate(() => {
      const { state } = window.homeTest;
      state.campaigns.find((entry) => entry.campaign_id === 'mill').lifecycle = 'tombstoned';
      window.trashedFrom = 'archived';
      window.homeTest.renderHome();
    });
    await page.getByRole('button', { name: 'Restore The Drowned Mill' }).click();
    await status.filter({ hasText: 'Archived' }).waitFor();
    assert.equal(await status.innerText(), '“The Drowned Mill” restored. It is back under Archived.');
    assert.equal(await page.locator('.campaign-shelf-item[data-home-campaign-id="mill"]').count(), 0);

    // Deleting asks first; Cancel, and an owner that refuses, keep the campaign in the list.
    await page.evaluate(async () => {
      const { state } = window.homeTest;
      state.campaigns.find((entry) => entry.campaign_id === 'mill').lifecycle = 'tombstoned';
      window.homeTest.renderHome();
      window.failPurge = true;
    });
    const remove = page.getByRole('button', { name: 'Delete The Drowned Mill permanently' });
    await remove.click();
    await page.locator('.ask-dialog button[value="cancel"]').click();
    await remove.click();
    assert.match(await page.locator('.ask-dialog').innerText(), /“The Drowned Mill”[\s\S]*cannot be undone/);
    await page.locator('.ask-dialog input').fill('DELETE');
    await page.locator('.ask-dialog button[value="confirm"]').click();
    await status.filter({ hasText: 'Delete failed' }).waitFor();
    assert.match(await status.innerText(), /still in the Trash: another campaign still uses a character of it/);
    assert.match(await list.innerText(), /The Drowned Mill/);
    await page.evaluate(() => { window.failPurge = false; });
    await remove.click();
    await page.locator('.ask-dialog input').fill('DELETE');
    await page.locator('.ask-dialog button[value="confirm"]').click();
    await status.filter({ hasText: 'permanently deleted' }).waitFor();
    assert.equal(await page.locator('#trash-items-count').innerText(), '(0)');
    assert.deepEqual(await page.evaluate(() => window.trashCalls),
      [['mill', 23], ['mill', 23], ['mill', 23, 'permanently purge mill'], ['mill', 23, 'permanently purge mill']]);

    // Narrow: the two buttons and a long name stay on the page.
    await page.evaluate((name) => {
      const { state } = window.homeTest;
      state.campaigns.push({ campaign_id: 'long-trashed', display_name: name, lifecycle: 'tombstoned', revision: 1,
        sessions: [] });
      window.homeTest.renderHome();
    }, LONG_NAME);
    await page.setViewportSize({ width: 390, height: 844 });
    assert.equal(await page.evaluate(() => document.getElementById('home-view').scrollWidth >
      document.getElementById('home-view').clientWidth), false);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

// The shipped prepared catalog, as the owner projects it, so the dialog shows real party lengths.
const shippedCatalog = () => JSON.parse(fs.readFileSync(path.resolve(__dirname,
  '../crates/sylvia-app/tests/vectors/ready_campaigns/catalog_vectors.json'), 'utf8'))
  .cases.find((item) => item.name === 'shipped').outcome.ok;

test('Ready campaigns at 1920x1032: decisions stay in view, previews read as text, and real clicks never close it', { timeout: TEST_TIMEOUT_MS }, async () => {
  const shots = process.env.SYLVIA_READY_SCREENSHOTS;
  const browser = await launch();
  try {
    const { page, errors } = await openHome(browser, { width: 1920, height: 1032 });
    await page.evaluate((catalog) => {
      const { state } = window.homeTest;
      state.bridge.ready_campaign_catalog = async () => catalog;
      // The local copy takes a few seconds and then fails, so the dialog must show progress and stay.
      state.bridge.start_ready_campaign = async () => {
        window.calls.push('start_ready_campaign');
        await new Promise((resolve) => setTimeout(resolve, 3500));
        throw new Error('synthetic local failure');
      };
    }, shippedCatalog());
    const shot = async (name) => { if (shots) await page.screenshot({ path: path.join(shots, `${name}.png`) }); };
    const inView = (selector) => page.evaluate((selector) => {
      const dialog = document.getElementById('ready-campaign-dialog').getBoundingClientRect();
      const box = document.querySelector(selector).getBoundingClientRect();
      const top = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
      return box.top >= dialog.top && box.bottom <= dialog.bottom && box.bottom <= innerHeight
        && Boolean(top?.closest(selector));
    }, selector);
    const open = () => page.locator('#ready-campaign-dialog').isVisible();
    const decisions = ['#ready-campaign-start', '#ready-campaign-customize', '#ready-campaign-close'];

    await page.locator('#home-ready-campaign-btn').click();
    await page.waitForFunction(() => document.getElementById('ready-campaign-choice').options.length > 1);
    for (const selector of decisions) assert.equal(await inView(selector), true, `${selector} is in view on open`);
    await shot('ready-open');

    // Choose another adventure with the keyboard on the focused list, as a player would.
    await page.locator('#ready-campaign-choice').click();
    await page.keyboard.press('Escape');
    assert.equal(await open(), true, 'Escape closes the list popup, not the dialog');
    const before = await page.locator('#ready-campaign-choice').inputValue();
    await page.locator('#ready-campaign-choice').focus();
    await page.keyboard.press('ArrowDown');
    const chosen = await page.locator('#ready-campaign-choice').inputValue();
    assert.notEqual(chosen, before);
    assert.equal(await open(), true, 'choosing an adventure keeps the dialog open');

    // A character preview reads as headings and paragraphs; build notes stay folded until asked for.
    const card = page.locator('#ready-campaign-party > li').first();
    await card.locator('details > summary', { hasText: 'Character preview' }).click();
    const preview = card.locator('.ready-character-profile');
    assert.doesNotMatch(await preview.innerText(), /(^|\n)#/);
    assert.match(await preview.locator('h4').first().innerText(), /^Playing /);
    const build = preview.locator('.ready-build-details');
    assert.equal(await build.evaluate((el) => el.open), false);
    assert.doesNotMatch(await preview.innerText(), /Standard array/);
    await build.locator('summary').click();
    assert.match(await build.innerText(), /Creation choices/);
    await shot('ready-preview');

    // Scrolling the party, by wheel and by dragging the scrollbar, keeps the decisions in view.
    const dialogBox = await page.locator('#ready-campaign-dialog').boundingBox();
    await page.mouse.move(dialogBox.x + dialogBox.width / 2, dialogBox.y + dialogBox.height / 2);
    for (let tick = 0; tick < 6; tick += 1) await page.mouse.wheel(0, 300);
    const scrollbarX = dialogBox.x + dialogBox.width - 6;
    await page.mouse.move(scrollbarX, dialogBox.y + 60);
    await page.mouse.down();
    await page.mouse.move(scrollbarX, dialogBox.y + 220, { steps: 6 });
    await page.mouse.up();
    assert.equal(await open(), true, 'dragging the scrollbar keeps the dialog open');
    for (const selector of decisions) assert.equal(await inView(selector), true, `${selector} stays in view`);
    // The party scrolls behind the footer, so the footer must hide it, not show it through.
    const footer = await page.locator('.ready-campaign-actions').evaluate((el) => getComputedStyle(el).backgroundColor);
    assert.doesNotMatch(footer, /(rgba\(.*,\s*0?\.\d+\)|\/\s*0?\.\d+\)|transparent)/, `opaque footer: ${footer}`);
    await shot('ready-scrolled');

    // Tab reaches Start without closing anything.
    await page.locator('#ready-campaign-name').focus();
    for (let press = 0; press < 12; press += 1) {
      if (await page.evaluate(() => document.activeElement?.id === 'ready-campaign-start')) break;
      await page.keyboard.press('Tab');
    }
    assert.equal(await page.evaluate(() => document.activeElement?.id), 'ready-campaign-start');
    assert.equal(await open(), true);

    // The guide offered inside the dialog keeps the dialog and the adventure chosen in it.
    await page.locator('#ready-campaign-dialog [data-tutorial-offer="ready"]').click();
    await page.locator('#tutorial-guide').waitFor();
    assert.equal(await open(), true);
    assert.equal(await page.locator('#ready-campaign-choice').inputValue(), chosen);
    await page.locator('#tutorial-pause-btn').click();

    // Start: the choice of model, then a working status with elapsed time while the copy is made.
    await page.locator('#ready-campaign-start').click();
    await page.locator('#chat-start-confirm').click();
    await page.locator('#ready-campaign-progress').waitFor();
    await page.waitForFunction(() => /\d+ s$/.test(document.getElementById('ready-campaign-status').textContent));
    assert.match(await page.locator('#ready-campaign-status').innerText(), /^Setting up your campaign copy/);
    assert.equal(await inView('#ready-campaign-status'), true);
    assert.equal(await page.locator('#ready-campaign-close').isDisabled(), true, 'Close waits for the copy');
    await shot('ready-loading');
    // Close is unavailable and Escape does nothing while the copy is made.
    await page.keyboard.press('Escape');
    assert.equal(await open(), true);
    // A failure leaves the dialog open with the retry explained.
    await page.waitForFunction(() => /retry resumes the same copy/.test(
      document.getElementById('ready-campaign-status').textContent));
    assert.equal(await page.locator('#ready-campaign-progress').isHidden(), true);
    assert.equal(await page.locator('#ready-campaign-start').innerText(), 'Start this campaign');
    assert.equal(await open(), true);
    await shot('ready-failed');

    await page.locator('#ready-campaign-close').click();
    assert.equal(await open(), false);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

// The Lantern Road's party and story as the owner would return them: a hidden speaker's line comes
// labelled "Unknown speaker", and its words must stay out of the Continue card.
function lanternRecap() {
  const talk = (sequence, blocks) => ({ kind: 'talk', sequence, provisional: false,
    text: blocks.map((block) => block.text).join('\n\n'), safe_payload: { response_blocks: blocks } });
  return {
    campaign_panels: {
      revision: 41,
      player_control: { actors: [{ id: 'asha' }] },
      surfaces: [{ id: 'party', renderer: 'unit_list', data: {
        participants: [
          { id: 'bram', kind: 'character', data: { name: 'Bram', party_role: 'companion', class_id: 'wizard', level: 3 } },
          { id: 'asha', kind: 'character', data: { name: 'Asha', party_role: 'player_character', class_id: 'ranger', level: 4 } },
        ],
        entities: {} } }],
    },
    session_history_page: {
      next_before_sequence: null, latest_sequence: 4,
      messages: [
        { message_id: 'h1', sequence: 1, kind: 'canonical_reference', canonical_sequence: 11,
          content: { event_type: 'talk', safe_payload: { text: 'The road climbs into the hills.' } } },
        { message_id: 'h2', sequence: 2, kind: 'user', content: { text: 'I knock on the inn door.' } },
        { message_id: 'h3', sequence: 3, kind: 'canonical_reference', canonical_sequence: 12,
          content: { event_type: 'talk', safe_payload: {} } },
      ],
    },
    player_projection_page: [
      talk(11, [{ kind: 'narration', text: 'The road climbs into the hills.' }]),
      talk(12, [
        { kind: 'npc_dialogue', speaker_label: 'Unknown speaker', text: '"Burn it after reading," a voice whispers.' },
        { kind: 'narration', text: 'Rain hammers the shutters of the **Lantern Inn** as the stranger slides a sealed letter ' +
          'across the table.\nNo one else in the room seems to notice. The fire gutters.' },
        { kind: 'ooc', text: 'Roll Perception if you like.' },
      ]),
    ],
  };
}

test('Continue names the player character and where the story left off', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  const shots = process.env.SYLVIA_HOME_SCREENSHOTS;
  try {
    const { page, errors } = await openHome(browser, { width: 1400, height: 900 }, { recap: lanternRecap() });
    const card = page.locator('#home-recent');
    await page.locator('.home-recent-scene').waitFor();
    const scene = 'Rain hammers the shutters of the Lantern Inn as the stranger slides a sealed letter across the table.';
    assert.equal(await card.locator('.home-recent-character').innerText(), 'Asha · Ranger · Level 4',
      'the character the player controls, not the companion listed first');
    assert.equal(await card.locator('.home-recent-scene').innerText(), scene,
      'the first sentence of the newest narration, as the story renders it');
    const words = await card.innerText();
    for (const hidden of ['Unknown speaker', 'Burn it', 'voice whispers', 'Perception', 'climbs into the hills', '**'])
      assert.doesNotMatch(words, new RegExp(hidden.replace(/[*]/g, '\\$&')), `the card leaves out "${hidden}"`);
    if (shots) {
      fs.mkdirSync(shots, { recursive: true });
      await page.screenshot({ path: path.join(shots, 'home-continue-recap.png') });
      await card.screenshot({ path: path.join(shots, 'home-continue-card.png') });
    }

    // The same reads give no second request while the campaign has not changed.
    const reads = await page.evaluate(() => window.recapReads.length);
    await page.evaluate(() => window.homeTest.renderHome());
    assert.equal(await page.evaluate(() => window.recapReads.length), reads, 'an unchanged campaign is not read again');

    // A newer turn changes the campaign's revision; the card follows the newest narration.
    await page.evaluate(() => {
      const { state } = window.homeTest;
      window.recapData.player_projection_page.push({ kind: 'talk', sequence: 13, provisional: false, text: '',
        safe_payload: { response_blocks: [{ kind: 'narration', text: 'Dawn finds you on the ferry. The river is wide.' }] } });
      window.recapData.session_history_page.messages.push({ message_id: 'h4', sequence: 4, kind: 'canonical_reference',
        canonical_sequence: 13, content: { event_type: 'talk', safe_payload: {} } });
      state.campaigns.find((c) => c.campaign_id === 'lantern').revision = 42;
      window.homeTest.renderHome();
    });
    await page.waitForFunction(() => document.querySelector('.home-recent-scene')?.textContent === 'Dawn finds you on the ferry.');

    // Continue still opens the campaign, and the story shows the same words.
    await page.locator('.home-continue').click();
    assert.deepEqual(await view(page), { view: 'session', campaign: 'lantern', session: 'lantern-gm' });
    await page.waitForFunction(() => /Dawn finds you on the ferry\. The river is wide\./.test(
      document.getElementById('chronology').textContent));
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('Continue without a recap: no story yet, a draft, and a failed read', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  const shots = process.env.SYLVIA_HOME_SCREENSHOTS;
  try {
    // No story yet: the opening has not been narrated, so only the character shows.
    const fresh = lanternRecap();
    fresh.session_history_page.messages = [];
    fresh.player_projection_page = [];
    const first = await openHome(browser, { width: 1400, height: 900 }, { recap: fresh });
    await first.page.locator('.home-recent-character').waitFor();
    assert.equal(await first.page.locator('.home-recent-character').innerText(), 'Asha · Ranger · Level 4');
    assert.equal(await first.page.locator('.home-recent-scene').count(), 0, 'no scene before the story starts');

    // A draft has no party or story yet: nothing is read for it.
    await first.page.evaluate(() => {
      window.recapReads.length = 0;
      window.homeTest.state.campaigns.find((c) => c.campaign_id === 'draft').session_activity_ordinal = 99;
      window.homeTest.renderHome();
    });
    assert.equal(await first.page.locator('#home-recent-title').innerText(), 'New Campaign');
    assert.equal(await first.page.locator('.home-recent-recap').count(), 0);
    assert.deepEqual(await first.page.evaluate(() => window.recapReads), [], 'a draft is not read');
    assert.deepEqual(first.errors, []);
    await first.page.close();

    // A failed read leaves the card as it was, and Continue still works.
    const failed = lanternRecap();
    failed.fail = true;
    const second = await openHome(browser, { width: 1400, height: 900 }, { recap: failed });
    await second.page.waitForFunction(() => window.recapReads.length >= 2);
    await second.page.waitForTimeout(100);
    assert.equal(await second.page.locator('.home-recent-recap').count(), 0);
    if (shots) await second.page.locator('#home-recent').screenshot({ path: path.join(shots, 'home-continue-failed-read.png') });
    assert.equal(await second.page.locator('.home-continue').isEnabled(), true);
    await second.page.locator('.home-continue').click();
    assert.deepEqual(await view(second.page), { view: 'session', campaign: 'lantern', session: 'lantern-gm' });
    assert.deepEqual(second.errors, []);
  } finally { await browser.close(); }
});
