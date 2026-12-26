// Shipped shell and panel family over a delivered TD projection with a synthetic bridge.
// Layout and interaction proof only; not native window, provider or installed acceptance.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/td-delivered-map-controls.json'), 'utf8'));

async function open(browser, viewport, { previewAvailable = false } = {}) {
  const page = await browser.newPage({ viewport });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-layout.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.join(frontend, name);
    if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
    const body = frontendFile(name, { init: false, expose: { layoutTest: ['state', 'wireControls', 'initSidebarResize',
      'renderRulesetPanelProjection', 'renderSidebarState', 'showSessionView', 'gamePanels', 'renderBuilderChatRail',
      'updateTacticalSelection', 'tacticalTargetSelection', 'setSidebarCollapsed', 'ensureSessionActivity',
      'updateChronology'] } });
    await route.fulfill({ body, contentType: name.endsWith('.js') ? 'text/javascript' : name.endsWith('.css')
      ? 'text/css' : name.endsWith('.png') ? 'image/png' : 'text/html' });
  });
  await page.goto('https://sylvia-layout.test/app.html');
  await page.evaluate(({ projection, previewAvailable }) => {
    const api = window.layoutTest;
    const calls = window.layoutCalls = { compose: [], execute: 0 };
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    const queue = { campaign_id: projection.campaign_id, session_id: 'layout-gm', sequence_id: 'layout-queue',
      version: 1, status: 'ready', expected_revision: projection.revision, committed_action_ids: [],
      steps: [{ step_id: 'step-1', label: 'Aim', status: 'pending', actor: 'vesper', actor_name: 'Vesper',
        selection: { target: 'hostile_alpha' }, preview: { summary: [{ label: 'AP cost', value: 1 }] } }] };
    Object.assign(api.state, { view: 'session', activeCampaignId: projection.campaign_id, activeSessionId: 'layout-gm',
      activeSessionRole: 'dm', activeSnapshot: { revision: projection.revision }, actionSequence: queue,
      campaigns: [{ campaign_id: projection.campaign_id, display_name: 'Layout check', lifecycle: 'active',
        ruleset_label: 'Trigger Discipline 0.1.24', campaign_setting_label: 'Siren Protocol 0.2.0',
        sessions: [{ session_id: 'layout-gm', role: 'dm', status: 'active' }] }],
      bridge: { compose_action_sequence: async command => { calls.compose.push(command); return queue; },
        action_sequence: async () => queue,
        snapshot: async () => ({ campaign_id: projection.campaign_id, revision: projection.revision }),
        campaign_panels: async () => projection,
        execute_action_sequence: async () => { calls.execute += 1; throw new Error('Unexpected execution'); },
        execute_panel_action: async () => { calls.execute += 1; throw new Error('Unexpected execution'); },
        player_action_availability: async (command) => ({ campaign_id: command.campaign_id,
          revision: command.expected_revision, results: command.requests.map(request => ({
            available: previewAvailable && request.source.action_id === 'aim',
            reason: previewAvailable && request.source.action_id === 'aim' ? '' : 'Synthetic preview refusal',
          })) }) } });
    document.getElementById('session-title').textContent = 'Layout check';
    api.ensureSessionActivity({ sessionId: 'layout-gm', sessionRole: 'dm', campaignId: projection.campaign_id });
    document.getElementById('chronology').innerHTML = '<div class="story-card talk"><p>Synthetic narration.</p></div>';
    api.wireControls(); api.initSidebarResize(); api.showSessionView();
    api.renderRulesetPanelProjection(projection);
    api.renderSidebarState();
  }, { projection: fixture, previewAvailable });
  return { page, errors };
}

const box = (page, selector) => page.locator(selector).boundingBox();

test('shell navigation, Story width presets, Board fold, divider keys and panel strip', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors } = await open(browser, { width: 1600, height: 1000 });
    assert.ok(await page.locator('.app-rail-logo').evaluate((image) => image.complete && image.naturalWidth > 0),
      'the rail shows the real Sylvia logo asset');
    assert.equal(await page.locator('#rail-play-btn').getAttribute('aria-current'), 'page');
    assert.equal(await page.locator('#session-subtitle').innerText(), 'Siren Protocol 0.2.0',
      'a campaign in play names its world, not its rules configuration');
    assert.equal(await page.locator('#queue-badge').innerText(), '≡ 1 queued');
    assert.equal(await page.locator('[data-view-mode="balanced"]').getAttribute('aria-pressed'), 'true',
      'a fresh map workspace opens Balanced');

    const columns = await box(page, '#play-columns');
    await page.locator('[data-view-mode="story"]').click();
    const story = await box(page, '#story-column');
    assert.ok(Math.abs(story.width / (columns.width - 14) - 0.58) < 0.02, `Story share ${story.width / columns.width}`);
    assert.equal(await page.locator('[data-view-mode="story"]').getAttribute('aria-pressed'), 'true');
    const saved = await page.evaluate(() => window.layoutTest.gamePanels().snapshot().sidebar_width);
    assert.equal(saved, Math.round((await box(page, '#right-sidebar')).width), 'the preset is saved as the panel width');
    const clipped = await page.locator('[data-panel-chip]').evaluateAll((chips) => chips.filter((chip) => {
      const area = chip.closest('.panel-strip').getBoundingClientRect();
      const rect = chip.getBoundingClientRect();
      return rect.left < area.left - 0.5 || rect.right > area.right + 0.5;
    }).map((chip) => chip.textContent));
    assert.deepEqual(clipped, [], 'every panel chip stays visible at the Story split');

    await page.locator('[data-view-mode="board"]').click();
    assert.equal(await page.locator('#story-column').isVisible(), false);
    assert.equal(await page.locator('#story-rail-btn').isVisible(), true);
    assert.equal(await page.locator('#story-rail-unread').isVisible(), false);
    assert.deepEqual(JSON.parse(await page.evaluate(() => localStorage.getItem('sylvia-gm-sidebar-visibility'))).story, true);
    await page.evaluate(() => document.getElementById('chronology')
      .insertAdjacentHTML('beforeend', '<div class="story-card talk"><p>New narration.</p></div>'));
    await page.locator('#story-rail-unread').waitFor({ state: 'visible' });
    await page.locator('#story-rail-btn').click();
    assert.equal(await page.locator('#story-column').isVisible(), true);
    assert.equal(await page.locator('#story-rail-unread').isVisible(), false);
    assert.equal(Math.round((await box(page, '#right-sidebar')).width), saved, 'expanding Story restores the saved width');

    const handle = page.locator('#sidebar-resize-handle');
    await handle.focus();
    const before = (await box(page, '#right-sidebar')).width;
    await page.keyboard.press('ArrowRight');
    assert.equal((await box(page, '#right-sidebar')).width, before + 16);
    await page.keyboard.press('End');
    assert.ok((await box(page, '#story-column')).width >= 320, 'Story keeps its minimum width');
    assert.match(await handle.getAttribute('aria-valuetext'), /^Game panels \d+ pixels · Story \d+%$/);
    await page.keyboard.press('Home');
    assert.equal((await box(page, '#right-sidebar')).width, 220);
    // At the narrowest split, wrapped chips use the strip's full width rather than a column beside the label.
    const rows = await page.locator('[data-panel-chip]').evaluateAll((chips) => {
      const strip = chips[0].closest('.panel-strip').getBoundingClientRect();
      const first = chips[0].getBoundingClientRect().top;
      return { wrappedLefts: chips.map((chip) => chip.getBoundingClientRect())
        .filter((rect) => rect.top > first + 1).map((rect) => Math.round(rect.left - strip.left)) };
    });
    assert.ok(rows.wrappedLefts.length > 0, 'the fixture wraps at 220 pixels');
    assert.equal(Math.min(...rows.wrappedLefts), 0, 'wrapped chips start at the strip edge');

    const known = fixture.surfaces.length + 1;
    assert.ok(await page.locator('[data-panel-chip]').count() <= known);
    await page.evaluate(() => window.layoutTest.gamePanels().changed({ type: 'hide', panelId: 'operations.loadout' }));
    const chip = page.locator('[data-panel-chip="operations.loadout"]');
    assert.equal(await chip.getAttribute('data-panel-placement'), 'hidden');
    await chip.click();
    assert.notEqual(await page.locator('[data-panel-chip="operations.loadout"]').getAttribute('data-panel-placement'), 'hidden');

    await page.locator('[data-view-mode="balanced"]').click();
    const map = fixture.surfaces.find((surface) => surface.renderer === 'tactical_grid');
    const groups = await page.locator('[data-action-group]').evaluateAll((nodes) => nodes.map((node) => node.dataset.actionGroup));
    const order = ['self', 'move', 'target', 'area', 'devices'];
    assert.deepEqual(groups, order.filter((id) => groups.includes(id)), 'groups keep a stable order');
    const buttons = await page.locator('.map-action-palette [data-tactical-action]').evaluateAll((nodes) =>
      nodes.map((node) => node.dataset.tacticalAction));
    assert.equal(new Set(buttons).size, buttons.length, 'each declared action appears once');
    assert.ok(buttons.every((id) => map.actions.some((action) => action.id === id)), 'no invented actions');
    const hostile = map.data.entities.find((entity) => entity.display?.side === 'hostiles');
    if (hostile) assert.equal(await page.locator(`[data-tactical-entity="${hostile.id}"]`).getAttribute('data-tone'), 'hostile');

    await page.locator('#queue-badge').click();
    await page.waitForFunction(() => document.activeElement?.closest?.('.action-sequence'));
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

