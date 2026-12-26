// The player takes a saved character's picture off and puts it back: in Settings, New Campaign and Character
// chat, and in a campaign already started. The bridge answers as the owner does; every text is this test's own.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const TYPES = { '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.html': 'text/html' };

async function app(browser) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  page.setDefaultTimeout(10_000);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-picture.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.join(frontend, name);
    if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
    const expose = { pictureTest: ['state', 'wireControls', 'showHome', 'renderNoRulesetPartyOptions'] };
    await route.fulfill({ body: frontendFile(name, { init: false, expose }), contentType: TYPES[path.extname(name)] });
  });
  await page.goto('https://sylvia-picture.test/');
  await page.evaluate(() => {
    const { state, wireControls, showHome } = window.pictureTest;
    localStorage.setItem('sylvia-gm-home-tutorial-v1', JSON.stringify({ status: 'completed', step: 0 }));
    const canvas = document.createElement('canvas');
    canvas.width = canvas.height = 40;
    const pen = canvas.getContext('2d');
    pen.fillStyle = '#3f7d6e';
    pen.fillRect(0, 0, 40, 40);
    const image = canvas.toDataURL('image/png');
    window.asked = [];
    window.removed = false;
    const looks = () => (window.removed ? { picture_removed: true } : { portrait: 'imported-wren' });
    state.bridge = {
      portrait_image: async (art) => ({ art_id: art, image }),
      show_character_picture: async (id, shown) => {
        window.asked.push([id, shown]);
        if (window.refuse) throw new Error('internal_error: The disk is full');
        window.removed = !shown;
        return { artifact_id: id, ...looks() };
      },
      campaign_portraits: async (id) => ({
        campaign_id: id,
        actors: window.removed ? {} : { 'pc-wren': 'imported-wren' },
        speakers: {},
        art: {},
      }),
      character_chat: async ({ action }) => {
        const wren = { artifact_id: 'wren', name: 'Wren', summary: 'Rows the ferry.', ...looks() };
        if (action === 'catalog') return { cards: [wren], chats: [], unreadable_count: 0 };
        const said = [{ sequence: 1, role: 'character', text: 'Mind the step.' }];
        const chat = { chat_id: 'chat', character: wren, card_available: true, user_name: 'You', messages: said };
        return { ...chat, provider_id: 'synthetic', model_id: 'model-a' };
      },
    };
    state.campaignCreationCatalog = [
      { kind: 'character_profile', id: 'wren', name: 'Wren', summary: 'Rows the ferry.', portrait: 'imported-wren' },
      { kind: 'character_profile', id: 'bram', name: 'Old Bram', summary: 'Mends nets.' },
    ];
    state.modelChoices = [{ provider_id: 'synthetic', model_id: 'model-a', model_name: 'Model A' }];
    wireControls();
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    state.campaignIndexStatus = 'ready';
    showHome();
    // The party step of New Campaign, the list in Settings and one token of a started campaign, side by side.
    window.SylviaSavedCharacters.renderSavedCharacters();
    window.pictureTest.renderNoRulesetPartyOptions({ player_character_id: 'wren', companion_ids: ['bram'] });
    const party = document.getElementById('no-ruleset-party');
    party.hidden = false;
    const token = document.createElement('span');
    token.dataset.portraitActor = 'pc-wren';
    token.id = 'token';
    token.textContent = 'W';
    token.style.cssText = 'position: relative; display: block; width: 40px; height: 40px';
    const places = document.createElement('main');
    places.id = 'places';
    places.style.cssText = 'position: fixed; inset: 0; z-index: 9; overflow: auto; padding: 16px; background: var(--bg)';
    places.append(document.getElementById('saved-characters'), party, token);
    document.body.append(places);
    void window.SylviaPortraits.update({ campaign_id: 'ferry', player_control: { actors: [{ id: 'pc-wren' }] } });
  });
  return { page, errors };
}

test('a picture is taken off and put back wherever the character is shown', async () => {
  const browser = await chromium.launch({
    headless: true,
    args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  try {
    const { page, errors } = await app(browser);
    const shown = async (count) =>
      page.waitForFunction(
        (wanted) => [...document.querySelectorAll('#places .actor-portrait')]
          .filter((picture) => picture.checkVisibility()).length === wanted,
        count,
      );
    // In Settings, as the player's own character, and in the campaign. Her row among the companions is hidden.
    await shown(3);
    const settings = page.locator('#saved-characters-list');
    assert.equal(await settings.getByRole('button', { name: 'Remove picture: Wren' }).count(), 1);
    assert.equal(await settings.getByRole('button', { name: /picture: Old Bram/ }).count(), 0, 'he came without one');
    await settings.getByRole('button', { name: 'Remove picture: Wren' }).focus();
    await page.keyboard.press('Enter');
    await shown(0);
    assert.equal(await page.locator('#places .actor-portrait').count(), 0, 'nor in the hidden row');
    const back = settings.getByRole('button', { name: 'Put the picture back: Wren' });
    assert.equal(await back.evaluate((button) => button === document.activeElement), true, 'the focus stays');
    assert.equal(await page.locator('#no-ruleset-player').inputValue(), 'wren', 'the chosen party stays');
    assert.equal(await page.locator('#no-ruleset-companions input[value=bram]').isChecked(), true);

    await page.locator('#no-ruleset-player-card').getByRole('button', { name: 'Put the picture back: Wren' }).click();
    await shown(3);
    assert.deepEqual(await page.evaluate(() => window.asked), [['wren', false], ['wren', true]]);

    // Refused, it says so beside the button and nothing changes.
    await page.evaluate(() => { window.refuse = true; });
    await settings.getByRole('button', { name: 'Remove picture: Wren' }).click();
    await settings.getByRole('alert').waitFor();
    assert.match(await settings.getByRole('alert').innerText(), /^The picture was not changed/);
    // In a narrow window the message leaves the name its room.
    await page.setViewportSize({ width: 420, height: 800 });
    const name = await settings.locator('strong', { hasText: 'Wren' }).boundingBox();
    const [button, said] = await Promise.all(
      [settings.getByRole('button', { name: 'Remove picture: Wren' }), settings.getByRole('alert')].map((one) => one.boundingBox()),
    );
    assert.ok(said.y >= button.y + button.height, 'the message is under the button');
    assert.ok(name.width > 100 && name.height < 30, `the name has ${name.width} by ${name.height}`);
    await page.setViewportSize({ width: 1280, height: 900 });
    await shown(3);
    await page.evaluate(() => { window.refuse = false; });

    // Character chat: beside the chosen character, and in an open chat.
    await page.evaluate(() => { document.getElementById('places').style.display = 'none'; });
    await page.locator('#home-character-chat-btn').click();
    const chat = page.locator('#character-chat-dialog');
    await chat.locator('#character-chat-card-face .actor-portrait').waitFor();
    await chat.getByRole('button', { name: 'Start chat' }).click();
    await chat.locator('#character-chat-face .actor-portrait').waitFor();
    await chat.locator('#character-chat-picture button').click();
    await page.waitForFunction(() => !document.querySelector('#character-chat-dialog .actor-portrait'));
    assert.equal(await chat.locator('#character-chat-card-picture').innerText(), 'Put the picture back');
    assert.equal(await chat.locator('#character-chat-log').innerText().then((text) => text.includes('Mind the step.')), true);
    await chat.locator('#character-chat-picture button').click();
    await chat.locator('#character-chat-face .actor-portrait').waitFor();
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
