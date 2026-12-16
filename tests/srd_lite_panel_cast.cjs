// Casting from the panels in a real SRD Lite fight: real rendered UI, the Rust host and owner, and a
// stand-in model whose call markers make the GM start the fight and end the wolf's turns. The
// browser session crates/sylvia-compare/browser/srd-lite-panel-cast.session.json starts the
// campaign (Rift Awakening: Neri Vale, a level-1 Bard) and names it here.
//
// On Neri's turn, with no token click: a Character panel spell card readies Vicious Mockery, a
// click on the wolf targets it, Queue and Execute resolve the cast. The spent action then turns the
// next cast off with the rules check's reason, on the Queue button and on the cards. On Neri's next
// turn a melee attack is queued from the Combat map's action bar and resolves too.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');

const origin = process.env.SYLVIA_TEST_WEBUI_ORIGIN;
const campaignId = process.env.SYLVIA_TEST_CAMPAIGN_ID;
/** Neri's id, read from the panels once the campaign is open. */
let neri = '';
const shots = process.env.SYLVIA_WEBUI_QA_OUTPUT;
const WOLF = 'rift-wolf';

const wolfMarker =
  '[call:prepare_srd_creature ' +
  JSON.stringify({
    creature_id: WOLF,
    name: 'Rift Wolf',
    source: 'A test wolf for the panel cast journey.',
    armor_class: 11,
    hit_points: 40,
    speed: 40,
    initiative_modifier: -5,
    size_rank: 2,
    strength_score: 12,
    dexterity_score: 1,
    constitution_score: 12,
    intelligence_score: 3,
    wisdom_score: 12,
    charisma_score: 6,
  }) +
  ']';
const body = (/** @type {string} */ id, /** @type {number[]} */ position) => ({
  id,
  map_id: 'clearing',
  position,
  footprint: { kind: 'box', half_extents: [0.4, 0.4] },
  height: 6,
  facing: [1, 0],
  active: true,
  movement: 'blocking',
  visibility: 'opaque',
  metadata: {
    participant_ref: id,
    plane: 'material',
    lighting: 'bright',
    creature_type: id === WOLF ? 'beast' : 'humanoid',
    player: { label: id === WOLF ? 'Rift Wolf' : 'Neri Vale', kind: 'creature' },
  },
});
const fightMarker = () =>
  '[call:start_combat_encounter_entities ' +
  JSON.stringify({
    first_actor: neri,
    second_actor: WOLF,
    first_surprised: false,
    second_surprised: false,
    tie_winner: 'first',
    combat_scenes: [
      {
        format: 1,
        map: {
          id: 'clearing',
          revision: 1,
          bounds: { min: [-20, -20, 0], max: [30, 30, 20] },
          grid: { cell_size: 5, unit: 'ft', origin: [-20, -20] },
          layers: [{ id: 'ground', min_elevation: 0, max_elevation: 20 }],
        },
        entities: [body(neri, [0, 0, 0]), body(WOLF, [5, 0, 0])],
        geometry: [],
        zones: [],
        terrain: [],
      },
    ],
  }) +
  ']';
const endTurnMarker = '[call:end_combat_turn {}]';

/** @param {import('playwright').Page} page @param {string} method @param {object} params */
async function command(page, method, params) {
  return page.evaluate(
    async ({ method, params }) => {
      const response = await fetch('/api/command', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'X-Sylvia-WebUI': '1' },
        body: JSON.stringify({ id: `journey-${Date.now()}`, method, params }),
      });
      return response.json();
    },
    { method, params },
  );
}

/** @param {import('playwright').Page} page */
async function combat(page) {
  const answer = await command(page, 'campaign_panels', { campaign_id: campaignId });
  const encounter = (answer.result?.surfaces || []).find((surface) => surface.renderer === 'encounter');
  return encounter?.data?.combat || null;
}

/** @param {import('playwright').Page} page @param {string} text */
async function say(page, text) {
  await page.waitForFunction(() => !document.getElementById('player-input').disabled);
  await page.locator('#player-input').fill(text);
  const done = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === '/api/command' &&
      response.request().postDataJSON()?.method === 'submit_session_input',
    { timeout: 120000 },
  );
  await page.locator('#send-btn').click();
  const answer = await (await done).json();
  assert.equal(answer.ok, true, JSON.stringify(answer).slice(0, 600));
  await settled(page);
}

// The reply has ended and the page has drawn the panels it reads afterwards.
/** @param {import('playwright').Page} page */
async function settled(page) {
  await page.waitForFunction(() => !document.getElementById('player-input').disabled, null, { timeout: 60000 });
  await page.waitForTimeout(1500);
}

/** @param {import('playwright').Page} page @param {string} name */
async function shot(page, name) {
  if (!shots) return;
  fs.mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: path.join(shots, `${name}.png`) });
}

/** Neri's turn, the wolf's turns ended by the GM. @param {import('playwright').Page} page */
async function neriTurn(page) {
  for (let tries = 0; tries < 4; tries += 1) {
    const state = await combat(page);
    assert.ok(state?.encounter_active, 'the fight is on');
    if ((state.current_actor || state.active_actor) === neri) return state;
    await say(page, `The wolf circles. ${endTurnMarker}`);
  }
  assert.fail('Neri never got the turn');
}