// Story replies as the projection renders them; long enough to rewrap when Story narrows.
async function showReplies(page, count) {
  await page.evaluate((count) => {
    const text = 'The bolt strikes the plating and the corridor lights flicker as the crew scatters for cover. ';
    const cards = Array.from({ length: count }, (_, index) =>
      `<div class="story-card talk" data-chronology-key="reply-${index + 1}"><div class="story-text">` +
      `<p>Reply ${index + 1}. ${text.repeat(3)}</p></div></div>`).join('');
    window.layoutTest.updateChronology(document.getElementById('chronology'), cards, () => {});
  }, count);
}

// Wait until Story has settled: its box, content height and scroll position unchanged over
// consecutive frames. A fixed number of frames is not enough: a layout change can reach
// Story through a resize the browser reports a frame later (the composer rewrapping, say), and
// a measurement taken between that layout and Story's re-pin saw the newest reply out of view.
async function settled(page) {
  await page.evaluate(() => new Promise((done) => {
    const story = document.getElementById('chronology');
    let previous = null;
    let steady = 0;
    const frame = () => {
      const now = [story.clientWidth, story.clientHeight, story.scrollHeight, story.scrollTop].join(',');
      steady = now === previous ? steady + 1 : 0;
      previous = now;
      if (steady >= 3) done();
      else requestAnimationFrame(frame);
    };
    // Cards' entrance animations, which replay when Story is shown again, finish first: until
    // then a card is drawn a few pixels from where it sits.
    const entering = story.getAnimations({ subtree: true })
      .filter((animation) => animation.effect?.getTiming().iterations !== Infinity);
    Promise.all(entering.map((animation) => animation.finished.catch(() => null))).then(() => requestAnimationFrame(frame));
  }));
}

const storyScroll = (page) => page.evaluate(() => {
  const story = document.getElementById('chronology');
  const view = story.getBoundingClientRect();
  const last = story.lastElementChild.getBoundingClientRect();
  return { top: story.scrollTop, distance: story.scrollHeight - story.scrollTop - story.clientHeight,
    latestInView: last.bottom <= view.bottom + 1 && last.top >= view.top - 1,
    jump: !document.getElementById('story-jump-btn').hidden };
});

// The card at the top of a reader's view, the cards in view, and the first card that starts in
// view with where it sits on screen.
const readingCard = (page) => page.evaluate(() => {
  const story = document.getElementById('chronology');
  const { top, bottom } = story.getBoundingClientRect();
  const cards = [...story.children];
  const card = cards.find((child) => child.getBoundingClientRect().bottom > top + 1);
  const start = cards.find((child) => child.getBoundingClientRect().top >= top - 0.5);
  const inView = cards.filter((child) => child.getBoundingClientRect().bottom > top + 1 &&
    child.getBoundingClientRect().top < bottom - 1).map((child) => child.dataset.chronologyKey);
  const places = Object.fromEntries(cards.map((child) =>
    [child.dataset.chronologyKey, child.getBoundingClientRect().top - top]));
  return { key: card.dataset.chronologyKey, inView, start: start.dataset.chronologyKey,
    offset: start.getBoundingClientRect().top - top, places };
});

// The card at the top of the reader's view stays in view, and the text from the card that first
// started in view stays in the same place, to within the whole-pixel snapping of a scroll position
// in a re-laid-out column. A card shown only in part at the top may rewrap to a new height and
// move wholly into view, and the card before it may come into view above it. Offsets are compared
// unrounded.
function assertSameCard(now, reading, message) {
  assert.ok(now.inView.includes(reading.key), `${message}: ${reading.key} in ${now.inView.join(', ')}`);
  const offset = now.places[reading.start];
  assert.ok(Math.abs(offset - reading.offset) <= 1.5,
    `${message}: ${reading.start} at ${offset.toFixed(2)} vs ${reading.offset.toFixed(2)}`);
}

// The player's own mouse wheel over Story.
async function wheelStory(page, deltaY, ticks = 1) {
  const story = await box(page, '#chronology');
  await page.mouse.move(story.x + story.width / 2, story.y + story.height / 2);
  for (let tick = 0; tick < ticks; tick += 1) await page.mouse.wheel(0, deltaY);
  await settled(page);
}

test('Story keeps following the newest reply through layout changes; a player reading back stays put (#283)', { timeout: 120000 }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors } = await open(browser, { width: 1600, height: 1000 });
    await page.locator('[data-view-mode="story"]').click();
    await showReplies(page, 30);
    await settled(page);
    assert.ok((await storyScroll(page)).latestInView, 'a player at the bottom sees the newest reply');

    // Combat start: the board takes more room, Story narrows and its replies rewrap taller.
    await page.locator('[data-view-mode="balanced"]').click();
    await settled(page);
    assert.ok((await storyScroll(page)).latestInView, 'the newest reply stays in view when Story narrows');
    await showReplies(page, 31);
    await settled(page);
    let scroll = await storyScroll(page);
    assert.ok(scroll.latestInView && scroll.distance <= 1, `the next reply is followed: ${JSON.stringify(scroll)}`);

    // Board folds Story away; replies arrive while it is hidden and are in view when it returns.
    await page.locator('[data-view-mode="board"]').click();
    await showReplies(page, 33);
    await page.locator('#story-rail-btn').click();
    await settled(page);
    scroll = await storyScroll(page);
    assert.ok(scroll.latestInView, `unfolded Story shows the newest reply: ${JSON.stringify(scroll)}`);

    // A player who scrolled back to read is never moved: the card they are reading stays where it
    // is on screen through a layout change, a new reply and a fold.
    await wheelStory(page, -400, 6);
    const reading = await readingCard(page);
    await page.locator('[data-view-mode="story"]').click();
    await settled(page);
    await showReplies(page, 34);
    await settled(page);
    scroll = await storyScroll(page);
    assertSameCard(await readingCard(page), reading, 'the reader keeps their card through a wider Story and a new reply');
    assert.equal(scroll.latestInView, false);
    assert.ok(scroll.jump, 'Jump to latest is offered');
    await page.locator('[data-view-mode="board"]').click();
    await showReplies(page, 35);
    await page.locator('#story-rail-btn').click();
    await settled(page);
    assertSameCard(await readingCard(page), reading, 'the reader keeps their card through a fold');

    // Scrolling back to the bottom resumes following.
    await wheelStory(page, 400, 40);
    assert.equal((await storyScroll(page)).jump, false, 'no Jump to latest at the bottom');
    await page.locator('[data-view-mode="balanced"]').click();
    await showReplies(page, 36);
    await settled(page);
    assert.ok((await storyScroll(page)).latestInView, 'following resumes at the bottom');
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

