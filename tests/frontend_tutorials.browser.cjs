// Shipped-shell component journeys with synthetic data; no real provider or desktop access.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant } = require('./browser_timeouts.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const { lessons, mainLessons, expressions } = require('../src-tauri/frontend/tutorials.js');
const { frontendFile } = require('./frontend_sources.cjs');

test('every lesson expression resolves to preserved, explicitly packaged artwork', () => {
  const inventory = JSON.parse(fs.readFileSync(path.join(frontend, '../webui-data-files.json'), 'utf8'));
  const provenance = JSON.parse(fs.readFileSync(path.join(frontend, '../../branding/sprites/provenance.json'), 'utf8'));
  const crops = new Set(provenance.sprites.map(sprite => sprite.file.replace('src-tauri/frontend/', '')));
  for (const [id, lesson] of Object.entries(lessons)) {
    assert.equal(expressions[id].length, lesson.steps.length, id);
    for (const pose of expressions[id]) {
      for (const expression of pose === 'point' ? ['point-left-full', 'point-right-full', 'presenting'] : [pose]) {
        const file = 'assets/tutorial/sylvia-' + expression + '.png';
        assert.ok(crops.has(file), file);
        assert.ok(inventory.files.includes(file), file);
      }
    }
  }
});

// The player chooses the adventure, so a lesson that describes one is wrong whenever another is chosen.
test('no lesson names an adventure', () => {
  const titles = JSON.parse(fs.readFileSync(path.join(__dirname, '../campaign-plans/catalogue.json'), 'utf8'))
    .map(row => row.title);
  assert.ok(titles.length > 0);
  for (const [id, lesson] of Object.entries(lessons)) {
    const words = JSON.stringify(lesson).toLowerCase();
    assert.deepEqual(titles.filter(title => words.includes(title.toLowerCase())), [], id);
  }
});

