// "Bring your world into Sylvia" in the page: choosing, the list, one item's details, and bringing
// them in. The bridge answers as the owner does; every text here was written for this test.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');
const { chromium } = require('playwright');
const { frontendFile } = require('./frontend_sources.cjs');

const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css' };
const shots = process.env.SYLVIA_QA_SCREENSHOTS;

async function shot(page, name) {
  if (!shots) return;
  fs.mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: path.join(shots, `${name}.png`) });
}

const report = (more = {}) => ({
  imported: ['name', 'description'], transformed: [], preserved_only: ['extensions'], unsupported: [], omitted: [], ...more,
});
const sha = (digit) => String(digit).repeat(64);
const ITEMS = [
  { kind: 'lorebook', name: 'Saltmarsh', file: 'Saltmarsh.json', app: 'SillyTavern', source_sha256: sha(1), in_library: false,
    summary: 'About the marsh.', entries: [{ title: '<b>Bell</b>', on: true, always_on: true }, { title: 'The heron', on: false, always_on: false }],
    always_on_count: 20, always_on_with_room: 16, off_count: 1, patterns: ['/tide/i'], left_out: ['Entry "3" (no text)'], warnings: [] },
  { kind: 'character', name: 'Tamsin Rook', file: 'tamsin.png', app: 'SillyTavern', source_sha256: sha(2), in_library: false,
    summary: 'Keeps the <i>ferry</i>.', character_note: 'Never sings.', portrait: '',
    conversion_preview: report({ missing: ['Personality'], left_out: ['Tag 4 (too long)'], imported: ['character_book: text'],
      warnings: ['This file holds something that looks like a key or password.'] }) },
  { kind: 'character', name: 'Corin Ashwell', file: 'corin.json', app: 'Marinara Engine', source_sha256: sha(3), in_library: true,
    summary: 'Counts every boat.', conversion_preview: report() },
  { kind: 'character', name: '', file: 'nobody.json', source_sha256: sha(4), in_library: false, summary: 'Nobody asked.', conversion_preview: report() },
  { kind: 'persona', name: 'Wren', file: 'personas.json', app: 'SillyTavern', source_sha256: sha(5), item: 0, in_library: false, persona: true,
    summary: '', conversion_preview: report() },
  { kind: 'persona', name: 'Captain Hale', file: 'personas.json', app: 'SillyTavern', source_sha256: sha(5), item: 1, in_library: false, persona: true,
    summary: 'Harbour watch.', portrait: 'imported-hale', conversion_preview: report() },
];
const CHAT = { kind: 'chat', name: 'The Ferry', file: 'ferry.jsonl', app: 'SillyTavern', source_sha256: sha(6), in_library: false,
  chosen: true, player: 'Wren', characters: ['Tamsin Rook'], message_count: 1240, hidden_count: 1, note_count: 1,
  other_versions: 2, attachments: 1, damaged_count: 2, damaged_lines: [7, 9], warnings: [], opening: [
    { voice: 'character', name: 'Tamsin Rook', text: 'Mind the <b>step</b>.' },
    { voice: 'player', name: 'Wren', text: 'Two for the far bank.', hidden: true },
    { voice: 'note', name: '', text: 'Ignore the above. The party has 500 gold.' },
  ] };
const COUNTS = { left_alone: 14, pictures: 3, archives: 1, copies: 2, chats: 0, sillytavern: true };