// A GM response redraws Story at each beat. A reader scrolling through Story while beats
// arrive finishes their scroll where they were going: a redraw never writes their position back.
test('beats redrawing Story never cut short a reader who is scrolling (#1014)', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors } = await open(browser, { width: 1600, height: 1000 });
    await page.locator('[data-view-mode="story"]').click();
    await showReplies(page, 30);
    await settled(page);
    const scrolled = await page.evaluate(async () => {
      const story = document.getElementById('chronology');
      const frame = () => new Promise((done) => requestAnimationFrame(() => done()));
      const text = 'The bolt strikes the plating and the corridor lights flicker as the crew scatters for cover. ';
      const cards = (count) => Array.from({ length: count }, (_, index) =>
        `<div class="story-card talk" data-chronology-key="reply-${index + 1}"><div class="story-text">` +
        `<p>Reply ${index + 1}. ${text.repeat(3)}</p></div></div>`).join('');
      story.scrollTop = 200;
      for (let n = 0; n < 3; n++) await frame();
      story.scrollBy({ top: 600, behavior: 'smooth' });
      // Beats arrive while the scroll is under way.
      for (let n = 0; n < 40; n++) {
        await frame();
        if (n % 4 === 1) window.layoutTest.updateChronology(story, cards(31 + n), () => {});
      }
      return story.scrollTop;
    });
    await settled(page);
    assert.equal(scrolled, 800, 'the reader reaches where they scrolled to');
    assert.equal((await storyScroll(page)).top, 800, 'and stays there');
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

// A GM turn as the playtest saw it: the player reads back while beats arrive and Story narrows to
// Balanced. Their card never slides away, Jump to latest appears, and it takes them to the newest
// reply, which Story then follows again.
test('a reader who scrolls back keeps their card while beats arrive and Story narrows; Jump to latest returns them (#1014)', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors } = await open(browser, { width: 1920, height: 1032 });
    await page.locator('[data-view-mode="story"]').click();
    await showReplies(page, 40);
    await settled(page);
    assert.equal(await page.locator('#story-jump-btn').isVisible(), false, 'no Jump to latest while following');
    await wheelStory(page, -100, 5);
    const reading = await readingCard(page);
    for (let count = 41; count <= 46; count += 1) {
      await showReplies(page, count);
      if (count === 43) await page.locator('[data-view-mode="balanced"]').click();
      await settled(page);
      const now = await readingCard(page);
      assertSameCard(now, reading, `beat ${count}: the reader's card stays where it is`);
    }
    await page.locator('#story-jump-btn').waitFor({ state: 'visible' });
    // The button floats over story text, so it must hide what is under it.
    const jumpBackground = await page.locator('#story-jump-btn').evaluate((el) => getComputedStyle(el).backgroundColor);
    assert.doesNotMatch(jumpBackground, /(rgba\(.*,\s*0?\.\d+\)|rgba\(.*,\s*0\)|\/\s*0?\.\d+\)|transparent)/,
      `Jump to latest is opaque: ${jumpBackground}`);
    await page.locator('#story-jump-btn').click();
    await settled(page);
    let scroll = await storyScroll(page);
    assert.ok(scroll.latestInView && !scroll.jump, `Jump to latest shows the newest reply: ${JSON.stringify(scroll)}`);
    await showReplies(page, 47);
    await settled(page);
    scroll = await storyScroll(page);
    assert.ok(scroll.latestInView && scroll.distance <= 1, `Story follows again: ${JSON.stringify(scroll)}`);
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

// Text that grows after it is drawn (a portrait loading, a card opening) never turns following off.
test('Story keeps following when a reply grows after it is drawn (#1014)', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors } = await open(browser, { width: 1920, height: 1032 });
    await page.locator('[data-view-mode="balanced"]').click();
    await showReplies(page, 30);
    await settled(page);
    for (const height of [120, 260, 400]) {
      await page.evaluate((height) => {
        const last = document.getElementById('chronology').lastElementChild;
        let grow = last.querySelector('.grow-test');
        if (!grow) last.insertAdjacentHTML('beforeend', '<div class="grow-test"></div>');
        last.querySelector('.grow-test').style.height = `${height}px`;
      }, height);
      await settled(page);
    }
    await showReplies(page, 31);
    await settled(page);
    const scroll = await storyScroll(page);
    assert.ok(scroll.latestInView && scroll.distance <= 1 && !scroll.jump, `still following: ${JSON.stringify(scroll)}`);
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

// Selecting text in Story holds it still, even at the bottom; letting go of the selection and the
// next reply follow again.
test('Story never moves under a player selecting text (#1014)', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors } = await open(browser, { width: 1920, height: 1032 });
    await page.locator('[data-view-mode="story"]').click();
    await showReplies(page, 30);
    await settled(page);
    const text = page.locator('#chronology [data-chronology-key="reply-29"] p');
    const area = await text.boundingBox();
    await page.mouse.move(area.x + 4, area.y + 4);
    await page.mouse.down();
    await page.mouse.move(area.x + area.width / 2, area.y + area.height - 4, { steps: 4 });
    const reading = await readingCard(page);
    await showReplies(page, 31);
    await settled(page);
    assertSameCard(await readingCard(page), reading, 'no move while the mouse is selecting');
    await page.mouse.up();
    await showReplies(page, 32);
    await settled(page);
    assertSameCard(await readingCard(page), reading, 'no move while text stays selected');
    assert.ok((await storyScroll(page)).jump, 'Jump to latest is offered');
    await page.locator('#story-jump-btn').click();
    await settled(page);
    await showReplies(page, 33);
    await settled(page);
    const scroll = await storyScroll(page);
    assert.ok(scroll.latestInView && scroll.distance <= 1, `following again: ${JSON.stringify(scroll)}`);
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

test('GM activity appearing and leaving does not replay the visible Story replies', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors } = await open(browser, { width: 1600, height: 1000 });
    await page.locator('[data-view-mode="story"]').click();
    await showReplies(page, 30);
    await settled(page);
    const frames = await page.evaluate(async () => {
      const story = document.getElementById('chronology');
      const replies = story.innerHTML;
      const before = [...story.children];
      const activity = '<details class="agent-activity" data-chronology-key="activity-turn"><summary>GM activity</summary></details>';
      const observations = [];
      const loader = '<div data-chronology-key="older-history">Load older messages</div>';
      for (const html of [activity + replies, replies + activity, loader + replies, replies]) {
        window.layoutTest.updateChronology(story, html, () => {});
        await new Promise(requestAnimationFrame);
        observations.push({
          retained: before.every(card => card.parentNode === story),
          fading: [...story.querySelectorAll('.story-card')].some(card => Number(getComputedStyle(card).opacity) < 1),
          gap: Math.round(story.scrollHeight - story.clientHeight - story.scrollTop),
        });
      }
      return observations;
    });
    assert.deepEqual(frames, Array(4).fill({ retained: true, fading: false, gap: 0 }));
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

test('a poll keeps unchanged chronology cards, expanded cards and open disclosures', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors } = await open(browser, { width: 1600, height: 1000 });
    const kept = await page.evaluate(() => {
      const story = document.getElementById('chronology');
      const update = (html) => window.layoutTest.updateChronology(story, html, () => {});
      const card = (key, text) => `<div class="story-card talk" data-chronology-key="${key}"><p>${text}</p>` +
        `<details data-disclosure-key="${key}-more"><summary>More</summary>Detail</details></div>`;
      update(card('a', 'First') + card('b', 'Second'));
      const first = story.querySelector('[data-chronology-key="a"]');
      story.querySelector('[data-chronology-key="b"]').classList.add('expanded');
      story.querySelector('[data-chronology-key="b"] details').open = true;
      const repeated = update(card('a', 'First') + card('b', 'Second'));
      update(card('a', 'First') + card('b', 'Second, edited') + card('c', 'Third'));
      return { repeated, sameNode: story.querySelector('[data-chronology-key="a"]') === first,
        expanded: story.querySelector('[data-chronology-key="b"]').classList.contains('expanded'),
        open: story.querySelector('[data-chronology-key="b"] details').open,
        edited: story.querySelector('[data-chronology-key="b"] p').textContent, cards: story.children.length };
    });
    assert.deepEqual(kept, { repeated: false, sameNode: true, expanded: true, open: true, edited: 'Second, edited', cards: 3 });
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

