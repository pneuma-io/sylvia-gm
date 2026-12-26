// What a condition, an item, an action or a spell does, read from the panels in the Ruleset's own
// words: by pointing, with the keyboard, by pressing a name and with a finger. The negative cases:
// - a Ruleset that explains nothing draws the same names and buttons as before;
// - a text with markup in it is shown as it is written;
// - pressing a button still does what the button does, and the text goes.
// Uses the SRD Lite projection in the shipped shell with a synthetic bridge; this is not native or
// provider acceptance. Set ABOUT_SHOTS=<folder> to save screenshots.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const srd = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));
const shots = process.env.ABOUT_SHOTS;

const TEXTS = {
  controls: {
    dash: 'You can move your Speed once more this turn.',
    'end-turn': 'The next creature in the order acts.',
  },
  conditions: { poisoned: 'Disadvantage on attack rolls and ability checks.' },
  items: { dagger: 'A light blade that can be thrown. <img src=x onerror="window.markup = true">' },
};

// Two poisoned creatures in a fight. One panel holds the texts, and the others read them there.
function poisonedProjection(explanations = TEXTS) {
  const projection = JSON.parse(JSON.stringify(srd));
  delete projection.layout;
  for (const surface of projection.surfaces) {
    const entities = surface.data?.entities;
    if (entities && !Array.isArray(entities))
      for (const entity of Object.values(entities)) entity.conditions = ['poisoned', 'prone'];
    if (entities?.hero) Object.assign(entities.hero, { inventory: ['dagger', 'lute'], inventory_quantities: {} });
    if (surface.id === 'dnd-character' && explanations) surface.data.explanations = explanations;
  }
  return projection;
}

async function open(browser, projection, settings = {}) {
  const page = await browser.newPage({ viewport: { width: 1920, height: 1032 }, ...settings });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-explanations.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.join(frontend, name);
    if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
    const body = frontendFile(name, {
      init: false,
      expose: {
        aboutQA: [
          'state',
          'wireControls',
          'showSessionView',
          'ensureSessionActivity',
          'renderPlayerProjection',
          'renderSidebarState',
          'renderRulesetPanels',
        ],
      },
    });
    await route.fulfill({
      body,
      contentType: name.endsWith('.js')
        ? 'text/javascript'
        : name.endsWith('.css')
          ? 'text/css'
          : name.endsWith('.png')
            ? 'image/png'
            : name.endsWith('.svg')
              ? 'image/svg+xml'
              : 'text/html',
    });
  });
  await page.goto('https://sylvia-explanations.test/app.html', { timeout: 30000 });
  await page.evaluate(async (projection) => {
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    const api = window.aboutQA;
    api.wireControls();
    Object.assign(api.state, {
      view: 'session',
      activeCampaignId: projection.campaign_id,
      activeSessionId: 'about-gm',
      activeSessionRole: 'dm',
      activeSnapshot: { revision: projection.revision },
      campaigns: [
        {
          campaign_id: projection.campaign_id,
          display_name: 'A Fight',
          lifecycle: 'active',
          availability: 'ready',
          sessions: [
            {
              session_id: 'about-gm',
              role: 'dm',
              status: 'active',
              provider_id: 'test.provider',
              model_id: 'test-model',
            },
          ],
        },
      ],
      bridge: {
        snapshot: async () => ({ campaign_id: projection.campaign_id, revision: projection.revision }),
        session_context: async () => ({ messages: [], latest_sequence: 0 }),
        // A configured Game Master, so the message box is open.
        submit_session_input: async () => ({}),
        player_projection: async () => [],
        campaign_panels: async () => projection,
        player_action_availability: async (command) => ({
          revision: command.expected_revision,
          results: command.requests.map(() => ({ available: true })),
        }),
      },
    });
    api.state.characterInspection = {
      campaignId: projection.campaign_id,
      rulesetId: projection.ruleset_id || null,
      id: 'hero',
      unavailableId: null,
      expanded: [],
    };
    document.getElementById('session-title').textContent = 'A Fight';
    api.ensureSessionActivity({ sessionId: 'about-gm', sessionRole: 'dm', campaignId: projection.campaign_id });
    api.showSessionView();
    await api.renderPlayerProjection(projection.campaign_id, 'about-gm');
    api.renderSidebarState();
  }, projection);
  await page.locator('[data-view-mode="balanced"]').click();
  return { page, errors };
}