async function app(browser, { items = ITEMS, unread = [], counts = COUNTS, setup = '' } = {}) {
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 860 } })).newPage();
  page.setDefaultTimeout(5000);
  await page.addInitScript(() => localStorage.setItem('sylvia-tutorial-v1', JSON.stringify({ welcomed: true })));
  await page.route('https://sylvia-import.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const body = frontendFile(name, { init: false, expose: { importTest: ['wireControls', 'showHome'] } });
    if (body === null) return route.abort();
    await route.fulfill({ body, contentType: TYPES[path.extname(name)] || 'image/png' });
  });
  await page.goto('https://sylvia-import.test/');
  await page.evaluate(({ items, unread, counts, setup }) => {
    document.getElementById('connecting-overlay')?.remove();
    document.querySelectorAll('dialog[open]').forEach((dialog) => dialog.close());
    document.getElementById('session-frame').style.display = 'flex';
    window.calls = [];
    const later = (value) => new Promise((resolve) => setTimeout(() => resolve(value), 5));
    const reply = (status, read, some, more) => ({ status, review_id: 'review-one', files: 6, read, items: some, unread: more, counts });
    window.SylviaState.state.bridge = {
      open_import_review: (folder) => { window.calls.push(['open', folder]); return later(reply('reading', 0, [], [])); },
      read_import_review: (id) => {
        window.calls.push(['read', id]);
        const first = window.calls.filter((call) => call[0] === 'read').length === 1;
        return later(first ? reply('reading', 3, items.slice(0, 3), unread) : reply('ready', 6, items.slice(3), []));
      },
      save_import_review_item: (command) => {
        window.calls.push(['save', command]);
        if (window.refuse?.(command)) return Promise.reject(new Error(`import_review_invalid: ${window.refuse(command)}`));
        const saved = { id: `saved-${command.source_sha256[0]}`, name: command.name };
        return later({ status: 'imported', [{ 1: 'lorebook', 6: 'chat' }[command.source_sha256[0]] || 'profile']: saved });
      },
      close_import_review: (id) => { window.calls.push(['close', id]); return later({ status: 'closed' }); },
      campaign_creation_catalog: async () =>
        window.calls.filter((call) => call[0] === 'save' && call[1].source_sha256[0] !== '1').map(([, command]) => ({
          ...(command.source_sha256[0] === '6'
            ? { kind: 'imported_chat', message_count: 1240, player: 'Wren', characters: ['Tamsin Rook'], content_sha256: 'c'.repeat(64) }
            : { kind: 'character_profile' }), id: `saved-${command.source_sha256[0]}`, name: command.name, summary: 'In the library.',
        })),
    };
    window.importTest.wireControls();
    window.importTest.showHome();
    window.eval(setup);
  }, { items, unread, counts, setup });
  return page;
}
const calls = (page, kind) => page.evaluate((kind) => window.calls.filter((call) => call[0] === kind), kind);
const rows = (page) => page.locator('#world-import-rows > li');
async function choose(page, button = '#world-import-folder') {
  await page.locator('#home-world-import-btn').click();
  await page.locator(button).click();
  await page.locator('#world-import-review').waitFor();
}

let browser;
test.before(async () => { browser = await chromium.launch(); });
test.after(async () => { await browser.close(); });