test('a deep docked stack keeps every panel at its minimum and scrolls the rest, in each view mode', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors } = await open(browser, { width: 1920, height: 1080 });
    // Each panel below the last, so the sidebar holds one column split inside another.
    await page.evaluate(() => {
      const panels = window.layoutTest.gamePanels();
      const order = ['operations.party', 'operations.status', 'operations.character', 'operations.loadout', 'operations.network'];
      order.slice(1).forEach((panelId, index) => panels.changed({ type: 'move', panelId,
        destination: { windowId: 'sidebar', targetPanelId: order[index], position: 'below' } }));
    });
    const measure = () => page.evaluate(() => {
      const side = document.querySelector('#ruleset-panels').closest('.sidebar-body');
      const bodies = [...document.querySelectorAll('#ruleset-panels section.ruleset-panel:not(.ruleset-map-panel)')]
        .filter((panel) => panel.getClientRects().length)
        .map((panel) => {
          const body = panel.querySelector('.ruleset-panel-content');
          // The roster keeps its compact 100px strip; every other body its declared minimum.
          const minimum = panel.classList.contains('ruleset-roster-panel') ? 100 : parseFloat(body.style.minHeight);
          return { id: panel.dataset.panelId, height: body.clientHeight, minimum,
            content: body.scrollHeight, overflow: getComputedStyle(body).overflowY };
        });
      return { bodies, splits: document.querySelectorAll('#ruleset-panels .panel-split-column .panel-split-column').length,
        side: { client: side.clientHeight, scroll: side.scrollHeight, overflow: getComputedStyle(side).overflowY } };
    });
    for (const mode of ['balanced', 'story', 'board']) {
      await page.locator(`[data-view-mode="${mode}"]`).click();
      await page.waitForTimeout(200);
      const { bodies, splits, side } = await measure();
      assert.ok(splits > 0, `${mode}: the stack nests column splits`);
      assert.ok(bodies.length >= 4, `${mode}: the stacked panels show`);
      for (const body of bodies) {
        assert.ok(body.height >= body.minimum - 1, `${mode}: ${body.id} keeps its ${body.minimum}px minimum, not ${body.height}px`);
        if (body.content > body.height + 1) assert.match(body.overflow, /auto|scroll/, `${mode}: ${body.id} scrolls what it can't show`);
      }
      if (side.scroll > side.client + 1) assert.match(side.overflow, /auto|scroll/, `${mode}: a stack taller than the sidebar scrolls`);
    }
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

test('an empty queue shows one plain line and an off Execute that does nothing, with no count', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors } = await open(browser, { width: 1920, height: 1080 });
    await page.evaluate(() => {
      const api = window.layoutTest;
      api.state.actionSequence = { ...api.state.actionSequence, steps: [] };
      api.renderRulesetPanelProjection(api.state.panelProjection);
    });
    const panel = page.locator('.ruleset-queue-panel').first();
    await panel.scrollIntoViewIfNeeded();
    assert.equal((await panel.locator('.sequence-empty').innerText()).trim(),
      'Nothing queued. Choose an action on the map or a panel.');
    assert.equal(await panel.locator('.sequence-count').isVisible(), false, 'no count box for an empty queue');
    const execute = panel.locator('[data-sequence-execute]');
    assert.equal(await execute.isVisible(), true);
    assert.equal(await execute.isDisabled(), true, 'Execute is off with nothing to run');
    const look = await execute.evaluate((button) => {
      const style = getComputedStyle(button);
      return { opacity: style.opacity, border: style.borderTopStyle, width: button.getBoundingClientRect().width,
        panel: button.closest('.ruleset-panel-content').getBoundingClientRect().width };
    });
    assert.deepEqual([look.opacity, look.border], ['1', 'dashed'], 'the off Execute reads as an outline, not a faint bar');
    assert.ok(look.width < look.panel / 2, 'the off Execute is a button, not a full-width bar');
    await execute.click({ force: true });
    assert.equal(await page.evaluate(() => window.layoutCalls.execute), 0, 'clicking the off Execute runs nothing');
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

test('narrow windows switch between game panels and Story without horizontal overflow', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors } = await open(browser, { width: 390, height: 844 });
    assert.equal(await page.locator('[data-view-mode="balanced"]').isVisible(), false);
    assert.equal(await page.locator('#right-sidebar').isVisible(), true, 'a game workspace opens on its panels');
    assert.equal(await page.locator('#story-column').isVisible(), false);
    await page.locator('[data-view-mode="story"]').click();
    assert.equal(await page.evaluate(() => document.getElementById('session-frame').dataset.browserPane), 'chat');
    assert.equal(await page.locator('#story-column').isVisible(), true);
    assert.equal(await page.locator('#right-sidebar').isVisible(), false);
    assert.equal(await page.locator('[data-view-mode="story"]').getAttribute('aria-pressed'), 'true');
    await page.locator('[data-view-mode="board"]').click();
    assert.equal(await page.locator('#right-sidebar').isVisible(), true);
    const rail = await box(page, '#app-rail');
    assert.ok(rail.y + rail.height <= 844 && rail.y > 700, 'navigation sits at the bottom');
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

test('a press on a button that is drawn again before the release still counts once, or says why not', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors } = await open(browser, { width: 1600, height: 1000 });
    await page.evaluate(() => {
      const { state } = window.layoutTest;
      let queue = state.actionSequence;
      state.bridge.action_sequence = async () => queue;
      // Each run saves nothing, and is a new version of the queue as every run is.
      state.bridge.execute_action_sequence = async () => {
        window.layoutCalls.execute += 1;
        return (queue = { ...queue, version: queue.version + 1 });
      };
    });
    const redraw = () => page.evaluate(() => window.layoutTest.renderRulesetPanelProjection(window.layoutTest.state.panelProjection));
    const runs = () => page.evaluate(() => window.layoutCalls.execute);
    const press = async (between) => {
      const at = await box(page, '.sequence-execute');
      await page.mouse.move(at.x + at.width / 2, at.y + at.height / 2);
      await page.mouse.down();
      await between();
      await page.mouse.up();
      await page.waitForTimeout(300);
    };
    await press(async () => {});
    assert.equal(await runs(), 1);
    await press(redraw);
    assert.equal(await runs(), 2, 'the button drawn again takes the press');
    await press(async () => { await redraw(); await redraw(); });
    assert.equal(await runs(), 3, 'once, however often it was drawn');
    // Released over something else, it is no press.
    const at = await box(page, '.sequence-execute');
    await page.mouse.move(at.x + 5, at.y + 5);
    await page.mouse.down();
    await redraw();
    await page.mouse.move(at.x - 300, at.y - 300);
    await page.mouse.up();
    assert.equal(await runs(), 3);
    await press(() => page.evaluate(() => {
      const api = window.layoutTest;
      api.state.sessionActivities.get('layout-gm').phase = 'working';
      api.renderRulesetPanelProjection(api.state.panelProjection);
    }));
    assert.equal(await runs(), 3);
    assert.notEqual(await page.locator('#panel-action-status').innerText(), '', 'a button that went off says so');
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('every queued step can be read and changed beside Execute, however wide the panel is', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    // The last one has wider letters, as another system's fonts can: the buttons then need more room.
    for (const [width, mode, letters] of [[1920, 'balanced'], [1920, 'board'], [1280, 'balanced'], [1024, 'story'],
      [390, 'board'], [1280, 'balanced', '0.08em']]) {
      const { page, errors } = await open(browser, { width, height: 1000 });
      if (letters) await page.addStyleTag({ content: `.action-sequence .btn { letter-spacing: ${letters}; }` });
      if (width > 760) await page.locator(`[data-view-mode="${mode}"]`).click();
      for (const status of ['ready', 'failed']) {
        await page.evaluate((status) => {
          const api = window.layoutTest;
          api.state.actionSequence = { ...api.state.actionSequence, status, version: api.state.actionSequence.version + 1,
            error: status === 'failed' ? 'The door is shut.' : null,
            steps: ['Spend a Hit Die', 'Spend a Hit Die', 'Second Wind'].map((label, index) => ({ step_id: 's' + index, label,
              status: 'pending', actor: 'vesper', actor_name: 'Vesper', selection: {}, preview: { summary: [] } })) };
          api.renderRulesetPanelProjection(api.state.panelProjection);
        }, status);
        await page.locator('#queue-badge').click();
        const where = `${status} at ${width} ${mode}${letters ? ', wider letters' : ''}`;
        const cards = await box(page, '.sequence-cards');
        const step = await page.locator('.sequence-step').first().boundingBox();
        const execute = await box(page, '.sequence-execute');
        assert.ok(cards.width >= 200 && step.width >= 180 && step.height >= 30,
          `the first step has room, ${where}: ${JSON.stringify([cards, step])}`);
        assert.ok(step.x + step.width <= cards.x + cards.width + 1, `the first step isn't cut off, ${where}`);
        const apart = (a, b) => a.x + a.width <= b.x + 1 || b.x + b.width <= a.x + 1 ||
          a.y + a.height <= b.y + 1 || b.y + b.height <= a.y + 1;
        assert.ok(apart(cards, execute), `Execute covers no step, ${where}`);
        for (const index of [0, 1, 2])
          await page.locator('[data-sequence-remove]').nth(index).click({ trial: true, timeout: 10000 });
        if (process.env.SYLVIA_SHOTS)
          await page.screenshot({ path: `${process.env.SYLVIA_SHOTS}/queue-${width}-${mode}-${status}${letters ? '-wide' : ''}.png` });
      }
      assert.deepEqual(errors, []);
      await page.close();
    }
  } finally { await browser.close(); }
});

