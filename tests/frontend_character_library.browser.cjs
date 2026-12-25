// A long list of characters in New Campaign: it scrolls, a box finds one, and a picture is asked for
// once it is in view. A short list stays as it was.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const TYPES = { '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.html': 'text/html' };

test('a long character list has a box to find one, and reads the pictures in view', async () => {
  const browser = await chromium.launch({
    headless: true,
    args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  try {
    const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.route('https://sylvia-library.test/**', async (route) => {
      const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
      const file = path.join(frontend, name);
      if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
      const body = frontendFile(name, {
        init: false,
        expose: { libraryTest: ['state', 'wireControls', 'renderNoRulesetPartyOptions'] },
      });
      await route.fulfill({ body, contentType: TYPES[path.extname(name)] });
    });
    await page.goto('https://sylvia-library.test/');
    const draw = (count) =>
      page.evaluate((many) => {
        const { state, renderNoRulesetPartyOptions } = window.libraryTest;
        state.campaignCreationCatalog = Array.from({ length: many }, (_, index) => ({
          kind: 'character_profile',
          id: `card-${index}`,
          name: index === 1500 ? 'Tamsin Rook' : `Traveller ${index}`,
          summary: index === 1500 ? 'Keeps the ferry.' : 'Walks the marsh road.',
          portrait: `imported-${index}`,
        }));
        renderNoRulesetPartyOptions();
      }, count);
    await page.evaluate(() => {
      const { state, wireControls } = window.libraryTest;
      window.asked = [];
      const canvas = document.createElement('canvas');
      canvas.width = canvas.height = 40;
      const pen = canvas.getContext('2d');
      pen.fillStyle = '#3f7d6e';
      pen.fillRect(0, 0, 40, 40);
      const image = canvas.toDataURL('image/png');
      state.bridge = {
        portrait_image: async (art) => {
          window.asked.push(art);
          return { art_id: art, image };
        },
      };
      wireControls();
      document.getElementById('connecting-overlay').style.display = 'none';
      const party = document.getElementById('no-ruleset-party');
      party.hidden = false;
      document.body.append(party);
    });

    const choices = page.locator('#no-ruleset-companions .companion-choice');
    const find = page.getByRole('searchbox', { name: 'Find a character' });
    await draw(12);
    assert.equal(await find.count(), 0, 'a short list has no box');

    await draw(2000);
    assert.equal(await choices.count(), 2000);
    await page.waitForFunction(() => window.asked.length > 0);
    await page.waitForTimeout(200);
    const asked = await page.evaluate(() => window.asked.length);
    assert.ok(asked < 60, `only the pictures in view are read, not ${asked}`);
    const list = await page.locator('#no-ruleset-companions').boundingBox();
    assert.ok(list.height <= 361, 'the list scrolls');

    await choices.first().locator('input').check();
    await find.fill('tamsin FERRY');
    const shown = choices.filter({ visible: true }).locator('strong');
    assert.deepEqual(await shown.allInnerTexts(), ['Traveller 0', 'Tamsin Rook'], 'the ticked one stays in sight');
    await page.waitForFunction(() => window.asked.includes('imported-1500'));
    await choices.filter({ hasText: 'Tamsin Rook' }).locator('input').check();
    await choices.filter({ hasText: 'Tamsin Rook' }).locator('.actor-portrait').waitFor();
    if (process.env.SYLVIA_QA_SCREENSHOTS) {
      fs.mkdirSync(process.env.SYLVIA_QA_SCREENSHOTS, { recursive: true });
      await page
        .locator('#no-ruleset-party')
        .screenshot({ path: path.join(process.env.SYLVIA_QA_SCREENSHOTS, 'find-a-character.png') });
    }
    await find.fill('nobody here');
    await page.getByText('No character matches.').waitFor();
    assert.equal(await shown.count(), 2, 'both chosen characters stay');
    await choices.filter({ hasText: 'Tamsin Rook' }).locator('input').uncheck();
    await choices.first().locator('input').uncheck();
    // The character the player plays isn't offered as a companion, so she isn't found there either.
    await find.fill('tamsin');
    assert.equal(await page.getByText('No character matches.').isVisible(), false);
    await page.locator('#no-ruleset-player').selectOption('card-1500');
    await page.getByText('No character matches.').waitFor();
    assert.equal(await shown.count(), 0);
    await page.locator('#no-ruleset-player').selectOption('card-3');
    assert.deepEqual(await shown.allInnerTexts(), ['Tamsin Rook']);
    await page.locator('#no-ruleset-player').selectOption('');
    await find.fill('');
    assert.equal(await choices.filter({ visible: true }).count(), 2000);

    await draw(3);
    assert.equal(await find.isVisible(), false);
    assert.equal(await choices.filter({ visible: true }).count(), 3);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