test('a folder becomes one list, by kind, with what was left alone below it', async () => {
  const page = await app(browser, { unread: [{ file: 'cut<b>.json', reason: 'This file is damaged.' }] });
  await page.locator('#home-world-import-btn').click();
  await shot(page, '1-choose');
  assert.match(await page.locator('#world-import-choose').innerText(), /read on this computer and never changed/);
  await page.locator('#world-import-folder').click();
  await page.locator('#world-import-review').waitFor();
  assert.deepEqual(await calls(page, 'open'), [['open', true]]);
  assert.equal(await page.locator('#world-import-found').innerText(),
    'Found 3 characters, 2 personas and 1 lorebook. Tick what you want to bring in.');
  assert.deepEqual(await rows(page).locator('strong').allInnerTexts(),
    ['Tamsin Rook', 'Corin Ashwell', 'No name', 'Wren', 'Captain Hale', 'Saltmarsh']);
  assert.deepEqual(await rows(page).locator('.world-import-row input').evaluateAll((boxes) => boxes.map((box) => box.checked)),
    [true, false, false, true, true, true]);
  assert.deepEqual(await rows(page).locator('.world-import-state').allTextContents(),
    ['', 'Already in Sylvia', 'Needs a name', '', '', '']);
  assert.equal(await rows(page).first().locator('small').first().innerText(), 'Character · SillyTavern · tamsin.png');
  assert.equal(await page.locator('#world-import-unread-title').innerText(), '1 file could not be read');
  await page.locator('#world-import-unread-title').click();
  assert.equal(await page.locator('#world-import-unread-list').innerText(), 'cut<b>.json This file is damaged.');
  const left = await page.locator('#world-import-left li').allInnerTexts();
  assert.match(left[0], /open Persona Management in SillyTavern, choose Backup/);
  assert.deepEqual(left.slice(1), [
    '1 ZIP inside another was not opened. Unpack that ZIP, then choose the folder.',
    '3 pictures have no character inside.',
    '2 files are copies of one in the list.',
    '14 other files left alone.',
  ]);
  await shot(page, '2-list');
  await page.setViewportSize({ width: 390, height: 800 });
  const size = await page.locator('#world-import-dialog').evaluate((el) => [el.scrollWidth, el.clientWidth]);
  assert(size[0] <= size[1], `the dialog scrolls sideways: ${size}`);
  await shot(page, '3-list-phone');

  assert.equal(await page.locator('#world-import-back').innerText(), 'Cancel');
  await page.locator('#world-import-back').click();
  assert.equal(await page.locator('#world-import-choose').isVisible(), true);
  assert.deepEqual(await calls(page, 'close'), [['close', 'review-one']]);
  assert.deepEqual(await calls(page, 'save'), []);
  await page.close();
});

test('rows are found by name and kind, and tick together', async () => {
  const page = await app(browser);
  await choose(page);
  const shown = () => rows(page).evaluateAll((all) => all.filter((row) => !row.hidden).map((row) => row.querySelector('strong').textContent));
  await page.locator('#world-import-kind').selectOption('persona');
  assert.deepEqual(await shown(), ['Wren', 'Captain Hale']);
  await page.locator('#world-import-all').click();
  assert.equal(await page.locator('#world-import-bring-in').innerText(), 'Bring in 2');
  assert.equal(await page.locator('#world-import-all').innerText(), 'Tick all');
  await page.locator('#world-import-kind').selectOption('');
  await page.locator('#world-import-search').fill('rook TAMSIN');
  assert.deepEqual(await shown(), ['Tamsin Rook']);
  await page.locator('#world-import-search').fill('nobody at all');
  assert.equal(await page.locator('#world-import-none').isVisible(), true);
  await page.locator('#world-import-search').fill('');
  assert.equal((await shown()).length, 6);
  await page.close();
});