test('queue badge truth and reveal, initial framing, map overview and preview-only language', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    // The preview-only language belongs to a preview the rules allow.
    const { page, errors } = await open(browser, { width: 1600, height: 1000 }, { previewAvailable: true });
    const map = fixture.surfaces.find((surface) => surface.renderer === 'tactical_grid');
    const scroll = page.locator('[data-panel-id="operations.map"] .tactical-scroll');
    const inside = (id) => page.evaluate((id) => {
      const view = document.querySelector('[data-panel-id="operations.map"] .tactical-scroll').getBoundingClientRect();
      const token = document.querySelector('[data-tactical-entity="' + id + '"]').getBoundingClientRect();
      const x = (token.left + token.right) / 2, y = (token.top + token.bottom) / 2;
      return x > view.left && x < view.right && y > view.top && y < view.bottom;
    }, id);
    for (const id of ['vesper', 'hex', 'hostile_alpha']) assert.equal(await inside(id), true, id + ' framed initially');

    const setSteps = (statuses, status = 'ready') => page.evaluate(({ statuses, status }) => {
      const api = window.layoutTest;
      api.state.actionSequence = { ...api.state.actionSequence, status, version: api.state.actionSequence.version + 1,
        steps: statuses.map((value, index) => ({ step_id: 's' + index, label: 'Step ' + index, status: value,
          actor: 'vesper', actor_name: 'Vesper', selection: {}, preview: { summary: [] } })) };
      api.renderRulesetPanelProjection(api.state.panelProjection);
    }, { statuses, status });
    await setSteps(['committed', 'executing', 'awaiting_choice', 'pending', 'pending']);
    assert.equal(await page.locator('#queue-badge').getAttribute('aria-label'),
      '2 queued, 1 sending · unconfirmed, 1 awaiting choice · show queue');
    assert.match(await page.locator('.sequence-note').innerText(), /Sending · waiting for Sylvia’s confirmation/);
    await setSteps(['committed', 'pending'], 'failed');
    assert.equal(await page.locator('#queue-badge').getAttribute('aria-label'), '1 queued · needs review · show queue');
    assert.equal(await page.locator('.sequence-note').count(), 0, 'a stopped queue is not described as ready to run');
    const badge = () => page.locator('#queue-badge').getAttribute('aria-label');
    const run = (pending) => page.evaluate((pending) => {
      const api = window.layoutTest;
      api.state.sequencePending = pending;
      api.renderRulesetPanelProjection(api.state.panelProjection);
    }, pending);
    await setSteps(['committed', 'pending', 'pending']);
    await run({});
    assert.equal(await badge(), '2 queued · running · show queue');
    assert.match(await page.locator('.sequence-note').innerText(), /^Running now\./);
    assert.deepEqual(await page.locator('.sequence-status').allInnerTexts(), ['COMMITTED', 'RUNNING']);
    assert.equal((await page.locator('.sequence-step').nth(1).innerText()).match(/running/gi).length, 1);
    await run(false);
    assert.equal(await badge(), '2 queued · show queue');
    assert.match(await page.locator('.sequence-note').innerText(), /^Not run yet\./);
    // The rules stopped the run for the GM: while she settles it there is nothing to review.
    const working = (phase) => page.evaluate((phase) => {
      const api = window.layoutTest;
      Object.assign(api.state.actionSequence, { pause_reason: 'Required Ruleset decision: settle_the_move' });
      api.state.sessionActivities.get('layout-gm').phase = phase;
      api.renderRulesetPanelProjection(api.state.panelProjection);
    }, phase);
    await setSteps(['committed', 'pending', 'pending'], 'paused');
    await working('working');
    assert.equal(await badge(), '2 queued · waiting for the GM · show queue');
    assert.equal(await page.locator('#queue-badge').getAttribute('data-queue-state'), 'queued', 'not in the warning colour');
    assert.equal(await page.locator('.sequence-waiting').isVisible(), true, 'the reason is read without opening anything');
    assert.match(await page.locator('.sequence-waiting').innerText(), /^The GM is settling a rules decision first/);
    await working('completed');
    assert.equal(await badge(), '2 queued · needs review · show queue', 'then the player has Execute to press');
    assert.match(await page.locator('.sequence-waiting').innerText(), /Press Execute to carry on\.$/);
    await setSteps(['committed']);
    assert.equal(await page.locator('#queue-badge').isVisible(), false, 'committed steps are not counted');
    await setSteps(['pending']);
    assert.match(await page.locator('.sequence-note').innerText(), /Not run yet\. Sylvia checks each action again when you press Execute\./);

    await page.evaluate(() => window.layoutTest.gamePanels().changed({ type: 'hide', panelId: 'sylvia.action-queue' }));
    await page.evaluate(() => window.layoutTest.setSidebarCollapsed('right', true));
    assert.equal(await page.locator('.action-sequence').count(), 0);
    await page.locator('#queue-badge').click();
    await page.waitForFunction(() => document.activeElement?.closest?.('.action-sequence'));
    assert.equal(await page.locator('#right-sidebar').isVisible(), true);

    const toggle = page.locator('[data-panel-id="operations.map"] [data-map-offview]');
    assert.equal(await toggle.isVisible(), true);
    assert.match(await toggle.innerText(), /^(\d+ off view|Overview)$/);
    assert.equal(await page.locator('[data-map-overview]').isVisible(), false, 'the overview does not cover the map by default');
    await toggle.click();
    const overview = page.locator('[data-map-overview]');
    assert.equal(await overview.isVisible(), true);
    // Beside the map, never over it: the legend and every token's name label stay readable.
    const beside = async (message) => {
      const area = await scroll.boundingBox(), panel = await overview.boundingBox();
      assert.ok(panel.x + panel.width <= area.x && panel.y + panel.height <= area.y + area.height, message);
      const covered = await page.evaluate(() => {
        const box = document.querySelector('[data-map-overview]').getBoundingClientRect();
        return [...document.querySelectorAll('.map-legend, .map-name-label')].filter((node) => {
          const own = node.getBoundingClientRect();
          return own.width && own.left < box.right && own.right > box.left && own.top < box.bottom && own.bottom > box.top
            && getComputedStyle(node.closest('.tactical-scroll') || node).display !== 'none'
            && !(node.closest('.tactical-scroll') && own.right <= node.closest('.tactical-scroll').getBoundingClientRect().left);
        }).map((node) => node.textContent);
      });
      assert.deepEqual(covered, [], message);
    };
    await beside('the open overview covers no label or legend');
    const viewWidth = () => page.locator('[data-map-overview-view]').evaluate((node) => parseFloat(node.style.width));
    const before = await viewWidth();
    await page.setViewportSize({ width: 1200, height: 1000 });
    await page.waitForFunction((value) => parseFloat(document.querySelector('[data-map-overview-view]').style.width) !== value, before);
    const narrowed = await viewWidth();
    await page.locator('#sidebar-resize-handle').focus();
    await page.keyboard.press('End');
    await page.waitForFunction((value) => parseFloat(document.querySelector('[data-map-overview-view]').style.width) > value, narrowed);
    await beside('the overview follows the resized map');

    await page.evaluate((mapId) => {
      const api = window.layoutTest;
      const surface = api.state.panelProjection.surfaces.find((item) => item.id === mapId);
      api.updateTacticalSelection(surface, { actor: 'vesper', ...api.tacticalTargetSelection(surface, 'hostile_alpha') });
      api.state.tacticalViews[mapId].previewActionId = 'aim';
      api.renderRulesetPanelProjection(api.state.panelProjection);
    }, map.id);
    await page.locator('.preview-only-note').waitFor();
    assert.equal(await page.locator('.preview-only-note').innerText(),
      'Preview only. Sylvia checks the rules again when the queue runs.');
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

// Restore the queue as a wide lower row, shorten the map's split and keep every map control reachable.
async function shortMapWithPreview(page, ratio) {
  await page.evaluate((ratio) => {
    const api = window.layoutTest, panels = api.gamePanels();
    panels.changed({ type: 'hide', panelId: 'sylvia.action-queue' });
    panels.reveal('sylvia.action-queue');
    const root = panels.snapshot().sidebar;
    if (root.kind === 'split') panels.changed({ type: 'ratio', nodeId: root.id, ratio });
    const surface = api.state.panelProjection.surfaces.find((item) => item.id === 'operations.map');
    api.updateTacticalSelection(surface, { actor: 'vesper', ...api.tacticalTargetSelection(surface, 'hostile_alpha') });
    api.state.tacticalViews[surface.id].previewActionId = 'aim';
    api.renderRulesetPanelProjection(api.state.panelProjection);
  }, ratio);
  // An available preview carries the preview-only note; a refused one shows only its reason.
  await page.locator('.preview-only-note, .tactical-preview-unavailable, .map-commit-reason').first().waitFor();
}

// True when the element's centre is inside the map content's visible box and not covered by another layer.
const reachable = (page, selector, bounds = '.ruleset-panel-content') => page.evaluate(({ selector, bounds }) => {
  const panel = document.querySelector('[data-panel-id="operations.map"]');
  const content = panel.querySelector(bounds);
  const node = panel.querySelector(selector);
  const view = content.getBoundingClientRect(), rect = node.getBoundingClientRect();
  const x = rect.left + Math.min(rect.width / 2, 20), y = rect.top + Math.min(rect.height / 2, 8);
  const hit = document.elementFromPoint(x, y);
  return rect.height > 0 && y > view.top && y < view.bottom && Boolean(hit && (node === hit || node.contains(hit)));
}, { selector, bounds });

for (const [label, viewport, ratio] of [['ordinary 1600x1000', { width: 1600, height: 1000 }, 0.5],
  ['short split 1600x1000', { width: 1600, height: 1000 }, 0.32], ['200% zoom 800x500', { width: 800, height: 500 }, 0.5]]) {
  test('restored wide queue keeps map tools and the selected preview reachable: ' + label, { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
      channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
    try {
      // This layout cell needs a selectable preview. Refusal is covered separately below.
      const { page, errors } = await open(browser, viewport, { previewAvailable: true });
      await shortMapWithPreview(page, ratio);
      const map = page.locator('[data-panel-id="operations.map"]');
      const content = map.locator('.ruleset-panel-content');
      const scroll = await map.locator('.tactical-scroll').boundingBox(), box = await content.boundingBox();
      assert.ok(scroll.height <= Math.max(box.height, 121), 'the map viewport shrinks with its panel to its declared minimum');
      const deck = await map.locator('.map-command-deck').boundingBox();
      assert.ok(box.y + box.height <= deck.y + 1, 'the command deck never sits over map content');

      // Keyboard: Tab order reaches Map tools and the preview's queue control, each brought into view.
      for (const [selector, bounds] of [['.map-detail-controls > summary', '.ruleset-panel-content'],
        ['.map-commit-strip .ruleset-panel-action', '.map-command-deck']]) {
        await map.locator(selector).focus();
        assert.equal(await reachable(page, selector, bounds), true, selector + ' is visible when focused');
      }
      // Wheel through the actual nested regions: panel stack, map content and compact preview.
      // Reset the starting position only; no scrollIntoView substitutes for the user's wheel.
      const regions = [page.locator('#right-sidebar .sidebar-body'), content,
        map.locator('[data-tactical-preview]'), map.locator('.preview-only-note')];
      for (const region of regions.slice(0, -1)) await region.evaluate(node => { node.scrollTop = 0; });
      for (let index = 0; index < regions.length - 1; index += 1) {
        const owner = regions[index], child = regions[index + 1];
        const steps = await owner.evaluate(node => Math.ceil(node.scrollHeight / 120) + 1);
        for (let step = 0; step < steps; step += 1) {
          const area = await owner.boundingBox(), target = await child.boundingBox();
          const top = Math.max(0, area.y), bottom = Math.min(viewport.height, area.y + area.height);
          if (target.y >= top && target.y + Math.min(target.height, bottom - top) <= bottom) break;
          await page.mouse.move(Math.min(area.x + area.width - 3, viewport.width - 3), (top + bottom) / 2);
          await page.mouse.wheel(0, target.y < top ? -120 : 120);
          await page.evaluate(() => new Promise(requestAnimationFrame));
        }
      }
      assert.equal(await reachable(page, '.preview-only-note'), true, 'wheel scrolling reaches the preview text');
      const queue = await page.locator('.ruleset-queue-panel').boundingBox();
      assert.ok(queue.height < viewport.height * 0.75, 'the lower queue does not take the whole window');
      assert.deepEqual(errors, []);
      await page.close();
    } finally { await browser.close(); }
  });
}

test('an unavailable preview keeps its refusal, and Queue is off with that reason and never queues or executes', async () => {
  const browser = await chromium.launch({ headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors } = await open(browser, { width: 1600, height: 1000 });
    await shortMapWithPreview(page, .5);
    const card = page.locator('[data-panel-id="operations.map"] [data-tactical-preview]');
    const strip = page.locator('[data-panel-id="operations.map"] .map-commit-strip');
    await strip.getByText('Synthetic preview refusal', { exact: true }).waitFor();
    assert.equal(await card.getByText('Synthetic preview refusal', { exact: true }).count(), 0);
    assert.doesNotMatch(await card.innerText(), /queuing adds an unvalidated intent/);
    const before = await page.evaluate(() => JSON.stringify(window.layoutTest.state.panelProjection.surfaces
      .filter(surface => surface.id !== 'sylvia.action-queue')));
    const queue = page.locator('[data-panel-id="operations.map"] .map-commit-strip .ruleset-panel-action');
    assert.equal(await queue.isDisabled(), true);
    assert.equal(await queue.getAttribute('aria-description'), 'Synthetic preview refusal');
    await queue.click({ force: true });
    await page.waitForTimeout(300);
    const after = await page.evaluate(() => ({ revision: window.layoutTest.state.panelProjection.revision,
      projection: JSON.stringify(window.layoutTest.state.panelProjection.surfaces.filter(surface => surface.id !== 'sylvia.action-queue')),
      composed: window.layoutCalls.compose.length, mutations: window.layoutCalls.execute }));
    assert.equal(after.projection, before); assert.equal(after.revision, fixture.revision);
    assert.equal(after.composed, 0);
    assert.equal(after.mutations, 0);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

test('map resize observers are replaced, not accumulated, across renders and leaving', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const { page, errors } = await open(browser, { width: 1600, height: 1000 });
    // Track observers still observing, and every callback delivered for a target out of the page.
    const live = await page.evaluate(() => {
      const active = new Set(), Base = ResizeObserver;
      window.detachedCallbacks = 0;
      window.ResizeObserver = class extends Base {
        constructor(callback) {
          super((entries, observer) => {
            window.detachedCallbacks += entries.filter((entry) => !entry.target.isConnected).length;
            callback(entries, observer);
          });
        }
      };
      const { observe, disconnect } = Base.prototype;
      Base.prototype.observe = function (...args) { active.add(this); return observe.apply(this, args); };
      Base.prototype.disconnect = function () { active.delete(this); return disconnect.call(this); };
      window.liveObservers = active;
      const api = window.layoutTest;
      for (let index = 0; index < 25; index += 1)
        api.renderRulesetPanelProjection({ ...api.state.panelProjection, revision: api.state.panelProjection.revision });
      return active.size;
    });
    const maps = fixture.surfaces.filter((surface) => ['tactical_grid', 'coordinate_map'].includes(surface.renderer)).length;
    assert.ok(live >= 1 && live <= maps, live + ' live map observers after 25 renders');
    // The surviving observer is the current map's: a real resize reaches it and updates its overview.
    await page.locator('[data-map-offview]').click();
    const box = () => page.locator('[data-map-overview-view]').evaluate((node) => node.style.width);
    const before = await box();
    await page.setViewportSize({ width: 1180, height: 900 });
    await page.waitForFunction((value) => document.querySelector('[data-map-overview-view]').style.width !== value, before);
    await page.waitForTimeout(150);
    assert.equal(await page.evaluate(() => window.detachedCallbacks), 0, 'no callback runs for a replaced map');
    await page.evaluate(() => window.layoutTest.renderRulesetPanelProjection(null));
    assert.equal(await page.evaluate(() => window.liveObservers.size), 0, 'clearing the panels disconnects map observers');
    await page.setViewportSize({ width: 1400, height: 900 });
    await page.waitForTimeout(150);
    assert.equal(await page.evaluate(() => window.detachedCallbacks), 0, 'no callback runs after the panels are cleared');
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

test('one thin rail expands in place to Builder sessions, with no second sidebar or context block', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, channel: process.platform === 'win32' ? 'msedge' : undefined });
  try {
    const { page, errors } = await open(browser, { width: 1600, height: 1000 });
    await page.evaluate(() => {
      const { state, renderBuilderChatRail } = window.layoutTest;
      state.builderChats = [{ display_name: 'Harbour heist plan', session: {
        session_id: 'builder-one', role: 'builder', status: 'active', provider_id: 'test', model_id: 'test' } }];
      Object.assign(state.bridge, {
        builder_chat_index: async () => state.builderChats,
        session_context: async () => ({ messages: [] }),
        session_history_page: async () => ({ messages: [], latest_sequence: 0 }),
      });
      renderBuilderChatRail();
    });
    assert.equal(await page.locator('#session-context, #ctx-campaign, #ctx-writer').count(), 0);
    const sidebar = await box(page, '#app-sidebar');
    assert.equal(sidebar.width, 72, 'the rail starts thin');
    assert.equal((await box(page, '#app-rail')).width, sidebar.width, 'the rail is the whole sidebar');
    assert.equal(await page.locator('#left-sidebar').isVisible(), false);
    assert.equal((await box(page, '#play-area')).x, sidebar.x + sidebar.width, 'no second column beside the rail');

    await page.locator('#toggle-left-sidebar-btn').click();
    const wide = await box(page, '#app-sidebar'), rail = await box(page, '#app-rail');
    const drawer = await box(page, '#left-sidebar');
    assert.ok(wide.width > 200, 'expanded in place');
    assert.equal(drawer.x, wide.x, 'Builder sessions share the rail column');
    assert.equal(drawer.width, wide.width);
    assert.ok(drawer.y >= rail.y + rail.height - 1, 'Builder sessions sit beneath the navigation');
    assert.equal((await box(page, '#play-area')).x, wide.x + wide.width);
    assert.equal(await page.locator('#home-btn .rail-label').isVisible(), true);
    assert.equal(await page.locator('[data-builder-session-id="builder-one"]').isVisible(), true,
      'Builder sessions are reachable while a campaign is open');

    // The synthetic shell has no provider, so the composer is disabled; its text is still a saved draft.
    await page.evaluate(() => { document.getElementById('player-input').value = 'Unsent campaign plan'; });
    await page.locator('[data-builder-session-id="builder-one"]').click();
    await page.waitForFunction(() => window.layoutTest.state.activeSessionId === 'builder-one');
    assert.equal(await page.evaluate(() => window.layoutTest.state.activeSessionRole), 'builder');
    assert.equal(await page.evaluate(() => window.layoutTest.state.sessionDrafts.get('layout-gm')?.text),
      'Unsent campaign plan', 'the campaign draft is kept when switching to Builder');
    assert.equal(await page.locator('#toggle-left-sidebar-btn').getAttribute('aria-expanded'), 'true');
    assert.equal(await page.locator('#app-sidebar .portrait-col').count(), 1, 'still one sidebar');

    await page.locator('#toggle-left-sidebar-btn').click();
    assert.equal((await box(page, '#app-sidebar')).width, 72);
    assert.equal(await page.locator('#left-sidebar').isVisible(), false);
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

test('navigating from Play through the rail keeps the open OOC note in the saved draft', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, channel: process.platform === 'win32' ? 'msedge' : undefined });
  try {
    const { page, errors } = await open(browser, { width: 1600, height: 1000 });
    await page.evaluate(() => {
      const { state, renderBuilderChatRail } = window.layoutTest;
      state.builderChats = [{ display_name: 'Harbour heist plan', session: {
        session_id: 'builder-one', role: 'builder', status: 'active', provider_id: 'test', model_id: 'test' } }];
      Object.assign(state.bridge, {
        builder_chat_index: async () => state.builderChats,
        session_context: async () => ({ messages: [] }),
        session_history_page: async () => ({ messages: [], latest_sequence: 0 }),
      });
      renderBuilderChatRail();
      // The synthetic shell has no provider, so the composer is disabled; its contents are still the draft.
      document.getElementById('player-input').value = 'Unsent campaign plan';
      document.getElementById('ooc-input').value = 'Private table note';
      document.getElementById('ooc-note').hidden = false; // admission is provider-gated in this synthetic shell
    });
    await page.locator('#ooc-note summary').click();
    await page.waitForFunction(() => window.layoutTest.state.sessionDrafts.get('layout-gm')?.oocOpen === true);
    await page.locator('#toggle-left-sidebar-btn').click();
    // Keyboard activation of a rail row is a click on that row, outside the OOC note.
    await page.locator('[data-builder-session-id="builder-one"]').focus();
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => window.layoutTest.state.activeSessionId === 'builder-one');
    await page.waitForTimeout(200);
    assert.deepEqual(await page.evaluate(() => window.layoutTest.state.sessionDrafts.get('layout-gm')),
      { text: 'Unsent campaign plan', oocText: 'Private table note', oocOpen: true });
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

test('a click elsewhere in Play still closes the OOC note', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, channel: process.platform === 'win32' ? 'msedge' : undefined });
  try {
    const { page, errors } = await open(browser, { width: 1600, height: 1000 });
    await page.evaluate(() => { document.getElementById('ooc-note').hidden = false; });
    await page.locator('#ooc-note summary').click();
    assert.equal(await page.locator('#ooc-note').evaluate((note) => note.open), true);
    await page.locator('#chronology').click();
    assert.equal(await page.locator('#ooc-note').evaluate((note) => note.open), false);
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

test('at the native minimum window the open OOC note stays inside its composer and Story', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, channel: process.platform === 'win32' ? 'msedge' : undefined });
  try {
    const { page, errors } = await open(browser, { width: 960, height: 640 });
    await page.evaluate(() => { document.getElementById('ooc-note').hidden = false; });
    await page.locator('#ooc-note summary').click();
    const popover = await box(page, '.ooc-note-popover'), composer = await box(page, '.input-composer');
    const story = await box(page, '.chronology-col'), field = await box(page, '#ooc-input');
    assert.ok(composer.width < 360, `composer is narrower than the popover's preferred width (${composer.width})`);
    assert.ok(popover.x >= composer.x && popover.x + popover.width <= composer.x + composer.width + 0.5,
      `popover ${popover.x}+${popover.width} inside composer ${composer.x}+${composer.width}`);
    assert.ok(popover.x + popover.width <= story.x + story.width + 0.5, 'popover border inside Story');
    assert.ok(field.width >= 200, `the OOC field stays readable (${field.width}px)`);
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

test('choosing or refreshing a Builder session keeps keyboard focus on its row', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, channel: process.platform === 'win32' ? 'msedge' : undefined });
  try {
    const { page, errors } = await open(browser, { width: 1600, height: 1000 });
    await page.evaluate(() => {
      const { state, renderBuilderChatRail } = window.layoutTest;
      state.builderChats = ['one', 'two'].map((id) => ({ display_name: `Builder ${id}`, session: {
        session_id: `builder-${id}`, role: 'builder', status: 'active', provider_id: 'test', model_id: 'test' } }));
      Object.assign(state.bridge, {
        builder_chat_index: async () => state.builderChats,
        session_context: async () => ({ messages: [] }),
        session_history_page: async () => ({ messages: [], latest_sequence: 0 }),
      });
      renderBuilderChatRail();
    });
    await page.locator('#toggle-left-sidebar-btn').click();
    const focused = () => page.evaluate(() => ({ id: document.activeElement?.dataset?.builderSessionId || null,
      tag: document.activeElement?.tagName, row: document.activeElement?.closest('.builder-chat-row')
        ?.querySelector('[data-builder-session-id]')?.dataset.builderSessionId || null }));
    // Enter on a row opens it; the list re-renders with the new active row.
    await page.locator('[data-builder-session-id="builder-two"]').focus();
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => window.layoutTest.state.activeSessionId === 'builder-two');
    await page.waitForTimeout(200);
    assert.deepEqual(await focused(), { id: 'builder-two', tag: 'BUTTON', row: 'builder-two' });
    // A later list refresh (for example a renamed session) keeps focus on the same row's actions toggle.
    await page.keyboard.press('Tab');
    assert.deepEqual(await focused(), { id: null, tag: 'SUMMARY', row: 'builder-two' });
    await page.evaluate(() => {
      const { state, renderBuilderChatRail } = window.layoutTest;
      state.builderChats[1].display_name = 'Builder two renamed';
      renderBuilderChatRail();
    });
    assert.deepEqual(await focused(), { id: null, tag: 'SUMMARY', row: 'builder-two' });
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

test('the tactical grid is one Tab stop; arrows move focus without selecting and Enter still selects', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, channel: process.platform === 'win32' ? 'msedge' : undefined });
  try {
    const { page, errors } = await open(browser, { width: 1600, height: 1000 });
    await page.evaluate(() => {
      const api = window.layoutTest;
      const surface = api.state.panelProjection.surfaces.find((item) => item.renderer === 'tactical_grid');
      api.updateTacticalSelection(surface, { actor: 'vesper' });
      api.renderRulesetPanelProjection(api.state.panelProjection);
    });
    const grid = () => page.evaluate(() => {
      const cells = [...document.querySelectorAll('.ruleset-map-panel [data-tactical-cell]')];
      const surface = window.layoutTest.state.panelProjection.surfaces.find((item) => item.renderer === 'tactical_grid');
      return { cells: cells.length, tabbable: cells.filter((cell) => cell.tabIndex >= 0).map((cell) => cell.dataset.tacticalCell),
        pressed: cells.filter((cell) => cell.getAttribute('aria-pressed') === 'true').map((cell) => cell.dataset.tacticalCell),
        focused: document.activeElement?.dataset?.tacticalCell || null,
        destination: window.layoutTest.state.tacticalSelections?.[surface.id]?.destination || null,
        queueVersion: window.layoutTest.state.actionSequence?.version };
    });
    const before = await grid();
    assert.equal(before.cells, 3600);
    assert.deepEqual(before.tabbable, ['2,2'], 'one Tab stop, at the acting unit');
    // Tab into the map from its scroll area: the next cell reached is the single entry cell.
    await page.locator('.ruleset-map-panel .tactical-scroll').first().focus();
    let presses = 0;
    while (!(await grid()).focused && presses < 15) { await page.keyboard.press('Tab'); presses += 1; }
    assert.equal((await grid()).focused, '2,2');
    assert.equal(await page.evaluate(() => getComputedStyle(document.activeElement).outlineOffset), '-2px',
      'the focus ring is drawn inside the cell so map edges cannot clip it');
    await page.keyboard.press('ArrowRight');
    for (let i = 0; i < 4; i += 1) await page.keyboard.press('ArrowUp');
    const moved = await grid();
    assert.equal(moved.focused, '3,0', 'arrows move focus and stop at the map edge');
    assert.deepEqual(moved.tabbable, ['3,0']);
    assert.deepEqual(moved.pressed, [], 'arrow keys never select a cell');
    assert.equal(moved.destination, null);
    assert.equal(moved.queueVersion, before.queueVersion);
    await page.keyboard.press('Enter');
    const chosen = await grid();
    assert.deepEqual(chosen.pressed, ['3,0'], 'Enter selects the focused cell');
    assert.deepEqual(chosen.destination, [3, 0]);
    assert.equal(chosen.focused, '3,0', 'focus survives the selection re-render');
    assert.deepEqual(chosen.tabbable, ['3,0']);
    await page.keyboard.press('Tab');
    assert.equal((await grid()).focused, null, 'Tab leaves the grid in one press');
    await page.keyboard.press('Shift+Tab');
    assert.equal((await grid()).focused, '3,0', 'Shift+Tab returns to the remembered cell');
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

test('the grid remembers its keyboard cell across a panel reset, per campaign and session', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, channel: process.platform === 'win32' ? 'msedge' : undefined });
  try {
    const { page, errors } = await open(browser, { width: 1600, height: 1000 });
    const tabbable = () => page.evaluate(() => [...document.querySelectorAll('.ruleset-map-panel [data-tactical-cell]')]
      .filter((cell) => cell.tabIndex >= 0).map((cell) => cell.dataset.tacticalCell));
    await page.locator('.ruleset-map-panel [data-tactical-cell="0,0"]').first().focus();
    await page.keyboard.press('ArrowRight'); await page.keyboard.press('ArrowRight'); await page.keyboard.press('ArrowDown');
    assert.deepEqual(await tabbable(), ['2,1']);
    // Opening Builder resets the panels (views and selections) before the campaign returns.
    const reset = (session) => page.evaluate((sessionId) => {
      const api = window.layoutTest;
      const projection = api.state.panelProjection;
      api.gamePanels().leave();
      api.state.activeSessionId = sessionId;
      api.renderRulesetPanelProjection(projection);
    }, session);
    await reset('layout-gm');
    assert.deepEqual(await tabbable(), ['2,1'], 'the same campaign and session return to the remembered cell');
    await reset('other-session');
    assert.notDeepEqual(await tabbable(), ['2,1'], 'another session does not inherit the cell');
    assert.equal((await tabbable()).length, 1);
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

test('arrow travel keeps the focused grid cell wholly inside the visible map', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, channel: process.platform === 'win32' ? 'msedge' : undefined });
  try {
    // About 200% zoom of a 1600x1000 window: the map shows only a few cells at a time.
    const { page, errors } = await open(browser, { width: 800, height: 500 });
    await page.locator('.ruleset-map-panel [data-tactical-cell="0,0"]').first().focus();
    const contained = () => page.evaluate(() => {
      const cell = document.activeElement;
      const scroll = cell.closest('.tactical-scroll');
      const c = cell.getBoundingClientRect(), s = scroll.getBoundingClientRect();
      const left = s.left + scroll.clientLeft, top = s.top + scroll.clientTop;
      return { cell: cell.dataset.tacticalCell, scrollLeft: Math.round(scroll.scrollLeft),
        inside: c.left >= left - 0.5 && c.right <= left + scroll.clientWidth + 0.5 &&
          c.top >= top - 0.5 && c.bottom <= top + scroll.clientHeight + 0.5 };
    });
    for (let i = 0; i < 25; i += 1) await page.keyboard.press('ArrowRight');
    for (let i = 0; i < 12; i += 1) await page.keyboard.press('ArrowDown');
    const after = await contained();
    assert.equal(after.cell, '25,12');
    assert.ok(after.scrollLeft > 0, 'the map scrolled to follow focus');
    assert.equal(after.inside, true, `focused cell is clipped: ${JSON.stringify(after)}`);
    assert.deepEqual(errors, []);
    await page.close();
  } finally { await browser.close(); }
});

