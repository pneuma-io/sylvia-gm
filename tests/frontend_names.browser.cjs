// What the shipped page calls a ruleset's things: always the name the ruleset gives, wherever the
// thing shows, and never words made from its id. Every id here is made up, and each kind of thing
// has one with a name its id can't give ("Hunter's Bend"), so a panel that makes words of an id shows.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');

const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const projection = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));
const shots = process.env.SYLVIA_TEST_SHOTS;
const TYPES = { '.js': 'text/javascript', '.css': 'text/css', '.png': 'image/png', '.svg': 'image/svg+xml' };

// Each kind's id and its name. The same id is a different thing in two kinds.
const NAMES = {
  abilities: { sea_legs: "Sailor's Legs" },
  backgrounds: { net_mender: 'Mender of Nets' },
  classes: { knot_mate: "Knotmaster's Mate" },
  conditions: { soaked_through: "Soaked, to the Skin's Depth" },
  feats: { long_watch: 'Keeper of the Night' },
  proficiencies: { boat_hook: "Bosun's Hook" },
  resources: { rope_yard: 'Yards of Rope', tide_turn: 'Turns of the Tide', tide_turn_1: 'First Turn of the Tide' },
  schools: { rope_work: 'Bends & Hitches' },
  skills: { deep_sounding: 'Sounding the Deep' },
  species: { harbour_folk: 'Folk of the Harbour' },
  spells: { hunters_bend: "Hunter's Bend", boat_hook: 'Hook the Boat' },
};
const ITEMS = { tar_brush: "Tarrer's Brush" };
const wordsOf = (id) => id.replace(/_/g, ' ');

function sailor() {
  const shown = structuredClone(projection);
  for (const { renderer, data } of shown.surfaces) {
    if (renderer === 'unit_list') data.names = NAMES;
    if (renderer === 'inventory') data.item_names = ITEMS;
    if (data.spell_categories) data.spell_categories = { hunters_bend: 'rope_work' };
    const record = (data.participants || []).find(({ id }) => id === 'hero')?.data;
    if (record)
      Object.assign(record, { abilities: { sea_legs: 12 }, background: 'net_mender', classes: [{ id: 'knot_mate', level: 3 }],
        origin_feats: ['long_watch'], skill_proficiencies: ['deep_sounding'], species: 'harbour_folk',
        tool_proficiencies: ['boat_hook'], weapon_proficiencies: [] });
    const entity = Array.isArray(data.entities) ? null : data.entities?.hero;
    if (entity)
      Object.assign(entity, { conditions: ['soaked_through'], prepared_spells: ['hunters_bend', 'boat_hook'],
        expertise_skills: ['deep_sounding'], inventory: ['tar_brush'], inventory_quantities: { tar_brush: 1 },
        resource_maxima: { rope_yard: 4, tide_turn_1: 2 }, resources: { rope_yard: 3, tide_turn_1: 1 },
        weapon_sets: { active_set: 'melee', melee: { main_hand: 'tar_brush', off_hand: null } } });
  }
  return shown;
}

/** What a player reads in every panel, tooltips and spoken labels included. */
async function read(browser, shown) {
  const page = loadTolerant(await browser.newPage({ viewport: { width: 1920, height: 1400 } }));
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-names.test/**', async (route) => {
    const file = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    if (!fs.existsSync(path.join(frontend, file))) return route.abort();
    const body = frontendFile(file, { init: false, expose: { namesQA: ['state', 'wireControls', 'initSidebarResize',
      'renderRulesetPanelProjection', 'renderSidebarState', 'showSessionView', 'ensureSessionActivity', 'panelMarkup'] } });
    await route.fulfill({ body, contentType: TYPES[path.extname(file)] || 'text/html' });
  });
  await page.goto('https://sylvia-names.test/app.html');
  const words = await page.evaluate((projection) => {
    const api = window.namesQA;
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    Object.assign(api.state, { view: 'session', activeCampaignId: projection.campaign_id, activeSessionId: 'gm',
      activeSessionRole: 'dm', activeSnapshot: { revision: projection.revision },
      campaigns: [{ campaign_id: projection.campaign_id, display_name: 'Harbour', lifecycle: 'active', turn_id: 'turn-1',
        sessions: [{ session_id: 'gm', role: 'dm', status: 'active' }] }],
      bridge: { snapshot: async () => ({ campaign_id: projection.campaign_id, revision: projection.revision }),
        campaign_panels: async () => projection, action_sequence: async () => null,
        player_action_availability: async (command) => ({ campaign_id: projection.campaign_id,
          revision: command.expected_revision, results: command.requests.map(() => ({ available: true })) }) } });
    api.ensureSessionActivity({ sessionId: 'gm', sessionRole: 'dm', campaignId: projection.campaign_id });
    api.state.panelProjection = projection;
    api.wireControls(); api.initSidebarResize(); api.showSessionView();
    api.renderRulesetPanelProjection(projection); api.renderSidebarState();
    const read = (root) => [root.textContent, ...Array.from(root.querySelectorAll('[title], [aria-label]'), (node) =>
      `${node.getAttribute('title') || ''} ${node.getAttribute('aria-label') || ''}`)].join('\n');
    // Each panel as the page writes it, also one the layout leaves out, such as a party of one's.
    return Object.fromEntries(projection.surfaces.map((surface) => {
      const root = document.createElement('div');
      root.innerHTML = api.panelMarkup(surface);
      return [surface.renderer, read(root)];
    }));
  }, shown);
  if (shots) await page.locator('.ruleset-panel[data-panel-id="dnd-character"]').screenshot({ path: path.join(shots, 'names.png') });
  await page.close();
  assert.deepEqual(errors, []);
  return words;
}
const launch = () => chromium.launch({ headless: true, args: ['--disable-gpu'],
  channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });

test('every panel calls a thing what the ruleset calls it', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const panels = await read(browser, sailor());
    const sheet = panels.unit_list;
    for (const [kind, names] of Object.entries(NAMES))
      for (const [id, name] of Object.entries(names)) assert.ok(sheet.includes(name), `the character sheet names the ${kind} ${id}`);
    assert.ok(panels.inventory.includes(ITEMS.tar_brush));
    const ids = [...Object.values(NAMES).flatMap(Object.keys), ...Object.keys(ITEMS)];
    for (const [renderer, words] of Object.entries(panels))
      for (const id of ids)
        assert.ok(!words.toLowerCase().includes(wordsOf(id)), `the ${renderer} panel makes words of ${id}`);
  } finally {
    await browser.close();
  }
});

test('a ruleset that names nothing still shows words, not ids', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const shown = sailor();
    for (const { data } of shown.surfaces) { delete data.names; delete data.item_names; }
    const panels = await read(browser, shown);
    for (const words of ['Hunters Bend', 'Rope Yard', 'Knot Mate', 'Deep Sounding']) assert.ok(panels.unit_list.includes(words), words);
    assert.ok(!Object.values(panels).join('\n').includes('hunters_bend'));
  } finally {
    await browser.close();
  }
});