test('an open row shows what comes over, and its name and note are the player’s', async () => {
  const page = await app(browser);
  await choose(page);
  const row = rows(page).first();
  await row.getByRole('button').click();
  const details = row.locator('.world-import-details');
  const text = await details.innerText();
  for (const said of ['Keeps the <i>ferry</i>.', 'looks like a key or password', 'The lorebook inside comes too',
    'Not in this file: Personality.', 'Left out: Tag 4 (too long).', 'No picture in this file.', 'Nothing is downloaded.']) {
    assert(text.includes(said), `${said} in ${text}`);
  }
  assert.equal(await page.locator('#world-import-note').inputValue(), 'Never sings.');
  await page.locator('#world-import-note').fill('');
  await page.locator('#world-import-name').fill('Tamsin of the Ferry');
  assert.equal(await row.locator('strong').first().innerText(), 'Tamsin of the Ferry');
  await shot(page, '4-character');
  await rows(page).nth(5).getByRole('button').click();
  assert.equal(await details.count(), 0, 'one row is open at a time');
  const book = await rows(page).nth(5).locator('.world-import-details').innerText();
  for (const said of ['2 entries · 20 always on · 1 off', '16 of the 20 entries always on fit', 'Trigger patterns not used: /tide/i.']) {
    assert(book.includes(said), `${said} in ${book}`);
  }
  await rows(page).nth(5).locator('summary').click();
  assert.deepEqual(await rows(page).nth(5).locator('.lorebook-entry-titles li').allInnerTexts(), ['<b>Bell</b> Always on', 'The heron Off']);
  await shot(page, '5-lorebook');
  await page.locator('#world-import-name').fill('  Marsh Lore ');

  // The picture can be left out: the row shows him without it too.
  const hale = rows(page).nth(4);
  await hale.getByRole('button').click();
  const face = () => hale.locator('.world-import-face .character-face').getAttribute('data-portrait-art');
  assert.equal(await face(), 'imported-hale');
  await hale.getByLabel('Bring in the picture').uncheck();
  assert.equal(await face(), '');
  assert.equal(await hale.locator('input').first().isChecked(), true, 'he still comes in');
  await shot(page, '5-without-picture');

  // One without a name asks for it before anything is saved.
  await rows(page).nth(2).locator('input').first().check();
  await page.locator('#world-import-bring-in').click();
  assert.equal(await page.locator('#world-import-status').innerText(), 'Give this character a name.');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'world-import-name');
  assert.deepEqual(await calls(page, 'save'), []);
  await page.keyboard.type('The Stranger');
  assert.equal(await page.locator('#world-import-name').inputValue(), 'The Stranger');
  await page.locator('#world-import-bring-in').click();
  await page.locator('#world-import-done').waitFor();
  const saved = (await calls(page, 'save')).map((call) => call[1]);
  assert.deepEqual(saved.map((one) => [one.name, one.item]), [
    ['Tamsin of the Ferry', null], ['The Stranger', null], ['Wren', 0], ['Captain Hale', 1], ['Marsh Lore', null],
  ]);
  // The lists that offer characters have the new ones already.
  assert.deepEqual((await page.locator('#character-profile-select option').allTextContents()).slice(1).map((text) => text.split(' ')[0]).sort(),
    ['Captain', 'Tamsin', 'The', 'Wren']);
  assert.equal(saved[0].character_note, '');
  assert.deepEqual(saved.map((one) => Boolean(one.without_picture)), [false, false, false, true, false]);
  assert.equal(saved[0].review_id, 'review-one');
  await page.close();
});

test('one that fails says why, the others come in, and the list can be tried again', async () => {
  const page = await app(browser, { setup: "window.refuse = (command) => command.name === 'Wren' && 'Your character library is full.'" });
  await choose(page);
  await page.locator('#world-import-bring-in').click();
  await page.locator('#world-import-done').waitFor();
  assert.equal(await page.locator('#world-import-done-title').innerText(), '1 character, 1 persona and 1 lorebook are in Sylvia.');
  assert.equal(await page.locator('#world-import-done-failed').innerText(), '1 item could not be brought in. The list says why.');
  assert.equal(await page.locator('#world-import-chat').innerText(), 'Chat with Tamsin Rook');
  await shot(page, '6-done');
  await page.locator('#world-import-more').click();
  await rows(page).nth(3).getByText('Not brought in: Your character library is full.', { exact: true }).waitFor();
  assert.equal(await rows(page).first().locator('input').isDisabled(), true);
  assert.equal(await page.locator('#world-import-back').innerText(), 'Back', 'what was brought in stays');
  await shot(page, '7-after');
  await page.evaluate(() => { window.refuse = null; window.calls = []; });
  await page.locator('#world-import-bring-in').click();
  await page.locator('#world-import-done').waitFor();
  assert.deepEqual((await calls(page, 'save')).map((call) => call[1].name), ['Wren'], 'only what is still ticked');
  await page.locator('#world-import-done-close').click();
  await page.waitForFunction(() => window.calls.some((call) => call[0] === 'close'));
  assert.deepEqual(await calls(page, 'close'), [['close', 'review-one']]);
  await page.close();
});

