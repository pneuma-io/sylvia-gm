// Bringing characters in from other apps, in the real app: a character file with its picture, a
// persona, a name-only file, a file holding a key and files Sylvia refuses; then a No Ruleset
// campaign played as the persona, where the imported companion speaks with her own picture; then she
// is deleted from the library and the campaign played on. Real rendered UI, the Rust host and owner,
// and a stand-in model whose call marker writes her line.
//
// Every file is made here: the pictures are drawn in the page and the words are this test's own.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const zlib = require('node:zlib');
const { chromium } = require('playwright');

const origin = process.env.SYLVIA_TEST_WEBUI_ORIGIN;
const shots = process.env.SYLVIA_WEBUI_QA_OUTPUT;
const KEY = 'sk-test-0123456789abcdefghijklmnopqrstuvwxyz';

/** A drawn head and shoulders as a PNG data address. @param {import('playwright').Page} page */
const drawn = (page, coat, hair, sky) =>
  page.evaluate(
    ([coat, hair, sky]) => {
      const canvas = document.createElement('canvas');
      canvas.width = 400;
      canvas.height = 600;
      const pen = canvas.getContext('2d');
      const light = pen.createLinearGradient(0, 0, 0, 600);
      light.addColorStop(0, sky);
      light.addColorStop(1, '#1b1f2a');
      pen.fillStyle = light;
      pen.fillRect(0, 0, 400, 600);
      const oval = (colour, x, y, w, h) => {
        pen.fillStyle = colour;
        pen.beginPath();
        pen.ellipse(x, y, w, h, 0, 0, Math.PI * 2);
        pen.fill();
      };
      oval(hair, 200, 190, 112, 135);
      oval(coat, 200, 560, 190, 230);
      oval('#d9a47c', 200, 330, 40, 60);
      oval('#ecbd95', 200, 205, 78, 100);
      oval(hair, 200, 118, 88, 42);
      oval('#22252e', 172, 205, 8, 10);
      oval('#22252e', 228, 205, 8, 10);
      oval('#a8604a', 200, 255, 20, 6);
      return canvas.toDataURL('image/png');
    },
    [coat, hair, sky],
  );

/** `picture` with a character card written in its hidden text, as character cards are shared. */
function cardPicture(/** @type {string} */ picture, /** @type {object} */ card) {
  const png = Buffer.from(picture.split(',')[1], 'base64');
  const text = `chara\0${Buffer.from(JSON.stringify(card)).toString('base64')}`;
  const body = Buffer.concat([Buffer.from('tEXt'), Buffer.from(text, 'latin1')]);
  const chunk = Buffer.alloc(body.length + 8);
  chunk.writeUInt32BE(body.length - 4, 0);
  body.copy(chunk, 4);
  chunk.writeUInt32BE(zlib.crc32(body), body.length + 4);
  // The first chunk (IHDR) ends 33 bytes in.
  return Buffer.concat([png.subarray(0, 33), chunk, png.subarray(33)]);
}

/** @param {string} name @param {object} more */
const card = (name, more) => ({ spec: 'chara_card_v2', spec_version: '2.0', data: { name, ...more } });

/** @param {import('playwright').Page} page @param {string} name */
async function shot(page, name) {
  if (!shots) return;
  fs.mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: path.join(shots, `imported-${name}.png`) });
}

/** Whether the face in `within` shows its picture, once drawn. @param {import('playwright').Page} page */
const pictured = (page, within) =>
  page.waitForFunction((where) => document.querySelector(where)?.querySelector('img')?.naturalWidth > 0, within);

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

