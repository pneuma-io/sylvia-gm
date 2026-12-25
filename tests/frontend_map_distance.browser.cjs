// Before anything is queued, a player who has chosen an attack and a target reads how far away the
// target is, and still reads what the line to it meets. The card is one the app makes (see
// frontend_preview_cards.test.cjs), the map is a real SRD Lite owner projection, and the page is the
// shipped one, at desktop and phone width.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');

const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const read = (file) => JSON.parse(fs.readFileSync(path.join(__dirname, file), 'utf8'));
const projection = read('fixtures/srd-lite-combat-projection.json');
const card = read('../crates/sylvia-app/tests/vectors/preview_cards.json').segment.at(-1);
const surface = projection.surfaces.find(({ actions }) => actions.some((action) => action.spatial_preview));
const MAP = surface.id;
// The first action aimed at a creature.
const ATTACK = surface.actions.find((action) => action.bindings?.target).id;
const shots = process.env.SYLVIA_DISTANCE_SHOTS;
const TYPES = { '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.svg': 'image/svg+xml' };

for (const [name, width, height] of [['desktop', 1920, 1080], ['phone', 390, 844]]) {
  test(`the distance to a chosen target reads before Queue at ${name} width`, { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
      channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
    try {
      const page = loadTolerant(await browser.newPage({ viewport: { width, height } }));
      const errors = [];
      page.on('pageerror', (error) => errors.push(error.message));
      await page.route('https://sylvia-distance.test/**', async (route) => {
        const file = new URL(route.request().url()).pathname.slice(1) || 'app.html';
        if (!fs.existsSync(path.join(frontend, file))) return route.abort();
        const body = frontendFile(file, { init: false, expose: { distanceQA: ['state', 'wireControls', 'initSidebarResize',
          'renderRulesetPanelProjection', 'renderSidebarState', 'showSessionView', 'ensureSessionActivity'] } });
        await route.fulfill({ body, contentType: TYPES[path.extname(file)] || 'text/html' });
      });
      await page.goto('https://sylvia-distance.test/app.html');
      await page.evaluate(({ projection, card, MAP }) => {
        const api = window.distanceQA;
        window.queued = 0;
        document.getElementById('connecting-overlay').classList.add('hidden');
        document.getElementById('session-frame').style.display = 'flex';
        const { data } = projection.surfaces.find((surface) => surface.id === MAP);
        const at = (id) => data.entities.find((entity) => entity.id === id)?.position;
        // What the owner answers for an attack: the card, and the line to the target.
        const answer = ({ selection }) => ({ available: true, ...(selection?.target && { preview: card, map_preview: {
          map_id: data.map.id, map_revision: data.map_revision, notice: 'Based on the visible map.',
          ray: { origin: at(selection.actor), destination: at(selection.target),
            contacts: [{ kind: 'entity', id: selection.target }] } } }) });
        Object.assign(api.state, { view: 'session', activeCampaignId: projection.campaign_id, activeSessionId: 'gm',
          activeSessionRole: 'dm', activeSnapshot: { revision: projection.revision },
          campaigns: [{ campaign_id: projection.campaign_id, display_name: 'Distance', lifecycle: 'active', turn_id: 'turn-1',
            sessions: [{ session_id: 'gm', role: 'dm', status: 'active' }] }],
          bridge: {
            snapshot: async () => ({ campaign_id: projection.campaign_id, revision: projection.revision }),
            campaign_panels: async () => projection,
            action_sequence: async () => null,
            compose_action_sequence: async () => { window.queued += 1; return null; },
            player_action_availability: async (command) => ({ campaign_id: projection.campaign_id,
              revision: command.expected_revision, results: command.requests.map(answer) }),
          } });
        api.ensureSessionActivity({ sessionId: 'gm', sessionRole: 'dm', campaignId: projection.campaign_id });
        api.wireControls(); api.initSidebarResize(); api.showSessionView();
        api.renderRulesetPanelProjection(projection); api.renderSidebarState();
      }, { projection, card, MAP });

      const map = page.locator(`[data-panel-id="${MAP}"]`);
      await map.locator(`[data-tactical-action="${ATTACK}"]`).click();
      await map.locator('[data-tactical-entity="guard"]').first().click();
      const preview = map.locator('[data-tactical-preview]');
      await preview.scrollIntoViewIfNeeded();
      await preview.getByText('Distance', { exact: true }).waitFor();
      if (shots) await page.screenshot({ path: path.join(shots, `distance-${name}.png`) });
      // The preview area is short and scrolls: both lines must be in it as it stands.
      const area = await preview.boundingBox();
      for (const line of [card.summary[0].value, /^Firing line meets: .+\.$/]) {
        const box = await preview.getByText(line, { exact: true }).boundingBox();
        const inside = box.y >= area.y && box.y + box.height <= area.y + area.height && box.x >= 0 && box.x + box.width <= width;
        assert.ok(inside, `"${line}" reads without scrolling: ${JSON.stringify({ box, area })}`);
      }
      assert.doesNotMatch(await preview.innerText(), /Map preview available/, 'no filler beside the facts');
      assert.equal(await page.evaluate(() => window.queued), 0, 'nothing has been queued');
      assert.deepEqual(errors, []);
    } finally {
      await browser.close();
    }
  });
}