async function fixture(browser, { legacy, saved, existing = false, configured = false, brokenStorage = false,
  library = [] } = {}) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const page = await context.newPage();
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await page.addInitScript(({ legacy, saved, brokenStorage }) => {
    if (legacy) localStorage.setItem('sylvia-gm-home-tutorial-v1', JSON.stringify(legacy));
    if (saved) localStorage.setItem('sylvia-gm-tutorials-v1', JSON.stringify(saved));
    if (brokenStorage) {
      Storage.prototype.getItem = () => { throw new Error('Unavailable storage'); };
      Storage.prototype.setItem = () => { throw new Error('Unavailable storage'); };
    }
  }, { legacy, saved, brokenStorage });
  await page.route('https://sylvia-tutorial.test/**', async route => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.resolve(frontend, name);
    if (!file.startsWith(frontend + path.sep) || !fs.existsSync(file)) return route.abort();
    const body = frontendFile(name, { init: false, expose: { tutorialTest: ['state', 'wireControls', 'showHome', 'showSessionView',
      'ensureSessionActivity', 'openSettings', 'showSettingsTab', 'refreshSessionInputAdmission'] },
      inject: [['controllers', 'window.tutorialTest = { controller: () => controllers.tutorials };']] });
    await route.fulfill({ body, contentType: name.endsWith('.js') ? 'text/javascript' :
      name.endsWith('.css') ? 'text/css' : name.endsWith('.png') ? 'image/png' : 'text/html' });
  });
  await page.goto('https://sylvia-tutorial.test/');
  await page.evaluate(({ existing, configured, library }) => {
    const { state, wireControls, showHome } = window.tutorialTest;
    document.getElementById('connecting-overlay').style.display = 'none';
    document.getElementById('session-frame').style.display = 'flex';
    state.campaignIndexStatus = 'ready';
    state.campaigns = existing ? [{ campaign_id: 'synthetic', display_name: 'Synthetic adventure',
      lifecycle: 'active', sessions: [] }] : [];
    state.providerSettings = { presets: [
      { provider_id: 'openai', name: 'OpenAI', mode: 'remote', credential_required: true, base_url: 'https://api.example.test' },
      { provider_id: 'ollama', name: 'Ollama', mode: 'local', credential_required: false, endpoint_editable: true, base_url: 'http://localhost:11434' },
    ], configured: [], default_model: configured ? { provider_id: 'fixture', model_id: 'fixture' } : null };
    state.modelChoices = configured ? [{ provider_id: 'fixture', model_id: 'fixture' }] : [];
    window.commandCalls = [];
    state.bridge = {
      chatgpt_connection: async action => { window.commandCalls.push(action); return { signed_in: false }; },
      campaign_creation_catalog: async () => library,
      ready_campaign_catalog: async () => [{
        id: 'last-cart-through', title: 'Last Cart Through', summary: 'A driver needs help.',
        content_sha256: 'synthetic', party: [{ name: 'Bram', role: 'player_character',
          classes: [{ id: 'fighter', level: 2 }], summary: 'Prepared character' }],
      }],
      start_ready_campaign: async () => { window.commandCalls.push('start'); throw new Error('Synthetic interruption'); },
      submit_session_input: async () => { window.commandCalls.push('submit'); },
    };
    wireControls();
    showHome();
  }, { existing, configured, library });
  return { page, context, errors };
}
async function next(page) { await page.locator('#tutorial-next-btn').click(); }
async function pause(page) { await page.locator('#tutorial-pause-btn').click(); }
async function start(page, id) { await page.evaluate(id => window.tutorialTest.controller().start(id), id); }
// The guide repositions in the animation frame that its resize listener schedules, so a resized
// layout is measured only after that frame has run.
async function resizeTo(page, viewport) {
  await page.setViewportSize(viewport);
  await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
}
async function session(page, { role = 'dm', ruleset = '', interview = false } = {}) {
  await page.evaluate(({ role, ruleset, interview }) => {
    const { state, showSessionView, ensureSessionActivity, refreshSessionInputAdmission } = window.tutorialTest;
    state.activeSessionId = 'synthetic-session';
    state.activeSessionRole = role;
    state.activeCampaignId = role === 'dm' || interview ? 'synthetic' : null;
    state.constructionDraftId = interview ? 'synthetic' : null;
    state.campaigns = [{ campaign_id: 'synthetic', ruleset_id: ruleset, lifecycle: 'active',
      sessions: [{ session_id: 'synthetic-session', role, status: 'active', provider_id: 'fixture', model_id: 'fixture' }] }];
    if (role === 'builder' && !interview) state.builderChats = [{ display_name: 'Synthetic Builder', session: {
      session_id: 'synthetic-session', role, status: 'active', provider_id: 'fixture', model_id: 'fixture',
    } }];
    state.panelProjection = { campaign_id: 'synthetic', ruleset_id: ruleset, surfaces: [] };
    ensureSessionActivity({ sessionId: state.activeSessionId, sessionRole: role, campaignId: state.activeCampaignId });
    showSessionView();
    document.getElementById('ruleset-panel-host').hidden = false;
    document.getElementById('view-switch').hidden = false;
    document.getElementById('ruleset-panels').innerHTML =
      '<button type="button" data-tactical-action="move">Move</button><button type="button" data-panel-menu="fixture">Arrange</button>';
    refreshSessionInputAdmission();
  }, { role, ruleset, interview });
}
async function screenshot(page, name) {
  if (!process.env.SYLVIA_TUTORIAL_SCREENSHOTS) return;
  fs.mkdirSync(process.env.SYLVIA_TUTORIAL_SCREENSHOTS, { recursive: true });
  await page.screenshot({ path: path.join(process.env.SYLVIA_TUTORIAL_SCREENSHOTS, name + '.png') });
}

