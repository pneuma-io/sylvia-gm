// Shipped Interview controls, with a synthetic bridge. Optional owner-exported choices support evidence.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const authored = JSON.parse(fs.readFileSync(path.join(__dirname,
  '../app-data/campaign/srd-starters.json'), 'utf8'));
const options = process.env.SYLVIA_STARTER_OPTIONS
  ? JSON.parse(fs.readFileSync(process.env.SYLVIA_STARTER_OPTIONS, 'utf8'))
  : { starting_party: { format_version: 1, player_character: { mode: 'compatible' },
    required_companions: [], custom_companions: { minimum: 0, maximum: 0 } },
  player_archetypes: authored.map(row => ({ id: `fixture-${row.id}`, name: row.participant.name,
    summary: row.summary, reusable: true, builtin_starter: true, campaign_ready: true,
    content_sha256: '1'.repeat(64), starter_preview: { authored_profile: row.authored_profile,
      participant: row.participant, entity_state: { ...row.entity_state, armor_class: 12, speed: 30 } } })),
  companions: [] };
// The Ruleset's names for two carried things: one plain, one that says where the count goes.
const rules = { kind: 'ruleset', id: 'rules', selection_id: 'rules',
  item_names: { rope: 'Hempen Rope', silver: '{count} silver marks' } };
const counted = { ...options,
  player_archetypes: options.player_archetypes.map((row, index) => index ? row : { ...row, starter_preview: {
    ...row.starter_preview, entity_state: { ...row.starter_preview.entity_state,
      inventory: ['rope', 'silver', 'odd_charm', 'torch'], inventory_quantities: { rope: 1, silver: 18, torch: 5 } } } }) };

