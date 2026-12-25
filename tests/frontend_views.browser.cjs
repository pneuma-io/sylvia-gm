// The play page's three views and the party in them, in the shipped shell over a synthetic campaign.
// Browser composition proof only: not native window, provider or installed acceptance.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));
const MEMBERS = [['hero', 'Tavin Bellweather', 'fighter'], ['cleric', 'Isolde Marrow', 'cleric'],
  ['rogue', 'Bram', 'rogue'], ['wizard', 'Wren Ashdown', 'wizard']];

/** The campaign with a party of `size`, during a fight (a map) or outside one. */
function campaign(size, fighting) {
  const projection = structuredClone(fixture);
  delete projection.layout;
  if (!fighting) projection.surfaces = projection.surfaces.filter((surface) => surface.renderer !== 'coordinate_map');
  for (const { data } of projection.surfaces) {
    if (data?.combat) data.combat.encounter_active = fighting;
    if (!data?.participants) continue;
    const [first] = data.participants;
    data.participants = MEMBERS.slice(0, size).map(([id, name, cls]) => {
      data.entities[id] = { ...structuredClone(data.entities.hero), name };
      return { ...structuredClone(first), id, data: { ...first.data, name, classes: [{ id: cls, level: 3 }] } };
    });
  }
  return projection;
}

async function open(browser, viewport, size) {
  const page = await browser.newPage({ viewport });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-views.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.join(frontend, name);
    if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
    const body = frontendFile(name, { init: false, expose: { views: ['state', 'wireControls', 'initSidebarResize',
      'renderRulesetPanelProjection', 'renderSidebarState', 'showSessionView', 'ensureSessionActivity'] } });
    await route.fulfill({ body, contentType: name.endsWith('.js') ? 'text/javascript' : name.endsWith('.css') ? 'text/css'
      : name.endsWith('.png') ? 'image/png' : 'text/html' });
  });
  await page.goto('https://sylvia-views.test/app.html');
  await page.evaluate((projection) => {
    const api = window.views;
    const id = projection.campaign_id;
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    Object.assign(api.state, { view: 'session', activeCampaignId: id, activeSessionId: 'gm', activeSessionRole: 'dm',
      activeSnapshot: { revision: projection.revision },
      campaigns: [{ campaign_id: id, display_name: 'Views', lifecycle: 'active', sessions: [{ session_id: 'gm', role: 'dm', status: 'active' }] }],
      bridge: { snapshot: async () => ({ revision: projection.revision }), campaign_panels: async () => projection,
        player_action_availability: async (command) => ({ revision: command.expected_revision,
          results: command.requests.map(() => ({ available: true })) }) } });
    api.ensureSessionActivity({ sessionId: 'gm', sessionRole: 'dm', campaignId: id });
    api.wireControls(); api.initSidebarResize(); api.showSessionView();
    api.renderRulesetPanelProjection(projection); api.renderSidebarState();
  }, campaign(size, false));
  return { page, errors };
}
const show = (page, projection) => page.evaluate((next) => window.views.renderRulesetPanelProjection(next), projection);
const marked = (page) => page.locator('[data-view-mode][aria-pressed="true"]').evaluateAll((buttons) => buttons.map((button) => button.dataset.viewMode));
const width = (page) => page.locator('#right-sidebar').evaluate((panel) => Math.round(panel.getBoundingClientRect().width));
const launch = () => chromium.launch({ headless: true, args: ['--disable-gpu'],
  channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });

test('a campaign opens in a marked view, and a fight starting and ending leaves the view alone', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await open(browser, { width: 1920, height: 1080 }, 2);
    assert.deepEqual(await marked(page), ['balanced'], 'a campaign with no fight on opens in Balanced');
    const opened = await width(page);
    for (const view of [null, 'story', 'balanced', 'board']) {
      if (view) await page.locator(`[data-view-mode="${view}"]`).click();
      const chosen = { marked: [view || 'balanced'], width: view === 'board' ? null : view === 'story' ? await width(page) : opened };
      for (const [moment, fighting] of [['the fight starts', true], ['the fight ends', false]]) {
        await show(page, campaign(2, fighting));
        assert.deepEqual(await marked(page), chosen.marked, `${view || 'nothing'} chosen, ${moment}`);
        if (chosen.width) assert.equal(await width(page), chosen.width, `${view || 'nothing'} chosen, ${moment}`);
      }
    }
    // A width the player drags to still counts as the view it is nearer to.
    await page.locator('[data-view-mode="story"]').click();
    await page.locator('#sidebar-resize-handle').focus();
    for (let press = 0; press < 4; press += 1) await page.keyboard.press('ArrowRight');
    assert.deepEqual(await marked(page), ['story']);
    await page.keyboard.press('End');
    assert.deepEqual(await marked(page), ['balanced']);
    assert.deepEqual(errors, []);
  } finally { await browser.close(); }
});

for (const viewport of [{ width: 1920, height: 1080 }, { width: 1366, height: 768 }, { width: 390, height: 844 }])
  test(`every party member shows without scrolling sideways, class and level whole, at ${viewport.width}x${viewport.height}`, { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await launch();
    try {
      for (const size of [2, 4]) {
        const { page, errors } = await open(browser, viewport, size);
        const narrow = viewport.width < 700;
        for (const view of narrow ? ['board'] : [null, 'story', 'narrowest']) {
          if (view === 'narrowest') {
            await page.locator('#sidebar-resize-handle').focus();
            await page.keyboard.press('Home');
          } else if (view) await page.locator(`[data-view-mode="${view}"]`).click();
          const party = await page.locator('.squad-list').evaluate((list) => ({ width: list.clientWidth, content: list.scrollWidth,
            cards: [...list.querySelectorAll('.squad-card')].map((card) => {
              const box = card.getBoundingClientRect(), edge = list.getBoundingClientRect(), cls = card.querySelector('.sq-name small');
              return { inside: box.left >= edge.left - 0.5 && box.right <= edge.right + 0.5, cls: cls.textContent,
                whole: cls.scrollWidth <= cls.clientWidth + 1 };
            }) }));
          const at = `${size} members, ${view || 'as opened'}: ${JSON.stringify(party)}`;
          assert.ok(party.content <= party.width, at);
          assert.deepEqual(party.cards.map((card) => card.cls), ['Fighter 3', 'Cleric 3', 'Rogue 3', 'Wizard 3'].slice(0, size), at);
          assert.ok(party.cards.every((card) => card.inside && card.whole), at);
        }
        assert.deepEqual(errors, []);
        await page.close();
      }
    } finally { await browser.close(); }
  });
