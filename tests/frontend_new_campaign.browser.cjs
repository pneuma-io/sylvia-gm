// New Campaign as a new player meets it, at the desktop size: Home, then each Interview page to
// Review, with the shipped Plan catalogue and built-in characters behind a scripted owner that
// keeps the owner's step order. Browser composition proof only, not the owner's own saves.
// SYLVIA_NEW_CAMPAIGN_SHOTS names a folder for a screenshot of each page.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const repository = path.resolve(__dirname, '..');
const shots = process.env.SYLVIA_NEW_CAMPAIGN_SHOTS || '';

const RULESET = { id: 'sylvia.srd-lite.bg3', version: '0.3.34', content_sha256: 'a'.repeat(64) };
const SETTING = { id: 'pneuma.severed-lands', version: '1.0.0', content_sha256: 'b'.repeat(64) };

// What the creation catalogue offers: SRD Lite with Severed Lands and the shipped Plans.
function catalog() {
  const plans = JSON.parse(fs.readFileSync(path.join(repository, 'campaign-plans/catalogue.json'), 'utf8'));
  return [
    { kind: 'ruleset', ...RULESET, selection_id: RULESET.id, title: 'SRD Lite',
      compatible_settings: [{ ...SETTING, candidate_id: 'severed-copy', ruleset: RULESET }] },
    { kind: 'campaign_setting', ...SETTING, title: 'Severed Lands' },
    ...plans.map((row) => ({ kind: 'campaign_plan', id: row.id, title: row.title, summary: row.pitch,
      content_sha256: 'c'.repeat(64), browsing: row, ruleset: RULESET, campaign_setting: SETTING,
      starting_party: { player_character: { mode: row.character_mode },
        required_companions: [], custom_companions: { minimum: 0, maximum: 2 } } })),
  ];
}

// The built-in characters as the party step lists them.
function partyOptions(planId) {
  const starters = JSON.parse(fs.readFileSync(path.join(repository, 'app-data/campaign/srd-starters.json'), 'utf8'));
  return { template_id: planId, description: 'Choose who goes.',
    starting_party: { player_character: { mode: 'compatible' }, required_companions: [],
      custom_companions: { minimum: 0, maximum: 2 } },
    player_archetypes: starters.map((row) => ({ id: `starter-${row.id}`, name: row.participant.name,
      summary: row.summary, reusable: true, builtin_starter: true, campaign_ready: true,
      content_sha256: '1'.repeat(64), starter_preview: { authored_profile: row.authored_profile,
        participant: row.participant, entity_state: { ...row.entity_state, armor_class: 12, speed: 30 } } })),
    companions: [] };
}