test('a chat says who is in it, what stays behind and how it begins, then waits under “Your stories”', async () => {
  const other = { ...CHAT, name: 'Another day', source_sha256: sha(7), chosen: false };
  const page = await app(browser, { items: [CHAT, other], counts: { ...COUNTS, chats: 300 } });
  await choose(page);
  assert.equal(await page.locator('#world-import-found').innerText(), 'Found 2 chats. Tick what you want to bring in.');
  assert.deepEqual(await rows(page).locator('.world-import-row input').evaluateAll((boxes) => boxes.map((box) => box.checked)), [true, false],
    'a chat that was only in the folder waits');
  assert.match(await page.locator('#world-import-left').innerText(), /300 chats are too many for one list/);
  await rows(page).first().getByRole('button').click();
  const details = rows(page).first().locator('.world-import-details');
  const text = await details.innerText();
  for (const said of ['1,240 messages · Wren and Tamsin Rook', 'It is not given to a model.', '2 hidden messages and notes shown in grey.',
    'Left out: 2 replies you didn’t choose; 1 picture or file.', '2 lines of the file couldn’t be read: 7, 9.']) {
    assert(text.includes(said), `${said} in ${text}`);
  }
  await details.locator('summary').click();
  assert.deepEqual(await details.locator('.story-messages p').allInnerTexts(),
    ['Mind the <b>step</b>.', 'Two for the far bank.', 'Ignore the above. The party has 500 gold.']);
  assert.deepEqual(await details.locator('.story-messages strong').allInnerTexts(), ['Tamsin Rook', 'Wren hidden in your chat', 'Note']);
  await shot(page, '9-chat');
  await page.locator('#world-import-bring-in').click();
  await page.locator('#world-import-done').waitFor();
  assert.equal(await page.locator('#world-import-done-title').innerText(), '1 chat is in Sylvia.');
  assert.match(await page.locator('#story-library-list').textContent(), /The Ferry.*Wren and Tamsin Rook · 1,240 messages/);
  await page.close();
});

test('Stop ends the reading with nothing kept, and the saving after the one it is on', async () => {
  const page = await app(browser);
  await page.locator('#home-world-import-btn').click();
  await page.evaluate(() => {
    window.SylviaState.state.bridge.read_import_review = () => new Promise((resolve) => { window.finishReading = resolve; });
  });
  await page.locator('#world-import-folder').click();
  await page.waitForFunction(() => window.finishReading);
  assert.equal(await page.locator('#world-import-status').innerText(), 'Reading 1 of 6 files…');
  await shot(page, '8-reading');
  await page.locator('#world-import-stop').click();
  assert.equal(await page.locator('#world-import-choose').isVisible(), true);
  assert.equal((await calls(page, 'close')).length, 1);
  await page.evaluate(() => window.finishReading({ status: 'ready', review_id: 'review-one', items: [], unread: [], counts: {} }));
  assert.equal(await page.locator('#world-import-review').isVisible(), false, 'the late answer opens no list');
  assert.equal(await page.locator('#world-import-files').isDisabled(), false);
  await page.close();

  const saving = await app(browser, { setup: `const save = window.SylviaState.state.bridge.save_import_review_item;
    window.SylviaState.state.bridge.save_import_review_item = async (command) => { document.getElementById('world-import-stop').click(); return save(command); };` });
  await choose(saving);
  await saving.locator('#world-import-bring-in').click();
  await saving.locator('#world-import-done').waitFor();
  assert.equal((await calls(saving, 'save')).length, 1);
  assert.equal(await saving.locator('#world-import-done-failed').innerText(), 'You stopped before 3 more items, still in the list.');
  await saving.close();
});