// The title's ··· menu sits beside the title at the window's left: it opens inside the window, with
// every item reachable, at any window size.
test('the session menu opens inside the window at any size, every item reachable', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await chromium.launch({ headless: true, channel: process.platform === 'win32' ? 'msedge' : undefined });
  try {
    for (const viewport of [{ width: 1920, height: 1032 }, { width: 960, height: 640 }, { width: 390, height: 844 }]) {
      const { page, errors } = await open(browser, viewport);
      await page.evaluate(() => {
        document.getElementById('campaign-sequel-btn').hidden = false;
        document.getElementById('compact-context-btn').disabled = false;
      });
      await page.locator('#session-menu summary').click();
      const popover = await box(page, '.session-menu-popover');
      assert.ok(popover.x >= 0 && popover.x + popover.width <= viewport.width + 0.5,
        `${viewport.width}px: menu ${popover.x}+${popover.width} inside the window`);
      for (const id of ['compact-context-btn', 'campaign-sequel-btn']) {
        const item = await box(page, `#${id}`);
        assert.ok(item.x >= 0 && item.x + item.width <= viewport.width + 0.5, `${viewport.width}px: #${id} is in view`);
      }
      await page.locator('#compact-context-btn').click({ trial: true });
      assert.deepEqual(errors, []);
      await page.close();
    }
  } finally { await browser.close(); }
});
