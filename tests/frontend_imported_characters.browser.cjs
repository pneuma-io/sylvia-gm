// A character's own picture and a player's persona, from the import list to the lists that offer
// them: the No Ruleset party and Character chat. The pictures are drawn here.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');

const TYPES = { '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.html': 'text/html' };

async function openApp(browser) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  page.setDefaultTimeout(10000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-imported.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.join(frontend, name);
    if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
    const body = frontendFile(name, {
      init: false,
      expose: { importedTest: ['state', 'wireControls', 'renderNoRulesetPartyOptions', 'renderCharacterProfiles'] },
    });
    await route.fulfill({ body, contentType: TYPES[path.extname(name)] });
  });
  await page.goto('https://sylvia-imported.test/');
  await page.evaluate(() => {
    const { state, wireControls } = window.importedTest;
    const draw = (type) => {
      const canvas = document.createElement('canvas');
      canvas.width = 200;
      canvas.height = 300;
      const pen = canvas.getContext('2d');
      pen.fillStyle = '#3a6ea5';
      pen.fillRect(0, 0, 200, 300);
      pen.fillStyle = '#f2c79b';
      pen.fillRect(60, 30, 80, 90);
      return canvas.toDataURL(type);
    };
    const images = {
      'imported-tamsin': draw('image/png'),
      'imported-wren': draw('image/jpeg'),
      'imported-torn': 'data:image/png;base64,AAAA',
    };
    const card = (id, name, more) => ({ kind: 'character_profile', id, name, summary: `${name} in a line.`, ...more });
    window.library = [
      card('tamsin', 'Tamsin Rook', { portrait: 'imported-tamsin' }),
      card('torn', 'Torn Page', { portrait: 'imported-torn' }),
      card('bram', 'Old Bram', {}),
    ];
    window.calls = [];
    const found = (kind, name, more) => ({
      kind, name, file: `${name}.json`, source_sha256: 'a'.repeat(64), in_library: kind === 'character', summary: '', conversion_preview: {}, ...more,
    });
    state.modelChoices = [{ provider_id: 'p', model_id: 'm', provider_name: 'Provider', model_name: 'Model' }];
    state.campaignCreationCatalog = window.library;
    state.bridge = {
      portrait_image: async (art) => ({ art_id: art, image: images[art] ?? null }),
      open_import_review: async () => ({
        status: 'ready', review_id: 'review', files: 4, read: 4, unread: [], counts: {}, items: [
          found('character', 'Tamsin Rook', { portrait: 'imported-tamsin' }),
          found('character', 'Old Bram', {}),
          found('character', 'Torn Page', { conversion_preview: { left_out: ['Portrait (damaged)'] } }),
          found('persona', 'Wren', { item: 0, portrait: 'imported-wren' }),
          found('persona', 'Captain Hale', { item: 1 }),
        ],
      }),
      save_import_review_item: async ({ item, name, source_sha256: digest }) => {
        window.calls.push([digest, item]);
        window.library = [...window.library, card(`persona-${name}`, name, { persona: true, portrait: item === 0 ? 'imported-wren' : undefined })];
        return { status: 'imported', profile: { id: `persona-${name}`, name } };
      },
      close_import_review: async () => ({ status: 'closed' }),
      campaign_creation_catalog: async () => window.library,
      character_chat: async () => ({
        cards: window.library.map((item) => ({ ...item, artifact_id: item.id, content_sha256: 'c', has_greeting: true })),
        chats: [],
        unreadable_count: 0,
      }),
    };
    wireControls();
    document.getElementById('connecting-overlay').style.display = 'none';
    document.getElementById('session-frame').style.display = 'flex';
  });
  return { page, errors };
}

/** Whether a face shows a drawn picture, and its initials otherwise. */
const face = (page, within) =>
  page.locator(`${within} .character-face`).first().evaluate(async (slot) => {
    for (let wait = 0; wait < 40 && !slot.querySelector('img')?.complete; wait += 1) {
      await new Promise((resolve) => setTimeout(resolve, 10));
    }
    const img = slot.querySelector('img');
    const shown = Boolean(img?.naturalWidth && img.getBoundingClientRect().height >= slot.clientHeight);
    return shown ? 'picture' : slot.querySelector('b').textContent;
  });

