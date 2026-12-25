// The rolls a turn's end finishes, in real SRD Lite play: real rendered UI, the Rust host and owner,
// and a stand-in model whose call markers leave a roll open and end the turn. The browser session
// crates/sylvia-compare/browser/srd-lite-turn-end-cards.session.json starts Last Cart Through (the
// player's fighter, Bram Alder, with a cleric companion).
//
// The player's attack, a creature's attack and a companion's spell are each finished by the turn's
// end, and the story shows each one's card, once, before the words that follow; the same cards are
// there when the campaign is opened again.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');

const origin = process.env.SYLVIA_TEST_WEBUI_ORIGIN;
const cartId = process.env.SYLVIA_TEST_CART_CAMPAIGN_ID;
const shots = process.env.SYLVIA_WEBUI_QA_OUTPUT;
const WOLF = 'rift-wolf';

const wolfMarker =
  '[call:prepare_srd_creature ' +
  JSON.stringify({
    creature_id: WOLF,
    name: 'Rift Wolf',
    source: 'A test wolf for the turn end journey.',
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
/** @param {string} id @param {string} label @param {number[]} position */
const body = (id, label, position) => ({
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
    player: { label, kind: 'creature' },
  },
});
const scene = (/** @type {object[]} */ entities) => [
  {
    format: 1,
    map: {
      id: 'clearing',
      revision: 1,
      bounds: { min: [-20, -20, 0], max: [30, 30, 20] },
      grid: { cell_size: 5, unit: 'ft', origin: [-20, -20] },
      layers: [{ id: 'ground', min_elevation: 0, max_elevation: 20 }],
    },
    entities,
    geometry: [],
    zones: [],
    terrain: [],
  },
];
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

/** The campaign's panels now. @param {import('playwright').Page} page @param {string} campaignId */
async function panels(page, campaignId) {
  return (await command(page, 'campaign_panels', { campaign_id: campaignId })).result;
}

/** @param {any} projection */
function combatOf(projection) {
  return (projection?.surfaces || []).find((surface) => surface.renderer === 'encounter')?.data?.combat || {};
}

/** The player characters by class: the first class each one lists. @param {any} projection */
function charactersByClass(projection) {
  const character = projection.surfaces.find((surface) => surface.id === 'dnd-character');
  /** @type {Record<string, string>} */
  const found = {};
  for (const participant of character.data.participants || []) {
    const classes = participant.data?.classes || [];
    const id = classes[0]?.id || participant.data?.class_id;
    if (id && !found[id]) found[id] = participant.id;
  }
  return found;
}

/**
 * Sends the player's words; the stand-in GM acts on their call markers. Starting a fight or ending
 * the player's turn may hand the turn to the wolf, whose move the markers can't know: `wolfMayAct`
 * then accepts the GM's "needs the player" stop, and `turnOf` ends the wolf's turn.
 * @param {import('playwright').Page} page @param {string} text @param {boolean} [wolfMayAct]
 */
async function say(page, text, wolfMayAct = false) {
  // A turn the GM was owed and left (see wolfMayAct) offers to stop there first.
  const stop = page.locator('button').filter({ hasText: /^Stop here$/ });
  if (await stop.count()) await stop.first().click();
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
  if (wolfMayAct && answer.error?.code === 'provider_turn_needs_player') {
    await stop
      .first()
      .waitFor({ state: 'visible', timeout: 10000 })
      .then(() => stop.first().click())
      .catch(() => {});
  } else assert.equal(answer.ok, true, JSON.stringify(answer).slice(0, 600));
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

/** Opens a ready campaign in the Balanced view. @param {import('playwright').Page} page @param {string} campaignId */
async function open(page, campaignId) {
  await page.goto(origin + '/app.html');
  await page.locator('#home-view').waitFor({ state: 'visible' });
  await page.locator('#connecting-overlay').waitFor({ state: 'hidden' });
  await page.locator('#home-tutorial').waitFor({ state: 'hidden' });
  // The latest campaign is the home page's recent card; the others are on its shelf.
  await page.locator(`#home-view [data-home-campaign-id="${campaignId}"]`).first().click();
  await page.locator('#home-view').waitFor({ state: 'hidden' });
  await page.locator('#player-input').waitFor({ state: 'visible' });
  await page.locator('[data-view-mode="balanced"]').click();
  await settled(page);
}

/** It's this character's turn: the wolf's turns are ended by the GM. */
async function turnOf(
  /** @type {import('playwright').Page} */ page,
  /** @type {string} */ campaignId,
  /** @type {string} */ id,
) {
  let wolfTurns = 0;
  for (let tries = 0; tries < 60; tries += 1) {
    const projection = await panels(page, campaignId);
    const combat = combatOf(projection);
    assert.ok(combat.encounter_active, 'the fight is on');
    if ((combat.current_actor || combat.active_actor) !== id) {
      assert.ok((wolfTurns += 1) <= 6, `${id} never got the turn`);
      // A wolf turn the GM couldn't play waits on Stop here (offered, or already chosen by `say`): the
      // next message ends it with no call of its own, since a GM end-turn call would then end the
      // hero's new turn. Otherwise the GM's marker ends it.
      const waiting = await page.evaluate(
        () =>
          Boolean(document.querySelector('[data-action="leave-interrupted-turn"]')) ||
          /Stopped here\. When you send your next message/.test(
            document.getElementById('chronology')?.innerText || '',
          ),
      );
      await say(page, waiting ? 'The wolf hangs back.' : `The wolf circles. ${endTurnMarker}`, true);
    } else if ((projection.player_control?.actors || []).some((/** @type {any} */ actor) => actor.id === id)) {
      // The turn is the player's to play once the GM's reply has handed it back.
      await page.waitForFunction(
        (id) => !document.querySelector(`[data-ready-actor="${id}"][aria-description^="You don"]`),
        id,
        { timeout: 30000 },
      );
      return;
    } else await page.waitForTimeout(1000);
  }
  assert.fail(`the player never got ${id}'s turn back`);
}

/** The story's result cards, top to bottom: the title and the words of each. @param {import('playwright').Page} page */
async function storyCards(page) {
  return page.locator('#chronology .result-card').evaluateAll((cards) =>
    cards.map((card) => /** @type {HTMLElement} */ (card).innerText.replace(/\s+/g, ' ').trim()),
  );
}

const call = (/** @type {string} */ name, /** @type {object} */ parameters) => `[call:${name} ${JSON.stringify(parameters)}]`;
const seen = { actor_can_see_target: true, target_can_see_actor: true, target_is_charmer: false, fear_source_in_sight: false };

test("a roll the turn's end finishes shows its card, and shows it again when the campaign is opened again", async () => {
  const browser = await chromium.launch({
    headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  try {
    const context = await browser.newContext({ viewport: { width: 1920, height: 1032 } });
    const page = await context.newPage();
    page.setDefaultTimeout(20000);
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await open(page, cartId);
    const { fighter, cleric } = charactersByClass(await panels(page, cartId));
    assert.ok(fighter && cleric);
    const fight = (/** @type {string} */ first) =>
      call('start_combat_encounter_entities', {
        first_actor: first,
        second_actor: WOLF,
        first_surprised: false,
        second_surprised: false,
        tie_winner: 'first',
        combat_scenes: scene([body(first, first, [0, 0, 0]), body(WOLF, 'Rift Wolf', [5, 0, 0])]),
      });
    /** Says the words, whose turn ends finish this many rolls: the story gains a card for each. */
    const finishes = async (/** @type {string} */ what, /** @type {string} */ words, /** @type {number} */ rolls) => {
      const before = await storyCards(page);
      await say(page, words, true);
      const added = (await storyCards(page)).slice(before.length);
      assert.equal(added.filter((card) => /d20 roll/i.test(card)).length, rolls, `${what}: ${JSON.stringify(added)}`);
    };

    await say(page, `The wolf bursts out of the brush. ${wolfMarker} ${fight(fighter)}`, true);
    await turnOf(page, cartId, fighter);
    const swing = call('begin_srd_character_attack', {
      actor: fighter, target: WOLF, weapon: 'greatsword', attack_sequence: 'primary', use_graze_on_miss: false,
      attack_mode: 'melee', attack_ability: 'strength', mounted: false, circumstantial_modifier: 0, advantage: false,
      disadvantage: false, attack_distance: 5, wielding_two_handed: true, ...seen,
    });
    const bite = call('begin_srd_creature_attack', {
      target: fighter, attack_mode: 'melee', normal_range: 5, long_range: 5, attack_name: 'Bite', attack_modifier: 4,
      damage_expression: 'd4', damage_modifier: 0, damage_type: 'piercing', advantage: false, disadvantage: false,
      target_is_charmer: false, fear_source_in_sight: false,
    });
    // The wolf's turn follows in the same reply: a turn the GM leaves is ended by the next message.
    await finishes(
      "the player's attack, then the wolf's",
      `I swing at the wolf and hold there. ${swing} ${endTurnMarker} It snaps back. ${bite} ${endTurnMarker}`,
      2,
    );
    await shot(page, 'turn-end-1-attacks');
    await say(page, `The wolf breaks off. ${call('end_combat_encounter', { end_reason: 'fighting_stopped' })}`, true);

    const flame = call('begin_srd_spell_action', {
      spell: 'sacred_flame', caster: cleric, caster_state: cleric, slot_resource: 'cantrip',
      verbal_component_available: true, target: WOLF,
    });
    // The GM plays both. The next message ends the turn it leaves, so the wolf's has to be the one left.
    await say(page, `It comes back at the cleric. ${fight(cleric)}`, true);
    const turn = async () => combatOf(await panels(page, cartId)).current_actor;
    for (let tries = 0; tries < 4 && (await turn()) !== WOLF; tries += 1) await say(page, 'The cleric waits.', true);
    await finishes("the companion's spell", `The cleric calls down a flame. ${flame} ${endTurnMarker}`, 1);
    await shot(page, 'turn-end-2-companion-spell');
    await say(page, `The wolf flees. ${call('end_combat_encounter', { end_reason: 'fighting_stopped' })}`, true);

    const shown = await storyCards(page);
    await page.reload();
    await open(page, cartId);
    // A campaign opens on the end of its story; the player loads what came before.
    const older = page.locator('[data-load-older]');
    for (let press = 0; press < 5 && (await older.count()); press += 1) {
      await older.click();
      await page.waitForTimeout(1500);
    }
    assert.deepEqual(await storyCards(page), shown, 'the same cards when the campaign is opened again');
    await shot(page, 'turn-end-3-opened-again');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
