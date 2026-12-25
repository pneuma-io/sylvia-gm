// Bringing lorebooks in from other apps, in the real app: a lorebook file is looked over, saved,
// read and deleted in Settings; a character brings her own; both are offered with the party for a
// ruleset campaign and a No Ruleset one, which is then played. Real rendered UI, the Rust host and
// owner, and a stand-in model. Every file is made here, in this test's own words.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { chromium } = require('playwright');

const origin = process.env.SYLVIA_TEST_WEBUI_ORIGIN;
const shots = process.env.SYLVIA_WEBUI_QA_OUTPUT;
const KEY = 'sk-test-0123456789abcdefghijklmnopqrstuvwxyz';
const BELL = 'The drowned bell on the marsh rings by itself before a flood.';
const TOLL = 'Old ferrymen take two copper coins, never three.';

const saltmarsh = {
  name: 'Saltmarsh Ferry',
  description: 'What the ferry folk know.',
  api_key: KEY,
  entries: {
    0: { uid: 0, key: ['bell', 'flood'], comment: 'The drowned bell', content: BELL, constant: true },
    1: { uid: 1, key: ['toll', '/coins?/i'], comment: 'The toll', content: TOLL },
    2: { uid: 2, key: ['heron'], comment: 'The grey heron', content: 'The heron is only a heron.', disable: true },
    3: { uid: 3, key: ['empty'], comment: 'Nothing yet', content: '' },
  },
};
const card = (/** @type {string} */ name, /** @type {object} */ more) => ({
  spec: 'chara_card_v2',
  spec_version: '2.0',
  data: { name, ...more },
});

/** @param {import('playwright').Page} page @param {string} name */
async function shot(page, name) {
  if (!shots) return;
  fs.mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: path.join(shots, `lorebooks-${name}.png`) });
}

/** Continue, then the next page of New Campaign. @param {import('playwright').Page} page */
async function next(page) {
  const before = await page.locator('#construction-progress').innerText();
  await page.locator('#construction-next-btn').click();
  await page.waitForFunction(
    (text) =>
      document.getElementById('construction-progress').textContent !== text &&
      document.getElementById('construction-status').textContent !== 'Saving…',
    before,
  );
}

/** Continue until the party step shows. @param {import('playwright').Page} page */
async function toParty(page) {
  for (let step = 0; step < 6; step += 1) {
    if (await page.locator('[data-step-id="participants"]').isVisible()) return;
    const name = page.locator('#construction-name');
    if ((await name.isVisible()) && !(await name.inputValue())) await name.fill('The Last Ferry');
    const plan = page.locator('[data-plan-choice]').first();
    if (await plan.isVisible()) await plan.click();
    await next(page);
  }
  assert.fail('the party step never came');
}

