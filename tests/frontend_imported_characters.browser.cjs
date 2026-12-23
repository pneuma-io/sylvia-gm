// A character's own picture and a player's persona, from the import preview to the lists that offer
// them: Settings, the No Ruleset party and Character chat. The pictures are drawn here.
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
    const report = (more) => ({ imported: ['name'], transformed: [], preserved_only: [], unsupported: [], omitted: [], ...more });
    window.previews = [];
    window.report = report;
    state.modelChoices = [{ provider_id: 'p', model_id: 'm', provider_name: 'Provider', model_name: 'Model' }];
    state.campaignCreationCatalog = window.library;
    state.bridge = {
      portrait_image: async (art) => ({ art_id: art, image: images[art] ?? null }),
      preview_character_card_file: async () => window.previews.shift(),
      confirm_character_card_import: async (digest, item) => {
        window.calls.push([digest, item]);
        const name = ['Wren', 'Captain Hale'][item ?? 0];
        window.library = [...window.library, card(`persona-${name}`, name, { persona: true, portrait: item === 0 ? 'imported-wren' : undefined })];
        return { status: 'imported', profile: { id: `persona-${name}`, name } };
      },
      campaign_creation_catalog: async () => window.library,
      character_chat: async () => ({
        cards: window.library.map((item) => ({ ...item, artifact_id: item.id, content_sha256: 'c', has_greeting: true })),
        chats: [],
        unreadable_count: 0,
      }),
    };
    wireControls();
    document.getElementById('connecting-overlay').style.display = 'none';
    document.getElementById('settings-overlay').style.display = 'flex';
    for (let node = document.getElementById('import-character-card-btn'); node; node = node.parentElement) node.hidden = false;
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

const preview = (page, answer) =>
  page.evaluate((shown) => {
    const { conversion_preview: more, items, ...rest } = shown;
    const whole = (one) => ({ ...one, conversion_preview: window.report(one.conversion_preview) });
    window.previews.push({
      status: 'preview',
      source_sha256: 'a'.repeat(64),
      ...whole({ ...rest, conversion_preview: more }),
      ...(items ? { items: items.map(whole) } : {}),
    });
    document.getElementById('import-character-card-btn').click();
  }, answer);

test('an imported picture and persona show from the preview to the lists that offer them', async () => {
  const browser = await chromium.launch({
    headless: true,
    args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  try {
    const { page, errors } = await openApp(browser);
    const box = '#character-card-preview';
    const shot = async (name, where) => {
      const output = process.env.SYLVIA_QA_SCREENSHOTS;
      if (!output) return;
      fs.mkdirSync(output, { recursive: true });
      await page.locator(where).screenshot({ path: path.join(output, `${name}.png`) });
    };
    const noPicture = page.locator('#character-card-preview-no-picture');

    // One character with its picture, then one without, then one whose picture can't be shown.
    await preview(page, { name: 'Tamsin Rook', summary: 'Keeps the ferry.', portrait: 'imported-tamsin' });
    await page.locator(box).waitFor({ state: 'visible' });
    assert.equal(await face(page, box), 'picture');
    assert.equal(await noPicture.isVisible(), false);
    assert.equal(await page.locator('#character-card-preview-choice').isVisible(), false);
    await preview(page, { name: 'Old Bram', summary: '' });
    await page.getByText('Old Bram — Universal character card').waitFor();
    assert.equal(await face(page, box), 'OB');
    assert.equal(await noPicture.innerText(), 'No picture in this file');
    const fault = 'Portrait (damaged)';
    await preview(page, { name: 'Torn Page', summary: '', conversion_preview: { left_out: [fault] } });
    await page.getByText(`Left out: ${fault}.`).waitFor();
    assert.equal(await noPicture.isVisible(), false, 'the file has a picture, so it says why it is not shown');

    // A file of two personas: each is chosen by name and saved, and the file stays open for the other.
    await preview(page, {
      name: 'Wren',
      persona: true,
      items: [
        { name: 'Wren', persona: true, summary: 'A courier with a limp.', portrait: 'imported-wren' },
        { name: 'Captain Hale', persona: true, summary: '', conversion_preview: { missing: ['Description'] } },
      ],
    });
    await page.getByText('Wren — Your persona').waitFor();
    assert.equal(await face(page, box), 'picture');
    await shot('imported-persona-preview', box);
    const choice = page.locator('#character-card-preview-item');
    assert.deepEqual(await choice.locator('option').allInnerTexts(), ['Wren', 'Captain Hale']);
    await choice.selectOption('1');
    await page.getByText('Not in this file: Description.').waitFor();
    assert.match(await page.locator(box).innerText(), /Captain Hale — Your persona[\s\S]*This persona has no description\./);
    await page.locator('#confirm-character-card-btn').click();
    await page.getByText('Saved Captain Hale as your persona.').waitFor();
    assert.equal(await page.locator('#character-card-preview-title').innerText(), 'Wren — Your persona');
    assert.equal(await page.locator('#character-card-preview-choice').isVisible(), false);
    await page.locator('#confirm-character-card-btn').click();
    await page.getByText('Saved Wren as your persona.').waitFor();
    assert.equal(await page.locator(box).isVisible(), false);
    assert.deepEqual(await page.evaluate(() => window.calls.map(([, item]) => item)), [1, 0]);

    // The No Ruleset party: personas first for the Player Character and last for companions.
    await page.evaluate(() => {
      document.getElementById('settings-overlay').style.display = 'none';
      const party = document.getElementById('no-ruleset-party');
      for (let node = party; node; node = node.parentElement) node.hidden = false;
      document.body.append(party);
      window.importedTest.renderNoRulesetPartyOptions();
    });
    const player = page.locator('#no-ruleset-player');
    assert.deepEqual(await player.locator('option').allInnerTexts(), [
      'Choose your Player Character…',
      'Captain Hale (you)',
      'Wren (you)',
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
      ['Captain Hale', 'Wren'],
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