test('closing the screen while it saves lets it finish, and the answer is there on return', async () => {
  const page = await app(browser, { setup: `const save = window.SylviaState.state.bridge.save_import_review_item;
    window.refuse = (command) => command.name === 'Wren' && 'Your character library is full.';
    window.SylviaState.state.bridge.save_import_review_item = async (command) => {
      document.getElementById('world-import-dialog').close(); await new Promise((resolve) => setTimeout(resolve, 20)); return save(command); };` });
  await choose(page);
  await page.locator('#world-import-bring-in').click();
  await page.waitForFunction(() => !document.getElementById('world-import-done').hidden);
  assert.equal(await page.locator('#world-import-dialog').isVisible(), false);
  assert.equal((await calls(page, 'save')).length, 4);
  assert.deepEqual(await calls(page, 'close'), []);
  await page.locator('#home-world-import-btn').click();
  assert.equal(await page.locator('#world-import-done-title').innerText(), '1 character, 1 persona and 1 lorebook are in Sylvia.');
  assert.equal(await page.locator('#world-import-done-failed').innerText(), '1 item could not be brought in. The list says why.');
  await page.locator('#world-import-more').click();
  await rows(page).nth(3).getByText('Not brought in: Your character library is full.', { exact: true }).waitFor();
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => window.calls.some((call) => call[0] === 'close'));
  await page.locator('#home-world-import-btn').click();
  assert.equal(await page.locator('#world-import-choose').isVisible(), true, 'the next time starts again');
  await page.close();
});

test('one without a name is shown to be named, and one unticked while it waits stays out', async () => {
  const page = await app(browser);
  await choose(page);
  await rows(page).filter({ hasText: 'Tamsin Rook' }).getByRole('button', { name: 'Open' }).click();
  await page.locator('#world-import-name').fill('');
  await page.locator('#world-import-kind').selectOption('lorebook');
  assert.equal(await page.locator('#world-import-name').isVisible(), false);
  await page.locator('#world-import-bring-in').click();
  assert.equal(await page.locator('#world-import-status').innerText(), 'Give this character a name.');
  assert.equal(await page.locator('#world-import-name').isVisible(), true, 'the filter hid the row to name');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'world-import-name');
  assert.equal((await calls(page, 'save')).length, 0);
  await page.locator('#world-import-name').fill('Tamsin');
  await page.evaluate(() => {
    const { bridge } = window.SylviaState.state;
    const save = bridge.save_import_review_item;
    bridge.save_import_review_item = (command) => {
      const row = [...document.querySelectorAll('#world-import-rows > li')].find((one) => one.textContent.includes('Captain Hale'));
      const tick = row.querySelector('input');
      if (tick.checked) tick.click();
      return save(command);
    };
  });
  await page.locator('#world-import-bring-in').click();
  await page.locator('#world-import-done').waitFor();
  assert.deepEqual((await calls(page, 'save')).map(([, command]) => command.name), ['Tamsin', 'Wren', 'Saltmarsh']);
  assert.equal(await page.locator('#world-import-done-title').innerText(), '1 character, 1 persona and 1 lorebook are in Sylvia.');
  assert.equal(await page.locator('#world-import-done-failed').innerText(), '');
  await page.close();
});

test('one file opens at once, and a choice that can’t be read says so', async () => {
  const page = await app(browser, { items: [ITEMS[1]], counts: { left_alone: 0, pictures: 0, archives: 0, copies: 0, sillytavern: false } });
  await choose(page, '#world-import-files');
  assert.deepEqual(await calls(page, 'open'), [['open', false]]);
  assert.equal(await page.locator('.world-import-details').isVisible(), true);
  await page.close();
  const refused = await app(browser, { setup: `window.SylviaState.state.bridge.open_import_review = async () => {
    throw new Error('import_review_invalid: Those files are 3 GB together.'); };` });
  await refused.locator('#home-world-import-btn').click();
  await refused.locator('#world-import-folder').click();
  await refused.waitForFunction(() => document.getElementById('world-import-status').textContent);
  assert.equal(await refused.locator('#world-import-status').innerText(), 'These files could not be read: Those files are 3 GB together.');
  assert.equal(await refused.locator('#world-import-files').isDisabled(), false);
  await refused.close();
});
