const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { APP_PARTS, frontendFile } = require('./frontend_sources.cjs');

const SHA = 'a'.repeat(64);
const PARTS = ['app.html', ...APP_PARTS, 'app.css', 'panel-workspace.js', 'shot-playback.js', 'panel-host.js',
  'campaign-plan-browser.js', 'assets/sylvia-portrait.png'];

async function withPage(run) {
  const browser = await chromium.launch({
    headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
    args: ['--disable-gpu'],
  });
  try {
    const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.route('https://sylvia-lore.test/**', async (route) => {
      const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
      if (!PARTS.includes(name)) return route.abort();
      const body = frontendFile(name, {
        init: false,
        expose: {
          loreTest: ['state', 'wireControls', 'openSettings', 'showConstructionPanel', 'showConstructionStepId',
            'constructionStepAnswer', 'constructionReviewText', 'restoreConstructionAnswer', 'updateNoRulesetParty',
            'renderCampaignPartyOptions'],
        },
      });
      const type = name.endsWith('.js') ? 'text/javascript' : name.endsWith('.css') ? 'text/css'
        : name.endsWith('.png') ? 'image/png' : 'text/html';
      await route.fulfill({ body, contentType: type });
    });
    await page.goto('https://sylvia-lore.test/');
    await page.evaluate((sha) => {
      const { state, wireControls } = window.loreTest;
      wireControls();
      document.getElementById('connecting-overlay').style.display = 'none';
      window.calls = [];
      window.library = [
        { kind: 'lorebook', id: 'lorebook-ferry', name: 'Saltmarsh Ferry', title: 'Saltmarsh Ferry', summary: '',
          content_sha256: sha, entry_count: 3, always_on_count: 1, off_count: 1, reusable: true },
        { kind: 'lorebook', id: 'lorebook-tide', name: 'Tide <b>Tables</b>', title: 'Tide', summary: '',
          content_sha256: 'b'.repeat(64), entry_count: 1, always_on_count: 0, off_count: 0, reusable: true },
        { kind: 'character_profile', id: 'mira', name: 'Mira', content_sha256: 'c'.repeat(64),
          lorebook_entry_count: 4, linked_lorebook: 'saltmarsh ferry' },
        { kind: 'character_profile', id: 'oren', name: 'Oren', content_sha256: 'd'.repeat(64),
          linked_lorebook: 'Old Harbour' },
      ];
      state.bridge = {
        campaign_creation_catalog: async () => window.library,
        delete_reusable_library_entry: async (entry) => {
          window.calls.push(entry);
          window.library = window.library.filter((item) => item.id !== entry.artifact_id);
          return { deleted: true };
        },
        saved_lorebook: async (id, digest) => {
          window.calls.push([id, digest]);
          return { entries: [
            { title: 'The bell', text: '<i>It rings</i>\nat low tide.', keywords: ['bell', 'tide'], on: true, always_on: true },
            { title: 'Toll', text: 'Two coins.', keywords: [], on: false, always_on: false },
          ] };
        },
        preview_character_card_file: async () => ({
          status: 'preview', kind: 'lorebook', source_sha256: sha, name: 'New Lore', summary: 'About the marsh.',
          entries: [{ title: '<b>Bell</b>', on: true, always_on: true }, { title: 'Toll', on: false, always_on: false }],
          always_on_count: 20, always_on_with_room: 16, off_count: 1, patterns: ['/tid(e|al)/i'],
          left_out: ['Entry "3" (no text)'], warnings: [],
        }),
        confirm_character_card_import: async (...chosen) => {
          window.calls.push(chosen);
          return { status: 'imported', lorebook: { id: 'lorebook-new', name: chosen[3] } };
        },
      };
    }, SHA);
    await run(page);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
}

test('a lorebook file is previewed as text, named by the player and saved under that name', async () => {
  await withPage(async (page) => {
    await page.evaluate(() => window.loreTest.openSettings('packages'));
    await page.locator('#import-character-card-btn').click();
    await page.locator('#lorebook-preview').waitFor();
    assert.equal(await page.locator('#character-card-preview').isVisible(), false);
    assert.equal(await page.locator('#lorebook-preview-name').inputValue(), 'New Lore');
    assert.equal(await page.locator('#lorebook-preview-counts').innerText(), '2 entries · 20 always on · 1 off');
    assert.match(await page.locator('#lorebook-preview-room').innerText(), /^16 of the 20 entries always on fit into every turn/);
    assert.equal(await page.locator('#lorebook-preview-patterns').innerText(), 'Trigger patterns not used: /tid(e|al)/i.');
    assert.equal(await page.locator('#lorebook-preview-left-out').innerText(), 'Left out: Entry "3" (no text).');
    await page.locator('#lorebook-preview-details > summary').click();
    assert.deepEqual(await page.locator('#lorebook-preview-entries li').allInnerTexts(), ['<b>Bell</b> Always on', 'Toll Off']);
    for (const width of [1280, 390]) {
      await page.setViewportSize({ width, height: 900 });
      const size = await page.locator('#lorebook-preview').evaluate((el) => [el.scrollWidth, el.clientWidth]);
      assert(size[0] <= size[1] + 1, `the preview overflows at ${width}`);
    }
    await page.locator('#lorebook-preview-name').fill('  ');
    await page.locator('#confirm-lorebook-btn').click();
    assert.equal(await page.locator('#character-card-outcome').innerText(), 'Give this lorebook a name.');
    assert.deepEqual(await page.evaluate(() => window.calls), []);
    await page.locator('#lorebook-preview-name').fill('Marsh Lore');
    await page.locator('#confirm-lorebook-btn').click();
    await page.locator('#lorebook-preview').waitFor({ state: 'hidden' });
    assert.deepEqual(await page.evaluate(() => window.calls), [[SHA, null, undefined, 'Marsh Lore']]);
    assert.match(await page.locator('#character-card-outcome').innerText(), /^Saved Marsh Lore\./);
  });
});

test('a saved lorebook opens to read and is deleted only after the question', async () => {
  await withPage(async (page) => {
    await page.evaluate(() => window.loreTest.openSettings('packages'));
    await page.locator('#lorebook-library').waitFor();
    const rows = page.locator('#lorebook-library-list > li');
    assert.deepEqual(await rows.locator('.lorebook-row strong').allInnerTexts(), ['Saltmarsh Ferry', 'Tide <b>Tables</b>']);
    assert.equal(await rows.first().locator('.lorebook-row small').innerText(), '3 entries · 1 always on · 1 off');
    await rows.first().getByRole('button', { name: 'Open' }).click();
    const entries = rows.first().locator('details');
    await entries.first().waitFor();
    assert.deepEqual(await entries.locator('summary').allInnerTexts(), ['The bell · Always on', 'Toll · Off']);
    await entries.first().locator('summary').click();
    assert.equal(await entries.first().locator('p').innerText(), '<i>It rings</i>\nat low tide.');
    assert.equal(await entries.first().locator('small').innerText(), 'Keywords: bell, tide');
    await rows.first().getByRole('button', { name: 'Close' }).click();
    assert.equal(await entries.first().isVisible(), false);
    assert.deepEqual(await page.evaluate(() => window.calls), [['lorebook-ferry', SHA]]);
    await rows.nth(1).getByRole('button', { name: 'Delete' }).click();
    await page.getByRole('dialog').filter({ hasText: 'Campaigns that already use it keep its entries.' })
      .getByRole('button', { name: 'Delete' }).click();
    await page.waitForFunction(() => window.calls.length === 2);
    assert.deepEqual(await page.evaluate(() => window.calls[1]), {
      kind: 'lorebook', artifact_id: 'lorebook-tide', expected_content_sha256: 'b'.repeat(64),
      confirmation: 'permanently delete lorebook-tide',
    });
    await page.waitForFunction(() => document.querySelectorAll('#lorebook-library-list > li').length === 1);
  });
});

test('a No Ruleset party brings its own lorebook, and the choice is kept with the party answer', async () => {
  await withPage(async (page) => {
    const offered = () => page.locator('#campaign-lorebook-choices label').evaluateAll((rows) =>
      rows.map((row) => [row.querySelector('strong').textContent, row.querySelector('small').textContent, row.querySelector('input').checked]));
    await page.evaluate(async () => {
      const { state, showConstructionPanel, showConstructionStepId } = window.loreTest;
      document.getElementById('session-frame').style.display = 'flex';
      Object.assign(state, { activeCampaignId: 'synthetic', activeSessionId: 'interview', activeSessionRole: 'builder', view: 'session' });
      await showConstructionPanel();
      document.getElementById('construction-package').value = '';
      showConstructionStepId('participants');
    });
    assert.deepEqual(await offered(), [
      ['Saltmarsh Ferry', '3 entries · 1 always on · 1 off', false],
      ['Tide <b>Tables</b>', '1 entry', false],
    ]);
    const answer = () => page.evaluate(() => window.loreTest.constructionStepAnswer('participants'));
    await page.locator('#no-ruleset-player').selectOption('oren');
    assert.equal(await page.locator('#campaign-lorebooks-missing').innerText(),
      'Oren uses “Old Harbour”. Import that lorebook to choose it here.');
    // With nothing chosen the answer is what it was before there were lorebooks.
    assert.deepEqual(await answer(), {
      visible: 'Oren; 0 companions',
      value: { player_character_id: 'oren', player_character: null, companion_ids: [] },
    });
    await page.locator('#no-ruleset-player').selectOption('mira');
    assert.equal(await page.locator('#campaign-lorebooks-missing').isVisible(), false);
    assert.deepEqual(await offered(), [
      ['Mira’s lorebook', '4 entries · Came with this character card', true],
      ['Saltmarsh Ferry', '3 entries · 1 always on · 1 off · Mira uses this lorebook', false],
      ['Tide <b>Tables</b>', '1 entry', false],
    ]);
    await page.locator('#campaign-lorebook-choices label').nth(1).click();
    assert.match(await page.evaluate(() => window.loreTest.constructionReviewText()),
      /Lorebooks: Mira’s lorebook, Saltmarsh Ferry/);
    // The Start says so when everything offered is left unticked, and nothing when there was none to offer.
    const forStart = () => page.evaluate(() => window.SylviaLorebooks.campaignLorebooks());
    assert.equal((await forStart()).length, 2);
    for (const index of [0, 1]) await page.locator('#campaign-lorebook-choices label').nth(index).click();
    assert.deepEqual(await forStart(), []);
    for (const index of [0, 1]) await page.locator('#campaign-lorebook-choices label').nth(index).click();
    await page.locator('#campaign-lorebook-choices label').first().click();
    const saved = await answer();
    assert.equal(saved.visible, 'Mira; 0 companions; 1 lorebook');
    assert.deepEqual(saved.value.lorebooks, [{ lorebook_id: 'lorebook-ferry', content_sha256: SHA }]);
    // A resumed Interview shows the same ticks, the unticked one included.
    await page.evaluate(async (value) => {
      const { restoreConstructionAnswer, showConstructionPanel } = window.loreTest;
      await showConstructionPanel();
      document.getElementById('construction-package').value = '';
      restoreConstructionAnswer('participants', { text: '', interview_value: value });
    }, saved.value);
    assert.deepEqual((await offered()).map((row) => row[2]), [false, true, false]);
    const output = process.env.SYLVIA_QA_SCREENSHOTS;
    if (output) {
      fs.mkdirSync(output, { recursive: true });
      await page.locator('#construction-panel').screenshot({ path: path.join(output, 'new-campaign-lorebooks.png') });
    }
    await page.evaluate(async () => {
      window.library = window.library.filter((item) => item.id === 'oren');
      await window.loreTest.showConstructionPanel();
      document.getElementById('construction-package').value = '';
      window.loreTest.showConstructionStepId('participants');
    });
    assert.deepEqual(await offered(), []);
    assert.equal(await forStart(), null);
  });
});

test('a ruleset party member brings the lorebook of the character card they were made from', async () => {
  await withPage(async (page) => {
    const names = await page.evaluate(async () => {
      const { state, showConstructionPanel, renderCampaignPartyOptions } = window.loreTest;
      Object.assign(state, { activeCampaignId: 'synthetic', activeSessionId: 'interview', activeSessionRole: 'builder', view: 'session' });
      window.library.push({ kind: 'ruleset', id: 'test.rules', version: '1', selection_id: 'test.rules', title: 'Test Rules', compatible_settings: [] });
      await showConstructionPanel();
      document.getElementById('construction-package').value = 'test.rules';
      renderCampaignPartyOptions({
        player_archetypes: [{ id: 'mira-ranger', name: 'Mira', summary: '', source_profile: { artifact_id: 'mira', name: 'Mira', content_sha256: 'c'.repeat(64) } }],
        companions: [],
      }, { archetype_id: 'mira-ranger', companion_ids: [] });
      return window.loreTest.constructionStepAnswer('participants').value;
    });
    assert.deepEqual(names.lorebooks, [{ character_id: 'mira', content_sha256: 'c'.repeat(64) }]);
    assert.equal(names.archetype_id, 'mira-ranger');
  });
});