test('characters and a persona from other apps are brought in and played with their own pictures', async () => {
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

    const tamsin = await drawn(page, '#2f6f73', '#7a3b1d', '#7fa8c9');
    const wren = await drawn(page, '#5b6472', '#26232b', '#c9a37f');
    const button = page.locator('#import-character-card-btn');
    const box = page.locator('#character-card-preview');
    const preview = async (/** @type {string} */ name, /** @type {Buffer | object} */ content) => {
      const [chooser] = await Promise.all([page.waitForEvent('filechooser'), button.click()]);
      await chooser.setFiles({
        name,
        mimeType: 'application/octet-stream',
        buffer: Buffer.isBuffer(content) ? content : Buffer.from(JSON.stringify(content)),
      });
    };
    const save = async (/** @type {string} */ said) => {
      await page.locator('#confirm-character-card-btn').click();
      await page.getByText(said).first().waitFor();
      await box.waitFor({ state: 'hidden' });
    };

    // A whole character with her picture.
    await page.locator('#rail-settings-btn').click();
    await page.locator('[data-settings-tab="packages"]').first().click();
    await preview(
      'Tamsin Rook.png',
      cardPicture(
        tamsin,
        card('Tamsin Rook', {
          description: 'Tamsin keeps the last ferry on the Grey Water.',
          personality: 'Patient, wry, slow to trust.',
          scenario: 'The ferry landing at dusk.',
          first_mes: 'You are the last one tonight, {{user}}.',
          mes_example: '<START>\n{{char}}: Mind the third plank.',
          extensions: { depth_prompt: { prompt: 'Tamsin never swims.', depth: 4, role: 'system' } },
        }),
      ),
    );
    await box.waitFor({ state: 'visible' });
    await box.scrollIntoViewIfNeeded();
    assert.match(await box.innerText(), /Tamsin Rook/);
    await pictured(page, '#character-card-preview .character-face');
    const note = page.locator('#character-card-preview-note-text');
    assert.equal(await note.inputValue(), 'Tamsin never swims.');
    await shot(page, '1-character');
    await note.fill('Tamsin never swims, and never says why.');
    await save('Saved Tamsin Rook');

    // The player's own persona.
    await preview('Wren.json', {
      type: 'marinara_persona',
      version: 1,
      data: { name: 'Wren', description: 'A courier with a limp.', personality: 'Stubborn.', avatar: wren },
    });
    await page.getByText('Wren — Your persona').waitFor();
    await box.scrollIntoViewIfNeeded();
    assert.equal(await note.isVisible(), false, 'this file has no note');
    await pictured(page, '#character-card-preview .character-face');
    await shot(page, '2-persona');
    await save('Saved Wren as your persona.');

    // Only a name: what is missing is said, and there is no picture to show.
    await preview('Old Bram.json', card('Old Bram', {}));
    await box.waitFor({ state: 'visible' });
    assert.match(await box.innerText(), /Not in this file: /);
    assert.equal(await page.locator('#character-card-preview-no-picture').isVisible(), true);
    await box.scrollIntoViewIfNeeded();
    await shot(page, '3-name-only');
    await save('Saved Old Bram');

    // A key in the file is never read in or shown.
    await preview('Corin.json', card('Corin', { description: 'Counts boats.', extensions: { api_key: KEY } }));
    await box.waitFor({ state: 'visible' });
    await box.scrollIntoViewIfNeeded();
    assert.match(await box.innerText(), /looks like a key or password\. Sylvia left it out/);
    assert.equal((await page.content()).includes(KEY), false);
    await shot(page, '4-key-left-out');
    await page.locator('#cancel-character-card-btn').click();
    await box.waitFor({ state: 'hidden' });

    // Files that aren't characters are refused in plain words, and nothing is saved.
    for (const [file, content] of /** @type {[string, Buffer | object][]} */ ([
      ['theme.json', { theme: 'Dusk', accent: '#7fa8c9' }],
      ['cut off.png', cardPicture(tamsin, card('Cut Off', {})).subarray(0, 90)],
    ])) {
      const refused = page.waitForResponse(
        (response) => response.request().method() === 'POST' && response.url().includes('/api/'),
      );
      await preview(file, content);
      await refused;
      await page.waitForTimeout(500);
      assert.equal(await box.isVisible(), false, `${file} offers nothing to save`);
      await shot(page, `5-refused-${path.parse(file).name.replace(' ', '-')}`);
    }

    await page.locator('#close-settings-btn').click();

    // Character chat offers her, and knows who the player is.
    await page.locator('#home-character-chat-btn').click();
    const chat = page.locator('#character-chat-dialog');
    await chat.waitFor({ state: 'visible' });
    await page.locator('#character-chat-card').selectOption({ label: 'Tamsin Rook' });
    await pictured(page, '#character-chat-dialog .character-face');
    assert.equal(await page.locator('#character-chat-user-name').inputValue(), 'Wren');
    assert.doesNotMatch(await chat.innerText(), /adaptation required/, "the importer's own note is not for a player");
    await shot(page, '6-character-chat');
    await page.locator('#character-chat-start').click();
    await page.locator('#character-chat-log').getByText('You are the last one tonight, Wren.').waitFor();
    assert.doesNotMatch(await chat.innerText(), /adaptation required/, 'nor once the chat has started');
    await page.locator('#character-chat-close').click();

    // A No Ruleset campaign, played as the persona with her as a companion.
    await page.locator('#home-new-campaign-btn').click();
    await page.locator('#construction-panel:not([hidden])').waitFor();
    await page.locator('#construction-package').selectOption('');
    await next(page);
    await page.locator('#construction-template').selectOption('open-story');
    await page.locator('#construction-name').fill('The Last Ferry');
    await next(page);
    const player = page.locator('#no-ruleset-player');
    await player.waitFor({ state: 'visible' });
    await player.selectOption({ label: 'Wren (you)' });
    await pictured(page, '#no-ruleset-player-card .character-face');
    const companion = page.locator('#no-ruleset-companions .companion-choice', { hasText: 'Tamsin Rook' });
    await companion.locator('input').check();
    await player.scrollIntoViewIfNeeded();
    await shot(page, '7-party');
    await next(page);
    await next(page);
    await shot(page, '8-review');
    await page.locator('#begin-construction-btn').click();
    await page.locator('#chat-start-confirm').click();
    const input = page.locator('#player-input');
    await page.waitForFunction(
      () =>
        !document.getElementById('player-input').disabled &&
        document.getElementById('construction-panel').hidden !== false &&
        document.body.innerText.includes('The Game Master answers'),
      null,
      { timeout: 120000 },
    );

    // She speaks: her line's box carries her picture.
    const line = {
      state_change: 'unchanged',
      state_change_summary: 'Tamsin greets Wren.',
      revised_player_facing_response: [
        { kind: 'narration', text: 'The ferry noses against the landing. Tamsin loops the rope without looking up.' },
        {
          kind: 'npc_utterance',
          speaker_id: 'companion-tamsin-rook',
          spoken_words: 'You are the last one tonight, Wren.',
        },
      ],
    };
    await input.fill(`I step aboard. [call:update_campaign_file ${JSON.stringify(line)}]`);
    await page.locator('#send-btn').click();
    await page.locator('.npc-dialogue').first().waitFor({ timeout: 120000 });
    await pictured(page, '.npc-dialogue .speaker-portrait');
    for (const member of ['pc-wren', 'companion-tamsin-rook'])
      await pictured(page, `[data-record-id="${member}"] .character-face`);
    await page.locator('.npc-dialogue').last().scrollIntoViewIfNeeded();
    await shot(page, '9-speaking');

    // The same line on a phone.
    await page.setViewportSize({ width: 390, height: 844 });
    await page.locator('.npc-dialogue').last().scrollIntoViewIfNeeded();
    await shot(page, '10-speaking-phone');
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), 390);
    await page.setViewportSize({ width: 1280, height: 900 });

    // Another campaign, ready to begin with Old Bram in its party.
    await page.locator('#home-btn').click();
    await page.locator('#home-new-campaign-btn').click();
    await page.locator('#construction-panel:not([hidden])').waitFor();
    await page.locator('#construction-package').selectOption('');
    await next(page);
    await page.locator('#construction-template').selectOption('open-story');
    await page.locator('#construction-name').fill('The Net Mender');
    await next(page);
    await player.selectOption({ label: 'Wren (you)' });
    const bram = page.locator('#no-ruleset-companions .companion-choice', { hasText: 'Old Bram' });
    await bram.locator('input').check();
    await next(page);
    await next(page);

    // Tamsin and Old Bram are deleted from the library.
    const characters = page.locator('#saved-characters-list > li');
    const question = page.getByRole('dialog').filter({ hasText: 'Campaigns with this character keep their own copy.' });
    await page.locator('#rail-library-btn').click();
    assert.equal(await page.locator('#character-card-outcome').innerText(), '', 'an old refusal is gone');
    await page.locator('#saved-characters').scrollIntoViewIfNeeded();
    assert.deepEqual((await characters.locator('strong').allInnerTexts()).sort(), [
      'Old Bram',
      'Tamsin Rook',
      'Wren (you)',
    ]);
    await shot(page, '11-your-characters');
    await page.setViewportSize({ width: 390, height: 844 });
    await page.locator('#saved-characters').scrollIntoViewIfNeeded();
    await shot(page, '12-your-characters-phone');
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), 390);
    await page.setViewportSize({ width: 1280, height: 900 });
    for (const name of ['Tamsin Rook', 'Old Bram']) {
      await page.getByRole('button', { name: `Delete ${name}` }).click();
      await question.waitFor({ state: 'visible' });
      if (name === 'Tamsin Rook') await shot(page, '13-delete');
      await question.getByRole('button', { name: 'Delete' }).click();
      await page.getByText(`Deleted ${name}.`).waitFor();
    }
    assert.deepEqual(await characters.locator('strong').allInnerTexts(), ['Wren (you)']);
    await page.locator('#close-settings-btn').click();

    // The campaign being set up asks for its party again, before and after it is reopened.
    const gone = page.getByText('A character you chose is no longer in your library. Check your party, then Continue.');
    await gone.first().waitFor();
    assert.equal(await page.locator('[data-step-id="participants"]').isVisible(), true);
    await shot(page, '14-party-again');
    const reopen = async (/** @type {string} */ name) => {
      await page.reload();
      await page.locator('#connecting-overlay').waitFor({ state: 'hidden' });
      await page.locator('[data-home-campaign-id]', { hasText: name }).first().click();
    };
    await reopen('The Net Mender');
    await gone.first().waitFor();
    assert.equal(await page.locator('[data-step-id="participants"]').isVisible(), true);

    // Her campaign goes on as it was, picture and all.
    await reopen('The Last Ferry');
    await page.locator('.npc-dialogue').first().waitFor();
    line.revised_player_facing_response[1].spoken_words = 'Mind the third plank.';
    await input.fill(`I sit down. [call:update_campaign_file ${JSON.stringify(line)}]`);
    await page.locator('#send-btn').click();
    await page.locator('.npc-dialogue', { hasText: 'Mind the third plank.' }).waitFor({ timeout: 120000 });
    await page.locator('.npc-dialogue').last().scrollIntoViewIfNeeded();
    await pictured(page, '.npc-dialogue .speaker-portrait');
    await pictured(page, '[data-record-id="companion-tamsin-rook"] .character-face');
    await shot(page, '15-played-after-deleting');

    // The chat with her can be read, and says why it stops there.
    await page.locator('#home-btn').click();
    await page.locator('#home-character-chat-btn').click();
    await page.locator('#character-chat-saved button').first().click();
    await page.getByText('This character card is no longer in your library.').waitFor();
    await page.locator('#character-chat-log').getByText('You are the last one tonight, Wren.').waitFor();
    assert.equal(await page.locator('#character-chat-input').isVisible(), false, 'nothing to type into');
    await shot(page, '16-chat-to-read');
    assert.deepEqual(errors, []);
  } catch (error) {
    await shot(page, 'failure');
    console.error(JSON.stringify({ errors, text: (await page.locator('body').innerText()).slice(0, 4000) }));
    throw error;
  } finally {
    await browser.close();
  }
});