test('lorebooks from other apps are brought in, read, chosen with a party and played', async () => {
  const browser = await chromium.launch({
    headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
  page.setDefaultTimeout(30000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  try {
    await page.goto(origin + '/app.html');
    await page.locator('#home-view').waitFor({ state: 'visible' });
    await page.locator('#connecting-overlay').waitFor({ state: 'hidden' });
    await page.locator('#tutorial-welcome-explore').click();
    await page.locator('#tutorial-welcome').waitFor({ state: 'hidden' });

    const bringIn = async (/** @type {string} */ name, /** @type {object} */ content) => {
      await page.locator('#import-character-card-btn').click();
      const [chooser] = await Promise.all([
        page.waitForEvent('filechooser'),
        page.locator('#world-import-files').click(),
      ]);
      await chooser.setFiles({
        name,
        mimeType: 'application/json',
        buffer: Buffer.from(JSON.stringify(content)),
      });
      await details.waitFor();
    };
    const details = page.locator('.world-import-details');
    const save = async (/** @type {string} */ said) => {
      await page.locator('#world-import-bring-in').click();
      await page.getByText(said).waitFor();
      await page.locator('#world-import-done-close').click();
    };

    // One file opens at once: it says what comes over and what doesn't, and shows no key.
    await page.locator('#rail-settings-btn').click();
    await page.locator('[data-settings-tab="packages"]').first().click();
    await bringIn('Saltmarsh Ferry.json', saltmarsh);
    assert.equal(await page.locator('#world-import-name').inputValue(), 'Saltmarsh Ferry');
    const about = await details.innerText();
    assert.match(about, /3 entries · 1 always on · 1 off/);
    assert.match(about, /Left out: .*Nothing yet/);
    assert.match(about, /Trigger patterns not used: \/coins\?\/i/);
    await details.locator('summary').click();
    assert.deepEqual(await details.locator('li').allInnerTexts(), [
      'The drowned bell Always on',
      'The toll',
      'The grey heron Off',
    ]);
    assert.equal((await page.content()).includes(KEY), false);
    await shot(page, '1-details');
    await save('1 lorebook is in Sylvia.');

    // It is in the library, to read and to delete.
    const books = page.locator('#lorebook-library-list > li');
    await books.first().getByRole('button', { name: 'Open' }).click();
    await books.first().locator('details > summary').first().click();
    assert.equal(await books.first().locator('details p').first().innerText(), BELL);
    await page.locator('#lorebook-library').scrollIntoViewIfNeeded();
    await shot(page, '2-library');
    await bringIn('Spare.json', { name: 'Spare', entries: { 0: { uid: 0, key: ['x'], content: 'Spare words.' } } });
    await page.locator('#world-import-name').fill('Spare Notes');
    await save('1 lorebook is in Sylvia.');
    const spare = books.filter({ hasText: 'Spare Notes' });
    await spare.getByRole('button', { name: 'Delete' }).click();
    const question = page.getByRole('dialog').filter({ hasText: 'Campaigns that already use it keep its entries.' });
    await question.waitFor({ state: 'visible' });
    await shot(page, '3-delete');
    await question.getByRole('button', { name: 'Delete' }).click();
    await spare.waitFor({ state: 'detached' });
    assert.equal(await books.count(), 1);

    // A character with a lorebook of her own, who also names the one just saved.
    await bringIn(
      'Tamsin Rook.json',
      card('Tamsin Rook', {
        description: 'Tamsin keeps the last ferry on the Grey Water.',
        extensions: { world: 'Saltmarsh Ferry' },
        character_book: {
          name: 'Tamsin’s notes',
          entries: [
            { id: 1, keys: ['rope'], name: 'The spare rope', content: 'The spare rope is rotten.', enabled: true },
          ],
        },
      }),
    );
    await page.getByText('The lorebook inside comes too').waitFor();
    await shot(page, '4-character-with-lorebook');
    await save('1 character is in Sylvia.');
    await page.locator('#close-settings-btn').click();

    // A ruleset campaign offers the library's lorebook with its party.
    await page.locator('#home-new-campaign-btn').click();
    await page.locator('#construction-panel:not([hidden])').waitFor();
    const ruleset = page.locator('#construction-package');
    const srd = await ruleset.locator('option', { hasText: 'SRD' }).first().getAttribute('value');
    await ruleset.selectOption(srd);
    await toParty(page);
    const choices = page.locator('#campaign-lorebook-choices label');
    assert.deepEqual(await choices.locator('strong').allInnerTexts(), ['Saltmarsh Ferry']);
    assert.equal(await choices.locator('input').isChecked(), false);
    await page.locator('#campaign-lorebooks').scrollIntoViewIfNeeded();
    await shot(page, '5-ruleset-party');

    // A No Ruleset one, with her as a companion: hers is ticked, the one she uses comes next.
    await page.locator('#cancel-construction-btn').click();
    await page.locator('#home-new-campaign-btn').click();
    await ruleset.waitFor({ state: 'visible' });
    await ruleset.selectOption('');
    await next(page);
    await page.locator('#construction-template').selectOption('open-story');
    await toParty(page);
    await page.locator('#no-ruleset-player').selectOption('typed');
    await page.locator('#no-ruleset-player-name').fill('Wren');
    await page.locator('#no-ruleset-companions .companion-choice', { hasText: 'Tamsin Rook' }).locator('input').check();
    assert.deepEqual(await choices.locator('strong').allInnerTexts(), ['Tamsin Rook’s lorebook', 'Saltmarsh Ferry']);
    assert.match(await choices.nth(1).innerText(), /Tamsin Rook uses this lorebook/);
    assert.equal(await choices.nth(0).locator('input').isChecked(), true);
    await choices.nth(1).locator('input').check();
    await page.locator('#campaign-lorebooks').scrollIntoViewIfNeeded();
    await shot(page, '6-party');
    await page.setViewportSize({ width: 390, height: 844 });
    await page.locator('#campaign-lorebooks').scrollIntoViewIfNeeded();
    await shot(page, '7-party-phone');
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), 390);
    await page.setViewportSize({ width: 1280, height: 900 });
    while (!(await page.locator('[data-step-id="review"]').isVisible())) await next(page);
    assert.match(
      await page.locator('[data-step-id="review"]').innerText(),
      /Lorebooks: Tamsin Rook’s lorebook, Saltmarsh Ferry/,
    );
    await shot(page, '8-review');
    await page.locator('#begin-construction-btn').click();
    await page.locator('#chat-start-confirm').click();
    const input = page.locator('#player-input');
    const answered = (/** @type {string} */ text) =>
      page.waitForFunction(
        (answer) =>
          !document.getElementById('player-input').disabled &&
          document.getElementById('construction-panel').hidden !== false &&
          document.body.innerText.includes(answer),
        text,
        { timeout: 120000 },
      );
    await answered('The Game Master answers');
    await input.fill('I listen for the bell and count my coins for the toll.');
    await page.locator('#send-btn').click();
    await answered('The Game Master answers: I listen for the bell');
    // What the lorebook says is the Game Master's: no part of the page shows it to the player.
    const shown = await page.content();
    for (const secret of [BELL, TOLL, 'The spare rope is rotten.']) assert.equal(shown.includes(secret), false);
    await shot(page, '9-played');
    assert.deepEqual(errors, []);
  } catch (error) {
    await shot(page, 'failure');
    console.error(JSON.stringify({ errors, text: (await page.locator('body').innerText()).slice(0, 4000) }));
    throw error;
  } finally {
    await browser.close();
  }
});

test('a folder chosen in the browser is one list, and its other files stay in the browser', async () => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'sylvia-folder-'));
  const put = (/** @type {string} */ name, /** @type {string} */ content) => {
    fs.mkdirSync(path.dirname(path.join(folder, name)), { recursive: true });
    fs.writeFileSync(path.join(folder, name), content);
  };
  put('people/Hanna Reed.json', JSON.stringify(card('Hanna Reed', { description: 'Keeps the lamp at the ferry.' })));
  put('Night Tides.json', JSON.stringify({ ...saltmarsh, name: 'Night Tides' }));
  put('app/secrets.json', JSON.stringify({ api_key_other: KEY }));
  put('notes.txt', 'Nothing.');
  const browser = await chromium.launch({
    headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 900 } })).newPage();
  page.setDefaultTimeout(30000);
  try {
    await page.goto(origin + '/app.html');
    await page.locator('#connecting-overlay').waitFor({ state: 'hidden' });
    const welcome = page.locator('#tutorial-welcome-explore');
    if (await welcome.isVisible()) await welcome.click();
    await page.locator('#home-world-import-btn').click();
    await shot(page, '10-choose-folder');
    // The names of every file the page sends, one list for each request.
    await page.evaluate(() => {
      const seen = /** @type {any} */ (window);
      const send = window.fetch;
      seen.sentFiles = [];
      window.fetch = (address, options) => {
        const body = options?.body;
        if (body instanceof FormData)
          seen.sentFiles.push(body.getAll('file').map((file) => /** @type {File} */ (file).name));
        return send(address, options);
      };
    });
    const [chooser] = await Promise.all([
      page.waitForEvent('filechooser'),
      page.locator('#world-import-folder').click(),
    ]);
    await chooser.setFiles(folder);
    await page.locator('#world-import-review').waitFor();
    const rows = page.locator('#world-import-rows > li strong');
    assert.deepEqual(await rows.allTextContents(), ['Hanna Reed', 'Night Tides']);
    assert.match(await page.locator('#world-import-left').innerText(), /2 other files left alone/);
    await shot(page, '11-browser-folder');
    const sent = await page.evaluate(() => /** @type {any} */ (window).sentFiles);
    assert.deepEqual(sent.map((/** @type {string[]} */ names) => names.sort()), [['Hanna Reed.json', 'Night Tides.json']]);
    await page.locator('#world-import-bring-in').click();
    await page.getByText('1 character and 1 lorebook are in Sylvia.').waitFor();
    await shot(page, '12-browser-folder-done');
  } catch (error) {
    await shot(page, 'folder-failure');
    console.error(await page.locator('#world-import-dialog').innerText());
    throw error;
  } finally {
    await browser.close();
    fs.rmSync(folder, { recursive: true, force: true });
  }
});