async function openHome(browser) {
  const page = await browser.newPage({ viewport: { width: 1920, height: 1032 } });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-new-campaign.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.join(frontend, name);
    if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
    const body = frontendFile(name, { init: false, expose: { newCampaignTest: ['state', 'wireControls', 'showHome'] } });
    await route.fulfill({ body, contentType: name.endsWith('.js') ? 'text/javascript' : name.endsWith('.css')
      ? 'text/css' : name.endsWith('.png') ? 'image/png' : 'text/html' });
  });
  await page.goto('https://sylvia-new-campaign.test/app.html');
  await page.evaluate(({ catalog, partyOptions }) => {
    const { state, wireControls, showHome } = window.newCampaignTest;
    localStorage.setItem('sylvia-gm-home-tutorial-v1', JSON.stringify({ status: 'completed', step: 0 }));
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    const order = ['ruleset', 'setting', 'plan', 'name', 'participants', 'boundaries_preferences',
      'specific_requests', 'review'];
    window.saved = [];
    let revision = 0;
    const interview = () => [{ message_id: 'state-0', sequence: 1, kind: 'evidence', content: {
      kind: 'campaign_interview_state', phase: 'draft', construction_revision: 0, current_step: 'ruleset',
      answers: {}, subflows: [] } }];
    const draftEntry = { campaign_id: 'draft-1', display_name: 'New campaign interview', lifecycle: 'active',
      availability: 'draft', revision: 0, ruleset_label: 'Not selected', campaign_setting_label: 'Not selected',
      sessions: [{ session_id: 'draft-1-interview', role: 'builder', status: 'active' }] };
    Object.assign(state, {
      campaigns: [], builderChats: [], campaignIndexStatus: 'ready',
      modelChoices: [{ provider_id: 'synthetic', provider_name: 'Synthetic', model_id: 'synthetic-model',
        model_name: 'Synthetic model', supported_reasoning_efforts: [], reasoning_mode_defaults: {} }],
      providerSettings: { default_model: { provider_id: 'synthetic', model_id: 'synthetic-model' } },
      bridge: {
        campaign_index: async () => state.campaigns,
        builder_chat_index: async () => [],
        ready_campaign_catalog: async () => [],
        snapshot: async (id) => ({ campaign_id: id, revision, lifecycle: 'active', writer: 'builder',
          display_name: draftEntry.display_name }),
        // A new Draft's history holds its Interview State, which opens the Interview.
        session_context: async () => ({ session: { session_id: 'draft-1-interview', role: 'builder',
          campaign_id: 'draft-1' }, messages: interview() }),
        session_history_page: async () => ({ messages: interview(), latest_sequence: 1 }),
        create_guided_campaign_draft: async () => {
          state.campaigns.push(draftEntry);
          return { campaign_id: 'draft-1', builder_session_id: 'draft-1-interview', construction_revision: 0 };
        },
        campaign_creation_catalog: async () => catalog,
        campaign_party_options: async (request) => partyOptions[request.plan_id] || null,
        advance_guided_campaign_draft: async (command) => {
          window.saved.push(command.current_step);
          if (command.current_step === 'name') draftEntry.display_name = command.answer.display_name;
          revision += 1;
          return { construction_revision: revision, current_step: order[order.indexOf(command.current_step) + 1],
            answer_message_id: `answer-${revision}` };
        },
        navigate_guided_campaign_draft: async (command) => {
          revision += 1;
          return { construction_revision: revision, current_step: command.target_step };
        },
      },
    });
    wireControls();
    showHome();
  }, { catalog: catalog(), partyOptions: Object.fromEntries(['last-cart-through'].map((id) => [id, partyOptions(id)])) });
  return { page, errors };
}

const launch = () => chromium.launch({ headless: true, args: ['--disable-gpu'],
  channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });

async function shot(page, name) {
  if (!shots) return;
  fs.mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: path.join(shots, `${name}.png`) });
}

const saved = (page) => page.evaluate(() => window.saved.slice());
const progress = (page) => page.locator('#construction-progress').innerText();
// Continue, then the next page. The party page keeps Continue disabled until a character is chosen.
async function next(page) {
  const before = await progress(page);
  await page.locator('#construction-next-btn').click();
  await page.waitForFunction((text) => document.getElementById('construction-progress').textContent !== text
    && document.getElementById('construction-status').textContent !== 'Saving…', before);
}