for (const width of [1280, 640]) test(`Starter chooser, preview and editable copy at ${width}px`, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const page = await browser.newPage({ viewport: { width, height: 900 } });
    loadTolerant(page);
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.route('https://sylvia-starter.test/**', async route => {
      const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
      const file = path.resolve(frontend, name);
      if (!file.startsWith(frontend + path.sep) || !fs.existsSync(file)) return route.abort();
      const body = frontendFile(name, { init: false, expose: {
        starterQA: ['state', 'renderCampaignPartyOptions', 'initStarterCharacterControls', 'createHostBridge'] } });
      await route.fulfill({ body, contentType: name.endsWith('.js') ? 'text/javascript' :
        name.endsWith('.css') ? 'text/css' : name.endsWith('.png') ? 'image/png' : 'text/html' });
    });
    await page.goto('https://sylvia-starter.test/');
    await page.evaluate((options) => {
      const { state, renderCampaignPartyOptions, initStarterCharacterControls, createHostBridge } = window.starterQA;
      document.getElementById('connecting-overlay').style.display = 'none';
      document.getElementById('session-frame').style.display = 'flex';
      document.getElementById('home-view').hidden = true;
      document.getElementById('chronology').innerHTML = '';
      const panel = document.getElementById('construction-panel');
      panel.hidden = false;
      panel.classList.add('guided-construction');
      document.getElementById('chronology').appendChild(panel);
      for (const section of panel.querySelectorAll('[data-construction-step]')) {
        section.hidden = section.id !== 'rift-construction-fields';
      }
      state.activeSessionId = 'starter-interview'; state.activeCampaignId = 'starter-campaign';
      state.view = 'session'; state.activeSessionRole = 'builder';
      state.constructionDraftId = 'starter-campaign'; state.constructionRevision = 4;
      window.launches = [];
      window.__TAURI__ = { core: { invoke: (method, request) => {
        if (method === 'start_guided_creation_subflow') window.launches.push(request);
        return new Promise(() => {}); // The real owner/Builder route has separate Python proof.
      } } };
      state.bridge = createHostBridge();
      renderCampaignPartyOptions(options);
      initStarterCharacterControls();
    }, options);
    const chooser = page.locator('#rift-archetype');
    assert.equal(await chooser.inputValue(), '');
    assert.equal(await page.locator('#starter-character-preview').isVisible(), false);
    assert.equal(await page.getByRole('button', { name: 'Create New Player Character', exact: true }).isVisible(), true);
    const rows = options.player_archetypes.filter(row => row.builtin_starter);
    assert.equal(rows.length, 12);
    for (const row of rows) {
      await chooser.selectOption(row.id);
      assert.match(await page.locator('#starter-character-heading').textContent(), /Level 1/);
      assert.match(await page.locator('#starter-character-heading').textContent(), new RegExp(row.name));
      assert.equal(await page.locator('#starter-character-profile').textContent(), row.starter_preview.authored_profile);
      const details = await page.locator('#starter-character-data').textContent();
      assert.match(details, /Ability scores:/);
      assert.match(details, /Equipment:/);
      assert.match(details, /Spells:/);
      assert.doesNotMatch(details, /entity_state|weapon_sets|resource_maxima/);
      assert.equal(await page.locator('#delete-reusable-player-btn').isVisible(), false);
    }
    await page.evaluate(({ options, rules }) => {
      const { state, renderCampaignPartyOptions } = window.starterQA;
      state.campaignCreationCatalog = [rules];
      document.getElementById('construction-package').add(new Option('Rules', 'rules', true, true));
      renderCampaignPartyOptions(options);
    }, { options: counted, rules });
    await chooser.selectOption(rows[0].id);
    assert.match(await page.locator('#starter-character-data').textContent(),
      /Equipment: Hempen Rope, 18 silver marks, Odd Charm, Torch × 5\n/);
    // A Ruleset that declares no names still shows a readable pack.
    await page.evaluate((options) => {
      window.starterQA.state.campaignCreationCatalog = [{ kind: 'ruleset', id: 'rules', selection_id: 'rules' }];
      window.starterQA.renderCampaignPartyOptions(options);
    }, counted);
    await chooser.selectOption(rows[0].id);
    assert.match(await page.locator('#starter-character-data').textContent(),
      /Equipment: Rope, Silver × 18, Odd Charm, Torch × 5\n/);
    await page.getByText('Character preview', { exact: true }).click();
    assert.equal(await page.locator('#starter-character-profile').isVisible(), true);
    assert.equal(await page.locator('body').evaluate(el => el.scrollWidth > innerWidth), false);
    if (process.env.SYLVIA_STARTER_SCREENSHOTS) {
      fs.mkdirSync(process.env.SYLVIA_STARTER_SCREENSHOTS, { recursive: true });
      await page.screenshot({ path: path.join(process.env.SYLVIA_STARTER_SCREENSHOTS,
        `starter-preview-${width}.png`), fullPage: true });
    }
    await page.getByRole('button', { name: 'Edit a copy in Builder', exact: true }).click();
    const launches = await page.evaluate(() => window.launches);
    assert.equal(launches.length, 1);
    assert.equal(launches[0].purpose, 'player_character');
    assert.equal(launches[0].characterArtifactId, rows[0].id);
    assert.equal(launches[0].characterArtifactSha256, rows[0].content_sha256);
    assert.equal(launches[0].visibleAnswer, `Edit a copy of ${rows[0].name}`);
    await page.evaluate((options) => {
      const fixed = { id: 'required-protagonist', name: 'Required protagonist', summary: 'Fixed by Plan',
        campaign_ready: true, source_ref: { id: 'required-protagonist', path: 'characters/fixed.json' } };
      window.starterQA.renderCampaignPartyOptions({ ...options,
        player_archetypes: [...options.player_archetypes, fixed],
        starting_party: { ...options.starting_party, player_character: {
          mode: 'fixed', character: fixed.source_ref,
        } },
      });
    }, options);
    assert.equal(await chooser.inputValue(), 'required-protagonist');
    assert.equal(await chooser.isDisabled(), true);
    assert.equal(await page.locator('#starter-character-preview').isVisible(), false);
    assert.equal(await page.locator('#rift-create-player').isVisible(), false);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

// A Plan that needs companions offers the starters as companions too. The chosen Player
// Character's companion form is not shown (the [hidden] label really disappears under the page's
// CSS), and comes back when another Player Character is chosen.
test('The chosen starter is not shown again as a companion', async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
    loadTolerant(page);
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.route('https://sylvia-starter.test/**', async route => {
      const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
      const file = path.resolve(frontend, name);
      if (!file.startsWith(frontend + path.sep) || !fs.existsSync(file)) return route.abort();
      const body = frontendFile(name, { init: false, expose: {
        starterQA: ['state', 'renderCampaignPartyOptions', 'applyStartingPartyPolicy'] } });
      await route.fulfill({ body, contentType: name.endsWith('.js') ? 'text/javascript' :
        name.endsWith('.css') ? 'text/css' : name.endsWith('.png') ? 'image/png' : 'text/html' });
    });
    await page.goto('https://sylvia-starter.test/');
    const starters = authored.slice(0, 3).map(row => ({ id: `fixture-${row.id}`, name: row.participant.name,
      summary: row.summary, reusable: true, builtin_starter: true, campaign_ready: true,
      content_sha256: '1'.repeat(64) }));
    const companions = starters.map(row => ({ ...row, id: `${row.id}-companion`, kind: 'companion',
      starter_player_character_id: row.id }));
    await page.evaluate(({ starters, companions }) => {
      const { state, renderCampaignPartyOptions } = window.starterQA;
      document.getElementById('connecting-overlay').style.display = 'none';
      document.getElementById('session-frame').style.display = 'flex';
      document.getElementById('home-view').hidden = true;
      const panel = document.getElementById('construction-panel');
      panel.hidden = false;
      document.getElementById('chronology').appendChild(panel);
      for (const section of panel.querySelectorAll('[data-construction-step]')) {
        section.hidden = section.id !== 'rift-construction-fields';
      }
      state.view = 'session';
      renderCampaignPartyOptions({ starting_party: { format_version: 1, player_character: { mode: 'compatible' },
        required_companions: [], custom_companions: { minimum: 1, maximum: 5 } },
      player_archetypes: starters, companions });
    }, { starters, companions });
    const choice = id => page.locator(`#rift-companions label:has(input[value="${id}"])`);
    const shown = async () => {
      const result = [];
      for (const row of companions) result.push(await choice(row.id).isVisible());
      return result;
    };
    assert.deepEqual(await shown(), [true, true, true]);
    assert.equal(await page.locator('[data-delete-reusable-companion]').count(), 0);
    for (const [index, starter] of starters.entries()) {
      await page.locator('#rift-archetype').selectOption(starter.id);
      await page.evaluate(() => window.starterQA.applyStartingPartyPolicy());
      assert.deepEqual(await shown(), companions.map((_, other) => other !== index));
    }
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});