test('optional tutorial suite in the shipped shell', { timeout: 120000 }, async t => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    await t.test('fresh welcome is optional, persistent, and introduces all independent lessons', async () => {
      const { page, context, errors } = await fixture(browser);
      await page.locator('#tutorial-welcome').waitFor({ state: 'visible' });
      await screenshot(page, 'welcome-desktop');
      await page.locator('#tutorial-welcome-explore').click();
      await page.locator('#home-tutorials-btn').click();
      assert.equal(await page.locator('.tutorial-lesson').count(), 13);
      for (const id of mainLessons) assert.ok(await page.getByText(lessons[id].title, { exact: true }).count());
      await screenshot(page, 'tutorial-library-desktop');
      await page.locator('#tutorial-hub-close').click();
      await page.evaluate(() => window.tutorialTest.showHome());
      assert.equal(await page.locator('#tutorial-welcome').isVisible(), false);
      assert.deepEqual(await page.evaluate(() => window.commandCalls), []);
      assert.deepEqual(errors, []);
      await context.close();
    });
    await t.test('direct subscription help needs no welcome or battle and never starts authentication', async () => {
      const { page, context, errors } = await fixture(browser, { existing: true });
      await page.evaluate(() => window.tutorialTest.openSettings('accounts'));
      await page.locator('[data-tutorial-offer="subscription"]').click();
      assert.match(await page.locator('#tutorial-title').innerText(), /ChatGPT account/);
      await next(page);
      assert.match(await page.locator('#tutorial-title').innerText(), /Sign in/);
      assert.equal(await page.locator('#tutorial-next-btn').isDisabled(), true);
      assert.deepEqual(await page.evaluate(() => window.commandCalls), ['status', 'status']);
      await resizeTo(page, { width: 420, height: 800 });
      await screenshot(page, 'subscription-guide-narrow');
      const card = await page.locator('.tutorial-card').boundingBox();
      assert.ok(card.x >= 0 && card.x + card.width <= 421);
      await pause(page);
      const saved = await page.evaluate(() => JSON.parse(localStorage.getItem('sylvia-gm-tutorials-v1')));
      assert.equal(saved.lessons.subscription.index, 1);
      await start(page, 'subscription');
      assert.match(await page.locator('#tutorial-title').innerText(), /Sign in/);
      assert.deepEqual(errors, []);
      await context.close();
    });
    await t.test('the Claude lesson follows the Accounts page and names its controls as the page does', async () => {
      const { page, context, errors } = await fixture(browser, { existing: true });
      await page.evaluate(() => {
        const { bridge } = window.tutorialTest.state;
        window.claudeCalls = [];
        bridge.claude_connection = async action => {
          window.claudeCalls.push(action);
          return { supported: true, installed: true, signed_in: action === 'login', auth_method: 'claude.ai', billing: 'subscription' };
        };
      });
      await start(page, 'connect');
      await next(page);
      // The same order as the Models page.
      assert.deepEqual(await page.locator('#tutorial-routes button').allInnerTexts(),
        ['ChatGPT subscription', 'Claude subscription', 'API service', 'Local model server']);
      await screenshot(page, 'connect-choices');
      await page.locator('#tutorial-routes').getByText('Claude subscription', { exact: true }).click();
      assert.match(await page.locator('#tutorial-title').innerText(), /Use your Claude account/);
      assert.equal(await page.locator('#account-view-claude').isVisible(), true);
      assert.equal(await page.locator('#account-view-chatgpt').isVisible(), false);
      const words = lessons.claude.steps.map(item => item.copy).join(' ');
      const named = await page.evaluate(() => ['status', 'install', 'login', 'add_model'].map(action =>
        document.querySelector(`[data-claude-action="${action}"]:not([data-claude-account])`).textContent.trim()));
      for (const label of named) assert.ok(words.includes(label), label);
      assert.deepEqual(named, ['Check Claude Code', 'Install Claude Code for Sylvia', 'Sign in with Claude Code', 'Add model']);
      assert.match(await page.locator('#claude-install-help').textContent(), /few hundred MB/);
      await next(page);
      assert.match(await page.locator('#tutorial-title').innerText(), /Set up Claude Code and sign in/);
      assert.equal(await page.locator('#tutorial-next-btn').isDisabled(), true);
      // The lesson starts nothing by itself.
      assert.deepEqual(await page.evaluate(() => window.claudeCalls), []);
      await screenshot(page, 'claude-sign-in');
      await page.locator('[data-claude-action="status"]').click();
      await page.locator('[data-claude-action="login"]:not([data-claude-account])').click();
      await page.waitForFunction(() => document.getElementById('tutorial-title').textContent === 'Add a model');
      await screenshot(page, 'claude-add-model');
      await page.evaluate(() => {
        const { state, controller } = window.tutorialTest;
        state.modelChoices = [{ provider_id: 'mine', model_id: 'sonnet' }];
        state.providerSettings.configured = [{ provider_id: 'mine', preset_id: 'claude_runtime', models: [{ id: 'sonnet' }] }];
        controller().refresh();
      });
      await page.waitForFunction(() => document.getElementById('tutorial-title').textContent === 'Use it for new chats');
      assert.deepEqual(errors, []);
      await context.close();
    });
    await t.test('with nothing connected the default step leads back to the choices', async () => {
      const { page, context, errors } = await fixture(browser, { existing: true });
      await start(page, 'connect');
      await next(page);
      await next(page);
      assert.match(await page.locator('#tutorial-title').innerText(), /Set your default/);
      assert.match(await page.locator('#tutorial-copy').innerText(), /nothing is connected/);
      assert.equal(await page.locator('#tutorial-waiting').innerText(), '');
      await screenshot(page, 'connect-nothing-yet');
      await page.getByRole('button', { name: 'Choose a connection' }).click();
      assert.match(await page.locator('#tutorial-title').innerText(), /Choose a connection/);
      await next(page);
      await page.evaluate(() => {
        const { state, controller } = window.tutorialTest;
        state.modelChoices = [{ provider_id: 'fixture', model_id: 'fixture' }];
        controller().refresh();
      });
      await page.waitForFunction(() => /Found a model you like/.test(document.getElementById('tutorial-copy').textContent));
      assert.equal(await page.locator('#tutorial-routes button').count(), 0);
      assert.equal(await page.locator('#tutorial-waiting').innerText(), 'Save a default model to continue.');
      assert.deepEqual(errors, []);
      await context.close();
    });
    await t.test('guided start recognizes an existing model and Start is always the player’s action', async () => {
      const { page, context, errors } = await fixture(browser, { configured: true });
      await page.locator('#tutorial-welcome-play').click();
      assert.equal(await page.locator('#ready-campaign-dialog').isVisible(), true);
      assert.equal(await page.locator('#home-tutorial').evaluate(el => el.parentElement.id), 'ready-campaign-dialog');
      await screenshot(page, 'ready-campaign-guide');
      await next(page); await next(page); await next(page);
      assert.equal(await page.locator('#tutorial-next-btn').isDisabled(), true);
      assert.deepEqual(await page.evaluate(() => window.commandCalls), []);
      await page.locator('#ready-campaign-start').click();
      // Start first offers the Game Master's model, effort and speed; nothing is sent yet.
      assert.equal(await page.locator('#chat-start-dialog').isVisible(), true);
      assert.deepEqual(await page.evaluate(() => window.commandCalls), []);
      await page.locator('#chat-start-confirm').click();
      assert.deepEqual(await page.evaluate(() => window.commandCalls), ['start']);
      assert.match(await page.locator('#ready-campaign-status').innerText(), /retry resumes the same copy/i);
      assert.match(await page.locator('#tutorial-title').innerText(), /Start when/);
      await pause(page);
      await context.close();
      assert.deepEqual(errors, []);
    });
    await t.test('all main lessons can be read independently without any game mutations', async () => {
      const { page, context, errors } = await fixture(browser, { existing: true });
      for (const id of mainLessons) {
        await start(page, id);
        for (let index = 0; index < lessons[id].steps.length; index += 1) {
          if (await page.locator('#tutorial-skip-step-btn').isVisible()) await page.locator('#tutorial-skip-step-btn').click();
          else await next(page);
        }
        await page.locator('#tutorial-finished').waitFor({ state: 'visible' });
        assert.equal(await page.locator('#tutorial-continue-btn').isVisible(), false);
        await page.locator('#tutorial-finished-close').click();
      }
      assert.deepEqual(await page.evaluate(() => window.commandCalls), []);
      assert.deepEqual(errors, []);
      await context.close();
    });
    await t.test('legacy completion and skipped preferences survive; malformed progress is bounded', async () => {
      for (const status of ['completed', 'skipped']) {
        const { page, context } = await fixture(browser, { legacy: { status, step: 3 } });
        assert.equal(await page.locator('#tutorial-welcome').isVisible(), false);
        const saved = await page.evaluate(() => JSON.parse(localStorage.getItem('sylvia-gm-tutorials-v1')));
        assert.equal(saved.lessons.home.status, status);
        assert.equal(await page.evaluate(() => JSON.parse(localStorage.getItem('sylvia-gm-home-tutorial-v1')).status), status);
        await context.close();
      }
      const { page, context, errors } = await fixture(browser, { saved: {
        welcomeSeen: true, lessons: { home: { status: 'in_progress', index: 999999 }, unknown: { status: 'completed' } },
      } });
      await start(page, 'home');
      assert.match(await page.locator('#tutorial-title').innerText(), /Settings/);
      assert.deepEqual(errors, []);
      await context.close();
    });
    await t.test('missing storage does not block onboarding or navigation', async () => {
      const { page, context, errors } = await fixture(browser, { brokenStorage: true });
      await page.locator('#tutorial-welcome-explore').click();
      await start(page, 'home');
      await next(page);
      await pause(page);
      await page.locator('#home-tutorials-btn').click();
      assert.equal(await page.locator('.tutorial-lesson').count(), 13);
      assert.deepEqual(errors, []);
      await context.close();
    });
    await t.test('subscription, Claude, API and local guides are independently reachable', async () => {
      const { page, context, errors } = await fixture(browser, { existing: true });
      for (const id of ['subscription', 'claude', 'api', 'local']) {
        await start(page, id);
        assert.equal(await page.locator('#home-tutorial').isVisible(), true);
        await pause(page);
      }
      assert.ok((await page.evaluate(() => window.commandCalls)).every(action => action === 'status'));
      assert.deepEqual(errors, []);
      await context.close();
    });
    await t.test('first-scene lesson observes the selected session and real OOC interaction', async () => {
      const { page, context, errors } = await fixture(browser, { existing: true });
      await session(page);
      await start(page, 'play');
      assert.match(await page.locator('#tutorial-title').innerText(), /Read the scene/);
      await next(page);
      await page.evaluate(() => window.tutorialTest.controller().notify('player-message', 'background-session'));
      assert.match(await page.locator('#tutorial-title').innerText(), /Make your first choice/);
      assert.equal(await page.locator('#tutorial-next-btn').isDisabled(), true);
      await page.evaluate(() => window.tutorialTest.controller().notify('player-message', 'synthetic-session'));
      await page.locator('#ooc-note > summary').click();
      assert.match(await page.locator('#tutorial-title').innerText(), /Check your character/);
      await next(page);
      assert.equal(await page.locator('#tutorial-finished').isVisible(), true);
      assert.deepEqual(await page.evaluate(() => window.commandCalls), []);
      assert.deepEqual(errors, []);
      await context.close();
    });
    await t.test('combat guidance respects the Ruleset and waits for a committed action', async () => {
      const { page, context, errors } = await fixture(browser, { existing: true });
      await session(page);
      await start(page, 'combat');
      assert.match(await page.locator('#tutorial-title').innerText(), /Learn during/);
      assert.equal(await page.locator('#tutorial-next-btn').isDisabled(), true);
      assert.equal(await page.locator('[data-tutorial-offer="combat"]').isVisible(), false);
      await pause(page);
      await session(page, { ruleset: 'sylvia.srd-lite.bg3' });
      await start(page, 'combat');
      // Out of a fight the lesson waits on its first step: no map to point at, nothing to try.
      assert.match(await page.locator('#tutorial-title').innerText(), /Learn during a fight/);
      assert.match(await page.locator('#tutorial-step').innerText(), /1 \/ 6/);
      assert.match(await page.locator('#tutorial-waiting').innerText(), /next fight starts/);
      assert.equal(await page.locator('#tutorial-action-btn').isVisible(), false, 'no "Choose a campaign" inside one');
      assert.equal(await page.locator('#tutorial-next-btn').isDisabled(), true);
      // A fight starts: the map shows its tokens and the lesson moves on by itself.
      await page.evaluate(() => {
        document.getElementById('ruleset-panels').insertAdjacentHTML('beforeend',
          '<button type="button" data-tactical-entity="hero" data-tactical-actor="hero">Hero</button>');
        window.tutorialTest.controller().refresh();
      });
      await page.waitForFunction(() => /Find the map/.test(document.getElementById('tutorial-title').textContent));
      assert.match(await page.locator('#tutorial-waiting').innerText(), /Already done: Learn during a fight/);
      await next(page);
      await page.locator('[data-tactical-action="move"]').click();
      assert.match(await page.locator('#tutorial-title').innerText(), /Spend actions/);
      await page.evaluate(() => window.tutorialTest.controller().notify('action-committed', 'background-session'));
      assert.match(await page.locator('#tutorial-title').innerText(), /Spend actions/);
      await page.evaluate(() => window.tutorialTest.controller().notify('action-committed', 'synthetic-session'));
      assert.match(await page.locator('#tutorial-title').innerText(), /Read the result/);
      await next(page); await next(page);
      assert.equal(await page.locator('#tutorial-finished').isVisible(), true);
      assert.deepEqual(await page.evaluate(() => window.commandCalls), []);
      assert.deepEqual(errors, []);
      await context.close();
    });
    await t.test('lesson text names buttons as they read and never a trademarked game', async () => {
      const text = JSON.stringify(lessons);
      assert.doesNotMatch(text, /D&D|Dungeons/);
      assert.doesNotMatch(text, /Save model\b|Save default\b/, 'buttons read "Add model" and "Save defaults"');
      const html = fs.readFileSync(path.join(frontend, 'app.html'), 'utf8');
      for (const label of ['Add model', 'Save defaults']) assert.ok(html.includes(label), label);
    });
    await t.test('at 1920x1032 the guide never covers its target, nearby controls or the newest story', async () => {
      const { page, context, errors } = await fixture(browser, { existing: true });
      await resizeTo(page, { width: 1920, height: 1032 });
      // What the guide covers: its target, any other visible control, and the lower half of Story.
      const covered = () => page.evaluate(() => {
        const overlay = document.getElementById('home-tutorial');
        const parts = [document.getElementById('tutorial-sylvia'), document.querySelector('.tutorial-card')]
          .map(part => part.getBoundingClientRect());
        const hits = box => parts.some(part => Math.min(part.right, box.right) - Math.max(part.left, box.left) > 1 &&
          Math.min(part.bottom, box.bottom) - Math.max(part.top, box.top) > 1);
        const scope = overlay.parentElement.matches('dialog[open]') ? overlay.parentElement : document.body;
        const shown = element => element.getClientRects().length && !element.closest('[hidden]');
        const controls = [...scope.querySelectorAll('button, input, select, textarea, summary')]
          .filter(element => !overlay.contains(element) && shown(element))
          .filter(element => hits(element.getBoundingClientRect()))
          .map(element => element.id || element.textContent.trim().slice(0, 30));
        // The ring slides between steps, so its final place is the one the guide set, not where
        // the slide has reached.
        const light = document.getElementById('tutorial-spotlight');
        const ring = ['left', 'top', 'width', 'height'].map(side => parseFloat(light.style[side]));
        const target = light.hidden ? null : { left: ring[0], top: ring[1], right: ring[0] + ring[2],
          bottom: ring[1] + ring[3] };
        const story = document.getElementById('chronology');
        const storyBox = story.getClientRects().length && scope === document.body ? story.getBoundingClientRect() : null;
        const newest = storyBox && { left: storyBox.left, right: storyBox.right,
          top: storyBox.top + storyBox.height / 2, bottom: storyBox.bottom };
        return { controls, target: Boolean(target && hits(target)), newest: Boolean(newest && hits(newest)),
          count: document.querySelector('#tutorial-step .tutorial-step-count').getClientRects().length,
          action: document.getElementById('tutorial-action-btn').hidden ? null :
            document.getElementById('tutorial-action-btn').textContent };
      });
      // Accounts: saving a ChatGPT model, signed in, with the Accounts page already open.
      await page.evaluate(() => {
        window.tutorialTest.state.bridge.chatgpt_connection = async () => ({ signed_in: true, account_label: 'player@example.test',
          models: [{ id: 'model-a', display_name: 'Model A' }] });
        window.tutorialTest.openSettings('accounts');
      });
      await start(page, 'subscription');
      await next(page);
      await page.evaluate(() => window.tutorialTest.controller().refresh());
      let seen = await covered();
      await page.waitForTimeout(600);
      await screenshot(page, 'guide-subscription-1920');
      assert.equal(seen.target, false, 'the guide is clear of its target');
      assert.deepEqual(seen.controls, [], 'the guide covers no control');
      // Models: the default for new chats, with Models open.
      await page.evaluate(() => window.tutorialTest.openSettings('models'));
      await start(page, 'connect');
      await next(page); await next(page);
      await page.waitForFunction(() => /Set your default/.test(document.getElementById('tutorial-title').textContent));
      seen = await covered();
      await page.waitForTimeout(600);
      await screenshot(page, 'guide-models-default-1920');
      assert.equal(seen.action, null, 'no "Open Models" while Models is open');
      assert.equal(seen.target, false);
      assert.deepEqual(seen.controls, []);
      await pause(page);
      // Play: the first choice, with a long story above the message box.
      await session(page);
      await page.evaluate(() => {
        document.getElementById('settings-overlay').hidden = true;
        document.getElementById('chronology').innerHTML = Array.from({ length: 30 }, (_, index) =>
          `<div class="story-card talk"><p>Story paragraph ${index + 1}. The road bends between old stone walls.</p></div>`).join('');
        const story = document.getElementById('chronology');
        story.scrollTop = story.scrollHeight;
      });
      await start(page, 'play');
      await next(page);
      await page.waitForFunction(() => /Make your first choice/.test(document.getElementById('tutorial-title').textContent));
      seen = await covered();
      await page.waitForTimeout(600);
      await screenshot(page, 'guide-play-first-choice-1920');
      assert.equal(seen.target, false, 'the message box stays clear');
      assert.equal(seen.newest, false, 'the newest story stays clear');
      assert.equal(seen.count, 1, 'the step count sits on one line');
      assert.deepEqual(errors, []);
      await context.close();
    });
    // The guided start leads to an adventure; the player may take another way into a campaign.
    for (const way of ['the Ready campaigns lesson', 'no lesson']) {
      await t.test(`after a campaign started through ${way}, the guided start goes on to playing it`, async () => {
        const { page, context, errors } = await fixture(browser, { configured: true,
          library: [{ kind: 'campaign_plan', id: 'lantern', title: 'The Lantern Errand',
            summary: 'A lantern goes up a hill.', starter: { pitch: 'Carry one lantern up one hill.' } }] });
        await page.evaluate(() => {
          const { state } = window.tutorialTest;
          const campaign = { campaign_id: 'copy', display_name: 'My copy', lifecycle: 'active', availability: 'ready',
            sessions: [{ session_id: 'copy-dm', role: 'dm', status: 'active', provider_id: 'fixture', model_id: 'fixture' }] };
          let started = false;
          Object.assign(state.bridge, {
            start_ready_campaign: async () => {
              window.commandCalls.push('start');
              started = true;
              return { local_ready: true, campaign_id: 'copy', dm_session_id: 'copy-dm', dm_turn_id: 'turn', dm_attempt_id: 'attempt' };
            },
            campaign_index: async () => (started ? [campaign] : []),
            builder_chat_index: async () => [],
            snapshot: async () => ({ campaign_id: 'copy', revision: 0, lifecycle: 'active', display_name: 'My copy' }),
            session_context: async () => ({ session: campaign.sessions[0], messages: [] }),
            session_history_page: async () => ({ messages: [], latest_sequence: 0 }),
          });
        });
        const heading = (text) => page.waitForFunction(
          (wanted) => document.getElementById('tutorial-title').textContent === wanted, text);
        await page.locator('#tutorial-welcome-play').click();
        await heading('Pick your adventure');
        await pause(page);
        if (way === 'no lesson') {
          await session(page);
          await page.waitForFunction(() => JSON.parse(localStorage.getItem('sylvia-gm-tutorials-v1')).journey === 'play');
          await page.evaluate(() => window.tutorialTest.showHome());
          assert.equal(await page.locator('#tutorial-resume-btn').innerText(), 'Resume: Play with your Game Master');
          await start(page, 'home');
          while (await page.locator('#home-tutorial').isVisible()) await next(page);
        } else {
          await page.evaluate(() => window.tutorialTest.controller().hub());
          await page.locator('.tutorial-lesson', { hasText: 'Start a ready campaign' }).click();
          await next(page); await next(page); await next(page);
          await page.locator('#ready-campaign-start').click();
          await page.locator('#chat-start-confirm').click();
          await page.locator('#tutorial-finished').waitFor({ state: 'visible' });
          assert.deepEqual(await page.evaluate(() => window.commandCalls), ['start']);
          assert.equal(await page.evaluate(() => window.tutorialTest.state.activeCampaignId), 'copy');
          await screenshot(page, 'ready-campaign-finished');
        }
        assert.match(await page.locator('#tutorial-finished-copy').innerText(), /Our campaign has its own saved home now/);
        assert.equal(await page.locator('#tutorial-continue-btn').innerText(), 'Play your first scene');
        await page.locator('#tutorial-continue-btn').click();
        // From Home the player opens the campaign first.
        await heading(way === 'no lesson' ? 'Open your adventure' : 'Read the scene');
        assert.deepEqual(errors, []);
        await context.close();
      });
    }
    await t.test('connection handoff preserves the guided journey without creating a campaign', async () => {
      const { page, context, errors } = await fixture(browser);
      await page.locator('#tutorial-welcome-play').click();
      await next(page);
      await page.locator('#tutorial-routes').getByText('ChatGPT subscription', { exact: true }).click();
      await next(page);
      await page.locator('#tutorial-skip-step-btn').click();
      await page.locator('#tutorial-skip-step-btn').click();
      await page.evaluate(() => {
        const { state } = window.tutorialTest;
        state.modelChoices = [{ provider_id: 'fixture', model_id: 'fixture' }];
        state.providerSettings.default_model = { provider_id: 'fixture', model_id: 'fixture' };
        window.tutorialTest.controller().refresh();
      });
      await page.locator('#tutorial-finished').waitFor({ state: 'visible' });
      await page.locator('#tutorial-continue-btn').click();
      assert.equal(await page.locator('#ready-campaign-dialog').isVisible(), true);
      const saved = await page.evaluate(() => JSON.parse(localStorage.getItem('sylvia-gm-tutorials-v1')));
      assert.equal(saved.journey, 'ready');
      assert.equal(saved.lessons.connect.status, 'completed');
      assert.ok((await page.evaluate(() => window.commandCalls)).every(action => action === 'status'));
      await page.keyboard.press('Escape');
      assert.equal(await page.locator('#home-tutorial').isVisible(), false);
      assert.equal(await page.locator('#ready-campaign-dialog').isVisible(), true);
      assert.deepEqual(errors, []);
      await context.close();
    });
    await t.test('an Interview lesson keeps its draft and follows the Interview a page at a time', async () => {
      const { page, context, errors } = await fixture(browser, { existing: true });
      await session(page, { role: 'builder', interview: true });
      await page.evaluate(() => { document.getElementById('construction-panel').hidden = false; });
      await start(page, 'customize');
      assert.match(await page.locator('#tutorial-title').innerText(), /Choose the rules and world/);
      assert.equal(await page.evaluate(() => window.tutorialTest.state.activeCampaignId), 'synthetic');
      // No Ruleset has an adventure page but no Setting; then the party page.
      await page.evaluate(() => {
        window.tutorialTest.state.constructionStep = 1;
        window.tutorialTest.controller().refresh();
      });
      await page.waitForFunction(() => document.getElementById('tutorial-title').textContent === 'Choose an adventure');
      await page.evaluate(() => {
        window.tutorialTest.state.constructionStep = 2;
        window.tutorialTest.controller().refresh();
      });
      await page.waitForFunction(() => document.getElementById('tutorial-title').textContent === 'Choose your character');
      assert.equal(await page.locator('#tutorial-next-btn').isDisabled(), true);
      await pause(page);
      assert.deepEqual(await page.evaluate(() => window.commandCalls), []);
      assert.deepEqual(errors, []);
      await context.close();
    });
    await t.test('a guided connection resumes its exact branch after restarting', async () => {
      const original = await fixture(browser);
      await original.page.locator('#tutorial-welcome-play').click();
      await next(original.page);
      await original.page.locator('#tutorial-routes').getByText('ChatGPT subscription', { exact: true }).click();
      await next(original.page);
      await pause(original.page);
      const saved = await original.page.evaluate(() => JSON.parse(localStorage.getItem('sylvia-gm-tutorials-v1')));
      await original.context.close();
      const { page, context, errors } = await fixture(browser, { saved });
      await page.locator('#tutorial-resume-btn').click();
      assert.match(await page.locator('#tutorial-title').innerText(), /Sign in through your browser/);
      assert.match(await page.locator('#tutorial-step').innerText(), /ChatGPT subscription/i);
      assert.ok((await page.evaluate(() => window.commandCalls)).every(action => action === 'status'));
      assert.deepEqual(errors, []);
      await context.close();
    });
    await t.test('Builder and layout tutorials use the current screen without sending or executing', async () => {
      const { page, context, errors } = await fixture(browser, { existing: true });
      await session(page, { role: 'builder' });
      await start(page, 'builder');
      assert.match(await page.locator('#tutorial-title').innerText(), /Describe the change/);
      await page.evaluate(() => window.tutorialTest.controller().notify('builder-message', 'synthetic-session'));
      await next(page); await next(page);
      await page.locator('#tutorial-finished-close').click();
      await session(page);
      await start(page, 'layout');
      await page.locator('[data-view-mode="story"]').click();
      assert.match(await page.locator('#tutorial-title').innerText(), /Resize/);
      await next(page);
      await page.locator('[data-panel-menu="fixture"]').click();
      assert.match(await page.locator('#tutorial-title').innerText(), /Keep or restore/);
      await next(page);
      assert.deepEqual(await page.evaluate(() => window.commandCalls), []);
      assert.deepEqual(errors, []);
      await context.close();
    });
    await t.test('Sylvia changes expression with her lesson and fits desktop and narrow screens', async () => {
      const { page, context, errors } = await fixture(browser, { existing: true });
      for (const [width, height, theme] of [[1440, 900, 'slate'], [420, 800, 'sylvia'], [320, 568, 'sylvia-dark']]) {
        await page.setViewportSize({ width, height });
        await page.evaluate(theme => { document.body.dataset.theme = theme; }, theme);
        await start(page, 'connect');
        await page.waitForFunction(() => {
          const image = document.getElementById('tutorial-sylvia');
          return image.complete && image.naturalWidth > 0 && image.src.endsWith('sylvia-thinking.png');
        });
        const guide = await page.locator('#tutorial-guide').boundingBox();
        const card = await page.locator('.tutorial-card').boundingBox();
        assert.ok(guide.x >= 0 && guide.x + guide.width <= width + 1);
        assert.ok(card.y >= 0 && card.y + card.height <= height + 1);
        assert.match(await page.locator('#tutorial-copy').innerText(), /we play|my thinking/);
        await screenshot(page, 'sylvia-thinking-' + width);
        await pause(page);
        await page.evaluate(() => window.tutorialTest.controller().start('home', { restart: true }));
        for (let i = 0; i < lessons.home.steps.length; i += 1) await next(page);
        await page.waitForFunction(() => {
          const image = document.querySelector('#tutorial-finished img');
          return image.complete && image.naturalWidth > 0;
        });
        await screenshot(page, 'sylvia-celebrating-' + width);
        await page.locator('#tutorial-finished-close').click();
      }
      assert.deepEqual(await page.evaluate(() => window.commandCalls), []);
      assert.deepEqual(errors, []);
      await context.close();
    });
  } finally { await browser.close(); }
});