test('New Campaign reaches Review in five pages with SRD Lite chosen and the header following the answers',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await launch();
    try {
      const { page, errors } = await openHome(browser);
      await page.locator('#home-new-campaign-btn').click();
      await page.locator('#construction-panel:not([hidden])').waitFor();
      await page.waitForFunction(() => document.getElementById('construction-package').value !== '');

      // Page 1: the rules and the world, together, on a Ruleset that has adventures.
      assert.equal(await progress(page), 'Step 1 of 5');
      assert.equal(await page.locator('#construction-package').inputValue(), RULESET.id);
      assert.equal(await page.locator('#construction-setting').isVisible(), true, 'the Setting is on the first page');
      assert.equal(await page.locator('#construction-setting').inputValue(), SETTING.id);
      assert.equal(await page.locator('#construction-package option[value=""]').count(), 1,
        'No Ruleset is still offered');
      assert.equal(await page.locator('#session-subtitle').isVisible(), false, 'nothing is chosen yet');
      assert.equal(await page.locator('#construction-status').innerText(), 'Check the rules and world, then Continue.');
      assert.equal(await page.locator('#construction-back-btn').isVisible(), false);
      await shot(page, '1-rules-and-world');
      await next(page);
      assert.deepEqual(await saved(page), ['ruleset', 'setting'], 'one Continue saves both answers');

      // Page 2: the adventure and its name.
      assert.equal(await progress(page), 'Step 2 of 5');
      assert.equal(await page.locator('#session-subtitle').innerText(), 'SRD Lite · Severed Lands');
      await page.locator('[data-plan-choice="last-cart-through"]').click();
      assert.match(await page.locator('[data-plan-detail]').innerText(), /Your own character/);
      assert.equal(await page.locator('#construction-name').isVisible(), true, 'the name is on the adventure page');
      assert.equal(await page.locator('#construction-name').inputValue(), 'Last Cart Through');
      assert.equal(await page.locator('#export-campaign-plan-btn').isVisible(), false,
        'Plan export is not in a new player\'s way');
      // Negative: an empty name keeps the page, says why and saves nothing.
      await page.locator('#construction-name').fill('');
      await page.locator('#construction-next-btn').click();
      assert.equal(await page.locator('#construction-status').innerText(), 'Campaign name required');
      assert.equal(await progress(page), 'Step 2 of 5');
      assert.deepEqual(await saved(page), ['ruleset', 'setting']);
      await page.locator('#construction-name').fill('Last Cart Through');
      await shot(page, '2-adventure');
      await next(page);
      assert.deepEqual((await saved(page)).slice(2), ['plan', 'name']);

      // Page 3: the party. Continue waits for a character.
      assert.equal(await progress(page), 'Step 3 of 5');
      await page.waitForFunction(() => document.getElementById('rift-archetype').options.length > 1);
      assert.equal(await page.locator('#construction-next-btn').isDisabled(), true, 'a character is required');
      await page.locator('#rift-archetype').selectOption('starter-ranger');
      assert.equal(await page.locator('#construction-next-btn').isEnabled(), true);
      await shot(page, '3-party');
      await next(page);

      // Page 4: boundaries, preferences and requests, together.
      assert.equal(await progress(page), 'Step 4 of 5');
      assert.equal(await page.locator('#construction-boundaries').isVisible(), true);
      assert.equal(await page.locator('#construction-no-requests').isVisible(), true);
      assert.equal(await page.locator('#construction-no-requests').isChecked(), true);
      await page.locator('#construction-preferences').fill('Quick pacing, a bit of humour');
      await shot(page, '4-preferences');
      await next(page);
      assert.deepEqual((await saved(page)).slice(4), ['participants', 'boundaries_preferences', 'specific_requests']);

      // Page 5: review.
      assert.equal(await progress(page), 'Step 5 of 5');
      assert.equal(await page.locator('#begin-construction-btn').isVisible(), true);
      assert.equal(await page.locator('#begin-construction-btn').isEnabled(), true);
      assert.match(await page.locator('#construction-review').innerText(), /Player Character: Kest Wren/);
      await shot(page, '5-review');

      // Back goes a page at a time and keeps the answers.
      await page.locator('#construction-back-btn').click();
      await page.waitForFunction(() => document.getElementById('construction-progress').textContent === 'Step 4 of 5');
      assert.equal(await page.locator('#construction-preferences').inputValue(), 'Quick pacing, a bit of humour');
      await page.locator('#construction-back-btn').click();
      await page.waitForFunction(() => document.getElementById('construction-progress').textContent === 'Step 3 of 5');
      assert.equal(await page.locator('#rift-archetype').inputValue(), 'starter-ranger');
      assert.deepEqual(errors, []);
    } finally {
      await browser.close();
    }
  });