const shot = async (page, name) => {
  if (!shots) return;
  fs.mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: path.join(shots, `${name}.png`) });
};

const launch = () =>
  chromium.launch({
    headless: true,
    args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });

const panel = (page, id) => page.locator(`[role="tab"][data-workspace-panel="${id}"]`).first();
const within = (box, page) =>
  box.x >= 0 && box.y >= 0 && box.x + box.width <= page.viewportSize().width && box.y + box.height <= page.viewportSize().height;

test('a condition, an item and an action say what they do when asked', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await open(browser, poisonedProjection());
    const bubble = page.locator('.panel-explanation');

    // Pointing at an action shows its text; pressing it chooses the action and the text goes.
    const dash = page.locator('[data-tactical-action="dash"]');
    await dash.hover();
    await bubble.waitFor();
    assert.match(await bubble.innerText(), /^Dash\nYou can move your Speed once more this turn\./);
    assert.equal(await dash.getAttribute('title'), null, 'one explanation, not two');
    assert.match(await dash.getAttribute('aria-description'), /your Speed once more/);
    assert.ok(within(await bubble.boundingBox(), page), 'it is inside the window');
    await shot(page, '1-action');
    await dash.click();
    assert.equal(await page.locator('[data-tactical-action="dash"]').getAttribute('aria-pressed'), 'true');
    assert.equal(await bubble.isVisible(), false);

    // Pressing a condition keeps its text open while the panels are drawn again, on the same creature.
    await panel(page, 'dnd-character').click();
    const poisoned = page.locator('.character-hero .panel-condition', { hasText: 'poisoned' });
    await poisoned.click();
    await page.mouse.move(2, 2);
    assert.match(await bubble.innerText(), /Disadvantage on attack rolls and ability checks/);
    await page.evaluate(() => window.aboutQA.renderRulesetPanels(window.aboutQA.state.activeCampaignId, true));
    assert.equal(await bubble.isVisible(), true, 'a new drawing keeps what is being read');
    const [name, text] = [await poisoned.boundingBox(), await bubble.boundingBox()];
    assert.ok(Math.abs(text.x - name.x) < 40 && Math.abs(text.y - (name.y + name.height)) < 40, 'beside its name');
    assert.equal(await page.locator('[data-explain-open]').count(), 1);
    await shot(page, '2-condition');
    await poisoned.click();
    assert.equal(await bubble.isVisible(), false, 'pressing it again closes it');

    // The keyboard reaches it, and Escape closes it.
    await poisoned.press('Enter');
    assert.equal(await bubble.isVisible(), true);
    await page.keyboard.press('Escape');
    assert.equal(await bubble.isVisible(), false);

    // A condition the Ruleset doesn't explain is its name alone.
    const prone = page.locator('.character-hero .panel-condition', { hasText: 'prone' });
    assert.equal(await prone.evaluate((node) => node.tagName), 'SPAN');

    // An item's text is shown as it is written, never as markup.
    await panel(page, 'dnd-inventory').click();
    const dagger = page.locator('.panel-inventory-item', { hasText: 'Dagger' });
    await dagger.click();
    assert.match(await bubble.innerText(), /thrown\. <img src=x onerror=/);
    assert.equal(await page.evaluate(() => window.markup), undefined);
    await shot(page, '3-item');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test('a finger reads what an action does as it chooses it', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await open(browser, poisonedProjection(), { hasTouch: true });
    await page.locator('[data-tactical-action="dash"]').tap();
    const bubble = page.locator('.panel-explanation');
    await bubble.waitFor();
    assert.match(await bubble.innerText(), /your Speed once more/);
    assert.equal(await page.locator('[data-tactical-action="dash"]').getAttribute('aria-pressed'), 'true');
    await page.locator('#session-title').tap();
    assert.equal(await bubble.isVisible(), false, 'a tap elsewhere closes it');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test('a Ruleset that explains nothing shows the names it always did', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await open(browser, poisonedProjection(null));
    assert.equal(await page.locator('[data-tactical-action="dash"]').getAttribute('title'), 'Dash');
    await panel(page, 'dnd-character').click();
    const poisoned = page.locator('.character-hero .panel-condition', { hasText: 'poisoned' });
    assert.equal(await poisoned.evaluate((node) => node.tagName), 'SPAN');
    await poisoned.click();
    assert.equal(await page.locator('[data-explain], .panel-explanation').count(), 0);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