test('a spell cast from the Character panel, then a melee attack from the map, on an SRD Lite fight', async () => {
  const browser = await chromium.launch({
    headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  try {
    const context = await browser.newContext({ viewport: { width: 1920, height: 1080 } });
    const page = await context.newPage();
    page.setDefaultTimeout(20000);
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.goto(origin + '/app.html');
    await page.locator('#home-view').waitFor({ state: 'visible' });
    await page.locator('#connecting-overlay').waitFor({ state: 'hidden' });
    await page.locator('#home-tutorial').waitFor({ state: 'hidden' });
    await page.locator(`#home-recent [data-home-campaign-id="${campaignId}"]`).click();
    await page.locator('#home-view').waitFor({ state: 'hidden' });
    await page.locator('#player-input').waitFor({ state: 'visible' });
    await page.locator('[data-view-mode="balanced"]').click();
    await settled(page);
    const panels = (await command(page, 'campaign_panels', { campaign_id: campaignId })).result;
    neri = panels?.player_control?.focused_actor_id || panels?.player_control?.actors?.[0]?.id || '';
    assert.ok(neri, 'the player controls Neri');

    await say(page, `I ready myself as the wolf steps out of the rift. ${wolfMarker} ${fightMarker()}`);
    await neriTurn(page);
    if (shots) {
      fs.mkdirSync(shots, { recursive: true });
      const panels = await command(page, 'campaign_panels', { campaign_id: campaignId });
      fs.writeFileSync(path.join(shots, 'panels.json'), JSON.stringify(panels.result, null, 1));
    }
    await shot(page, '1-neri-turn');

    // The map acts as Neri at once, and the Character panel's cards are ready.
    const map = page.locator('.ruleset-map-panel');
    await map.waitFor({ state: 'visible' });
    assert.doesNotMatch(await map.innerText(), /Choose an acting character/);
    const card = page.locator('.grim-spell[data-grimoire-spell="vicious_mockery"]');
    await card.waitFor({ state: 'visible' });
    assert.equal(await card.getAttribute('aria-disabled'), null);

    // Card, enemy, Queue, Execute: no token click on Neri first.
    await card.click();
    await map.locator(`[data-tactical-entity="${WOLF}"]`).click();
    const queue = map.locator('.map-commit-strip [data-panel-action-id]');
    await page.waitForFunction(
      () => {
        const button = document.querySelector('.ruleset-map-panel .map-commit-strip [data-panel-action-id]');
        return button && !button.disabled;
      },
      null,
      { timeout: 20000 },
    );
    assert.match(await queue.innerText(), /Queue|Commit/);
    await shot(page, '2-cast-ready');
    const before = await combat(page);
    await queue.click();
    const execute = page.locator('[data-sequence-execute]');
    if (await execute.count()) {
      await page.waitForFunction(() => {
        const button = document.querySelector('[data-sequence-execute]');
        return button && !button.disabled;
      });
      await execute.click();
    }
    await page.waitForFunction(
      async ({ campaignId }) => {
        const response = await fetch('/api/command', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json', 'X-Sylvia-WebUI': '1' },
          body: JSON.stringify({ id: 'poll', method: 'campaign_panels', params: { campaign_id: campaignId } }),
        });
        const combat = (await response.json()).result?.surfaces?.find((s) => s.renderer === 'encounter')?.data?.combat;
        return combat && combat.action_available === false;
      },
      { campaignId },
      { timeout: 120000, polling: 1000 },
    );
    await settled(page);
    await shot(page, '3-cast-resolved');
    assert.ok(before.action_available, 'the action was free before the cast');

    // The spent action turns the next cast off, with the rules check's reason.
    const again = page.locator('.grim-spell[data-grimoire-spell="vicious_mockery"]');
    await again.click();
    await page.waitForFunction(
      () => {
        const button = document.querySelector('.ruleset-map-panel .map-commit-strip [data-panel-action-id]');
        return button && button.disabled && button.getAttribute('aria-description');
      },
      null,
      { timeout: 20000 },
    );
    const reason = await queue.getAttribute('aria-description');
    assert.match(reason, /action/i);
    await page.waitForFunction(() =>
      Boolean(document.querySelector('.grim-spell[data-grimoire-spell="vicious_mockery"][aria-disabled="true"]')),
    );
    assert.match(await again.getAttribute('aria-description'), /action/i);
    await shot(page, '4-action-spent');

    // Neri ends the turn; on the next one a melee attack goes from the map's action bar.
    await say(page, `I step back. ${endTurnMarker}`);
    await neriTurn(page);
    const melee = map.locator('[data-tactical-action^="attack-melee"]').first();
    await melee.click();
    await map.locator(`[data-tactical-entity="${WOLF}"]`).click();
    await page.waitForFunction(() => {
      const button = document.querySelector('.ruleset-map-panel .map-commit-strip [data-panel-action-id]');
      return button && !button.disabled;
    });
    await shot(page, '5-melee-ready');
    await queue.click();
    // A cast queued behind the attack is allowed in (the check can't see what the attack will
    // spend); Execute runs the attack, refuses the cast and says why in the queue.
    await page.locator('.grim-spell[data-grimoire-spell="vicious_mockery"]').click();
    await page.waitForFunction(() => {
      const button = document.querySelector('.ruleset-map-panel .map-commit-strip [data-panel-action-id]');
      return button && !button.disabled && /cast/i.test(button.textContent || '');
    });
    await queue.click();
    await page.waitForFunction(() => document.querySelectorAll('.action-sequence .sequence-step').length >= 2);
    await shot(page, '6-two-queued');
    await page.waitForFunction(() => {
      const button = document.querySelector('[data-sequence-execute]');
      return button && !button.disabled;
    });
    await page.locator('[data-sequence-execute]').click();
    await page.waitForFunction(
      () => /action/i.test(document.querySelector('.action-sequence .sequence-issue')?.textContent || ''),
      null,
      { timeout: 120000 },
    );
    await settled(page);
    const after = await combat(page);
    assert.equal(after.action_available, false, 'the attack spent the action');
    await page.locator('.action-sequence .sequence-issue summary').first().click();
    assert.match(await page.locator('.action-sequence .sequence-issue').first().innerText(), /action/i);
    await shot(page, '7-refusal-shown');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
