// "Your stories" in the page: the chats the player brought in, reading one page by page, and deleting
// one. Every text here was written for this test.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');
const { chromium } = require('playwright');
const { frontendFile } = require('./frontend_sources.cjs');

const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css' };
const shots = process.env.SYLVIA_QA_SCREENSHOTS;
const CHAT = { kind: 'imported_chat', id: 'chat-one', name: 'The <i>Ferry</i>', player: 'Wren', characters: ['Tamsin Rook'],
  message_count: 450, content_sha256: 'a'.repeat(64) };

let browser;
test.before(async () => { browser = await chromium.launch(); });
test.after(async () => { await browser.close(); });

async function app({ viewport = { width: 1280, height: 860 }, chats = [CHAT] } = {}) {
  const page = await (await browser.newContext({ viewport })).newPage();
  page.setDefaultTimeout(5000);
  await page.addInitScript(() => localStorage.setItem('sylvia-tutorial-v1', JSON.stringify({ welcomed: true })));
  await page.route('https://sylvia-stories.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const body = frontendFile(name, { init: false, expose: {} });
    if (body === null) return route.abort();
    await route.fulfill({ body, contentType: TYPES[path.extname(name)] || 'image/png' });
  });
  await page.goto('https://sylvia-stories.test/');
  await page.evaluate((chats) => {
    document.getElementById('connecting-overlay')?.remove();
    document.querySelectorAll('dialog[open]').forEach((dialog) => dialog.close());
    document.getElementById('session-frame').style.display = 'flex';
    window.calls = [];
    window.library = chats;
    const state = window.SylviaState.state;
    state.campaignCreationCatalog = chats;
    state.bridge = {
      campaign_creation_catalog: async () => window.library,
      read_imported_chat: async (id, digest, from) => {
        window.calls.push(['read', id, digest, from]);
        if (window.unreadable) throw new Error('imported_chat_invalid: This chat has changed.');
        const voices = ['character', 'player', 'narrator', 'note'];
        const messages = Array.from({ length: Math.min(200, 450 - from) }, (_, at) => ({
          voice: voices[(from + at) % 4], name: 'Tamsin Rook', text: `<img src=x> message ${from + at + 1}`,
          ...(from + at === 1 ? { hidden: true } : {}),
        }));
        return { messages };
      },
      delete_reusable_library_entry: async (command) => {
        window.calls.push(['delete', command]);
        window.library = [];
        return { status: 'deleted' };
      },
    };
    window.SylviaStories.initStoryControls();
    window.SylviaStories.renderStories();
  }, chats);
  return page;
}
async function shot(page, name) {
  if (!shots) return;
  fs.mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: path.join(shots, `${name}.png`) });
}
/** Click a control of the library, which is a page of the closed Settings here. */
const press = (page, control) => page.locator(control).evaluate((button) => button.click());

test('a chat is read page by page, as text, with what was hidden set apart', async () => {
  const page = await app();
  assert.match(await page.locator('#story-library-list').textContent(), /The <i>Ferry<\/i>Wren and Tamsin Rook · 450 messages/);
  await press(page, '[data-story-read]');
  await page.getByText('Messages 1 to 200 of 450').waitFor();
  const messages = page.locator('#story-messages > li');
  assert.equal(await messages.count(), 200);
  assert.equal(await messages.first().locator('p').innerText(), '<img src=x> message 1');
  assert.equal(await page.locator('#story-messages img').count(), 0);
  assert.deepEqual((await messages.locator('strong').allInnerTexts()).slice(0, 4),
    ['Tamsin Rook', 'Tamsin Rook hidden in your chat', 'Narrator', 'Note']);
  assert.equal(await messages.nth(1).evaluate((item) => item.classList.contains('story-aside')), true);
  const colours = await messages.locator('p').evaluateAll((all) => all.slice(0, 4).map((text) => getComputedStyle(text).color));
  assert.notEqual(colours[0], colours[1], 'a hidden message is greyer than the story');
  assert.deepEqual([colours[2], colours[3]], [colours[0], colours[1]]);
  assert.equal(await page.locator('#story-earlier').isDisabled(), true);
  await shot(page, '1-story');
  await page.locator('#story-later').click();
  await page.getByText('Messages 201 to 400 of 450').waitFor();
  await page.locator('#story-later').click();
  await page.getByText('Messages 401 to 450 of 450').waitFor();
  assert.equal(await page.locator('#story-later').isDisabled(), true);
  await page.locator('#story-earlier').click();
  await page.getByText('Messages 201 to 400 of 450').waitFor();
  assert.deepEqual(await page.evaluate(() => window.calls.map((call) => call[3])), [0, 200, 400, 200]);
  await page.setViewportSize({ width: 390, height: 800 });
  const size = await page.locator('#story-dialog').evaluate((el) => [el.scrollWidth, el.clientWidth]);
  assert(size[0] <= size[1], `the dialog scrolls sideways: ${size}`);
  await shot(page, '2-story-phone');
  await page.locator('#story-close').click();
  assert.equal(await page.locator('#story-dialog').isVisible(), false);
  assert.equal(await messages.count(), 0);
  await page.close();
});

test('a chat that can’t be read says why, and a list without chats isn’t there', async () => {
  const page = await app();
  await page.evaluate(() => { window.unreadable = true; });
  await press(page, '[data-story-read]');
  await page.getByText('This chat could not be read: This chat has changed.').waitFor();
  assert.equal(await page.locator('#story-later').isDisabled(), true);
  await page.close();
  const empty = await app({ chats: [] });
  assert.equal(await empty.locator('#story-library').evaluate((section) => section.hidden), true);
  await empty.close();
});

test('deleting asks first, and the chat leaves the list', async () => {
  const page = await app();
  await press(page, '[data-story-delete]');
  await page.getByText('Permanently delete “The <i>Ferry</i>” from your library?').waitFor();
  await shot(page, '3-delete');
  assert.deepEqual(await page.evaluate(() => window.calls), []);
  await page.getByRole('button', { name: 'Delete', exact: true }).click();
  await page.waitForFunction(() => document.getElementById('story-library').hidden);
  assert.deepEqual(await page.evaluate(() => window.calls), [['delete', {
    kind: 'imported_chat', artifact_id: 'chat-one', expected_content_sha256: 'a'.repeat(64), confirmation: 'permanently delete chat-one',
  }]]);
  await page.close();
});