test('an imported picture and persona show from the import list to the lists that offer them', async () => {
  const browser = await chromium.launch({
    headless: true,
    args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  try {
    const { page, errors } = await openApp(browser);
    const shot = async (name, where) => {
      const output = process.env.SYLVIA_QA_SCREENSHOTS;
      if (!output) return;
      fs.mkdirSync(output, { recursive: true });
      await page.locator(where).screenshot({ path: path.join(output, `${name}.png`) });
    };
    // The list shows each picture, and the details say why there is none.
    await page.locator('#import-character-card-btn').evaluate((button) => button.click());
    await page.locator('#world-import-files').click();
    await page.locator('#world-import-review').waitFor();
    const row = (index) => `#world-import-rows > li:nth-child(${index})`;
    const shown = [];
    for (const index of [1, 2, 3, 4, 5]) shown.push(await face(page, row(index)));
    assert.deepEqual(shown, ['picture', 'OB', 'TP', 'picture', 'CH']);
    await page.locator(row(2)).getByRole('button').click();
    await page.getByText('No picture in this file.').waitFor();
    await page.locator(row(3)).getByRole('button').click();
    await page.getByText('Left out: Portrait (damaged).').waitFor();
    assert.equal(await page.getByText('No picture in this file.').count(), 0, 'the file has a picture, so it says why it is not shown');
    await shot('imported-list', '#world-import-dialog');
    await page.locator('#world-import-bring-in').click();
    await page.getByText('2 personas are in Sylvia.').waitFor();
    assert.equal(await page.locator('#world-import-chat').isVisible(), false, 'nobody chats with a persona');
    await page.locator('#world-import-done-close').click();
    assert.deepEqual(await page.evaluate(() => window.calls.map(([, item]) => item)), [0, 1]);

    // The No Ruleset party: personas first for the Player Character and last for companions.
    await page.evaluate(() => {
      const party = document.getElementById('no-ruleset-party');
      for (let node = party; node; node = node.parentElement) node.hidden = false;
      document.body.append(party);
      window.importedTest.renderNoRulesetPartyOptions();
    });
    const player = page.locator('#no-ruleset-player');
    assert.deepEqual(await player.locator('option').allInnerTexts(), [
      'Choose your Player Character…',
      'Wren (you)',
      'Captain Hale (you)',
      'Tamsin Rook',
      'Torn Page',
      'Old Bram',
      'Describe a new character here…',
    ]);
    assert.equal(await page.locator('#no-ruleset-player-card').isVisible(), false);
    await player.selectOption('persona-Wren');
    assert.equal(await face(page, '#no-ruleset-player-card'), 'picture');
    const companions = page.locator('#no-ruleset-companions .companion-choice:visible');
    assert.deepEqual(await companions.locator('strong').allInnerTexts(), ['Tamsin Rook', 'Torn Page', 'Old Bram', 'Captain Hale']);
    const faces = [];
    for (const index of [1, 2, 3]) faces.push(await face(page, `#no-ruleset-companions .companion-choice:nth-child(${index})`));
    const order = await companions.first().evaluate((row) =>
      ['input', '.character-face', 'strong'].map((part) => row.querySelector(part).getBoundingClientRect().left),
    );
    assert.deepEqual(order, [...order].sort((a, b) => a - b), 'the tick box, the face, then the name');
    assert.deepEqual(faces, ['picture', 'TP', 'OB'], 'a picture the browser cannot draw shows the initials');

    await shot('imported-party', '#no-ruleset-party');

    // Character chat: the picture beside the chosen character; with several personas, none is assumed.
    const chat = page.locator('#character-chat-dialog');
    await page.evaluate(() => {
      window.chat = window.SylviaCharacterChat.create({
        document,
        uuid: () => 'one',
        bridge: () => window.importedTest.state.bridge,
        models: () => window.importedTest.state.modelChoices,
        defaultModel: () => null,
        error: (text) => text,
      });
      return window.chat.open();
    });
    await chat.waitFor({ state: 'visible' });
    assert.equal(await face(page, '#character-chat-dialog'), 'picture');
    await shot('imported-character-chat', '#character-chat-dialog');
    const name = page.locator('#character-chat-user-name');
    assert.equal(await name.inputValue(), '');
    assert.deepEqual(
      await page.locator('#character-chat-personas option').evaluateAll((options) => options.map((option) => option.value)),
      ['Wren', 'Captain Hale'],
    );
    // One persona is who the player is, until they type a name of their own.
    await page.evaluate(() => {
      window.library = window.library.filter((item) => item.name !== 'Captain Hale');
      document.getElementById('character-chat-close').click();
      return window.chat.open();
    });
    assert.equal(await name.inputValue(), 'Wren');
    await name.fill('');
    await page.evaluate(() => {
      document.getElementById('character-chat-close').click();
      return window.chat.open();
    });
    assert.equal(await name.inputValue(), '');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
