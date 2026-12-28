// Click-through basic play: a whole player turn on SRD Lite done only with the panels, for a
// caster and a martial character, with each control's refusal checked too, then two area spells
// aimed from the map at a creature with another creature behind it. Real rendered UI, the
// Rust host and owner, and a stand-in model whose call markers make the GM start each fight and end
// the wolf's turns; the player's own actions are never typed.
//
// The browser session crates/sylvia-compare/browser/srd-lite-click-through.session.json starts four
// ready campaigns and names them here: The Rift Awakening three times (Neri Vale, a level-1 Bard, with
// two companions), for her turn and for each area spell, and Last Cart Through (Bram Alder, a level-2
// Fighter, with one companion).
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');

const origin = process.env.SYLVIA_TEST_WEBUI_ORIGIN;
const shots = process.env.SYLVIA_WEBUI_QA_OUTPUT;
const CASTER = { campaign: process.env.SYLVIA_TEST_CASTER_CAMPAIGN, id: '', name: 'Neri Vale', tag: 'caster' };
const MARTIAL = { campaign: process.env.SYLVIA_TEST_MARTIAL_CAMPAIGN, id: '', name: 'Bram Alder', tag: 'martial' };
const AREA = { campaign: process.env.SYLVIA_TEST_AREA_CAMPAIGN, id: '', name: 'Neri Vale', tag: 'area' };
const SLEEPER = { campaign: process.env.SYLVIA_TEST_SLEEP_CAMPAIGN, id: '', name: 'Neri Vale', tag: 'sleep' };
const WOLF = 'grey-wolf';
const BRIAR = 'briar-wolf';

const wolf = {
  creature_id: WOLF,
  name: 'Grey Wolf',
  source: 'A test wolf for the click-through journey.',
  armor_class: 11,
  hit_points: 60,
  speed: 40,
  initiative_modifier: -5,
  size_rank: 2,
  strength_score: 12,
  dexterity_score: 1,
  constitution_score: 12,
  intelligence_score: 3,
  wisdom_score: 12,
  charisma_score: 6,
  creature_type: 'beast',
};
/** A second wolf, for the area spells to reach past the first. */
const briar = { ...wolf, creature_id: BRIAR, name: 'Briar Wolf' };
/** @param {string} id @param {string} label @param {number[]} position */
const body = (id, label, position) => ({
  id,
  map_id: 'road',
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
    creature_type: id === WOLF || id === BRIAR ? 'beast' : 'humanoid',
    player: { label, kind: 'creature' },
  },
});
/** The GM's setup for a fight: the wolf `distance` ft east of the hero, the hero first; with `behind`,
 * the Briar Wolf stands that far east of the hero too, outside the initiative order; with
 * `wolfFirst`, the wolf's initiative is the highest the rules allow, so it goes first. */
const fightMarkers = (
  /** @type {{id: string, name: string}} */ hero,
  /** @type {number} */ distance,
  /** @type {number | undefined} */ behind = undefined,
  wolfFirst = false,
) =>
  `[call:prepare_srd_creature ${JSON.stringify(wolfFirst ? { ...wolf, initiative_modifier: 20 } : wolf)}] ${
    behind === undefined ? '' : `[call:prepare_srd_creature ${JSON.stringify(briar)}] `
  }[call:start_combat_encounter_entities ${JSON.stringify({
    first_actor: hero.id,
    second_actor: WOLF,
    first_surprised: false,
    second_surprised: false,
    tie_winner: 'first',
    combat_scenes: [
      {
        format: 1,
        map: {
          id: 'road',
          revision: 1,
          bounds: { min: [-30, -30, 0], max: [40, 30, 20] },
          grid: { cell_size: 5, unit: 'ft', origin: [-30, -30] },
          layers: [{ id: 'ground', min_elevation: 0, max_elevation: 20 }],
        },
        entities: [
          body(hero.id, hero.name, [0, 0, 0]),
          body(WOLF, wolf.name, [distance, 0, 0]),
          ...(behind === undefined ? [] : [body(BRIAR, briar.name, [behind, 0, 0])]),
        ],
        geometry: [],
        zones: [],
        terrain: [],
      },
    ],
  })}]`;
const endWolfTurn = 'The wolf circles. [call:end_combat_turn {}]';
/** The GM's side of a Reaction to the hero leaving the wolf's reach: the wolf lets the hero go, and the
 * saved movement carries on. The stand-in makes these calls only when the rules ask for them. */
const reactionMarkers = () =>
  `[call:prepare_srd_coordinate_opportunity ${JSON.stringify({
    reactor_state: WOLF,
    actor_can_see_target: true,
    target_can_see_actor: true,
    take_reaction: false,
  })}] [call:complete_srd_coordinate_movement ${JSON.stringify({ continue_movement: true })}]`;

/** @param {import('playwright').Page} page */
async function combat(page, campaignId) {
  return page.evaluate(async (campaignId) => {
    const response = await fetch('/api/command', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Sylvia-WebUI': '1' },
      body: JSON.stringify({
        id: `journey-${Date.now()}`,
        method: 'campaign_panels',
        params: { campaign_id: campaignId },
      }),
    });
    const surfaces = (await response.json()).result?.surfaces || [];
    return surfaces.find((surface) => surface.renderer === 'encounter')?.data?.combat || null;
  }, campaignId);
}

/** The reply has ended and the page has drawn the panels it read afterwards. @param {import('playwright').Page} page */
async function settled(page) {
  // The message box can stay open while Sylvia narrates, and a saved action is followed by its narration
  // after a short gap, so the page must stay quiet for a while, not just for one look.
  // The quiet counts from this look on: the last look may have been before the message was sent.
  await page.evaluate(() => {
    window.__journeyQuietSince = 0;
  });
  await page.waitForFunction(
    () => {
      const text = document.body.innerText;
      const quiet =
        !document.getElementById('player-input').disabled &&
        !text.includes('Sylvia is responding.') &&
        !/Streaming(?:…|\.\.\.)/.test(text);
      const now = Date.now();
      if (!quiet) window.__journeyQuietSince = 0;
      else if (!window.__journeyQuietSince) window.__journeyQuietSince = now;
      return quiet && now - window.__journeyQuietSince >= 3000;
    },
    null,
    { timeout: 120000, polling: 250 },
  );
}

/** The GM's side of the table, typed: fight setup and the wolf's turns. @param {import('playwright').Page} page */
async function gm(page, text) {
  const stop = page.locator('button').filter({ hasText: /^Stop here$/ });
  if (await stop.count()) await stop.first().click();
  await settled(page);
  await page.locator('#player-input').fill(text);
  const done = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === '/api/command' &&
      response.request().postDataJSON()?.method === 'submit_session_input',
    { timeout: 120000 },
  );
  await page.locator('#send-btn').click();
  await done;
  await settled(page);
}

/** @param {import('playwright').Page} page @param {string} name */
async function shot(page, name) {
  if (!shots) return;
  fs.mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: path.join(shots, `click-through-${name}.png`) });
}

/** The hero's turn, ending the wolf's turns through the GM. */
async function heroTurn(page, hero) {
  for (let tries = 0; tries < 4; tries += 1) {
    const state = await combat(page, hero.campaign);
    assert.ok(state?.encounter_active, 'the fight is on');
    if ((state.current_actor || state.active_actor) === hero.id) return state;
    // Initiative is rolled, so the wolf sometimes goes first. The stand-in GM has no call for its
    // turn, so that turn stops and waits: Stop here, then a message with no call of its own, ends it.
    const waiting = await page.locator('[data-action="leave-interrupted-turn"]').count();
    await gm(page, waiting ? 'The wolf hangs back.' : endWolfTurn);
  }
  assert.fail(`${hero.name} never got the turn`);
}

/** Wait until the engine's combat state passes `check`. */
async function until(page, hero, check, what) {
  const deadline = Date.now() + 120000;
  for (;;) {
    const state = await combat(page, hero.campaign);
    if (state && check(state)) return state;
    if (Date.now() > deadline) {
      await shot(page, 'timed-out');
      const queue = await page.locator('.ruleset-queue-panel').first().innerText().catch(() => '');
      const story = (await page.locator('#chronology').innerText().catch(() => '')).slice(-600);
      assert.fail(`timed out waiting for ${what}: ${JSON.stringify(state).slice(0, 300)}\nQueue: ${queue}\nStory: ${story}`);
    }
    await page.waitForTimeout(1000);
  }
}

/** Every card the app previews an action with, from its real answers, as the page's own drawing of it. */
function previewCards(page) {
  const cards = [];
  page.on('response', async (response) => {
    if (new URL(response.url()).pathname !== '/api/command') return;
    const method = response.request().postDataJSON()?.method;
    if (!/^(player_action_availability|preview_player_action|preview_panel_action)$/.test(method || '')) return;
    const result = (await response.json().catch(() => null))?.result;
    for (const answer of result?.results || [result]) if (answer?.preview) cards.push(answer.preview);
  });
  return cards;
}
/** No card the app sent is one the page turns away: it would show the player nothing of it. */
async function everyCardIsDrawn(page, cards) {
  assert.ok(cards.length > 0, 'the app sent preview cards');
  const refused = await page.evaluate(
    (cards) => cards.filter((card) => !window.SylviaResultCards.rulesetCardMarkup(card, 'preview')),
    cards,
  );
  assert.deepEqual(refused, [], 'the page draws every preview card the app sent');
}

/** Look again until `check` accepts what `read` gives, and return that: the page draws a moment after the
 * story and the engine, later still on a busy computer. */
async function comes(read, check, message) {
  const deadline = Date.now() + 120000;
  for (;;) {
    const seen = await read();
    if (check instanceof RegExp ? check.test(seen ?? '') : check(seen)) return seen;
    if (Date.now() > deadline) assert.fail(`${message}: ${seen}`);
    await new Promise((resolve) => setTimeout(resolve, 250));
  }
}

const strip = (page) => page.locator('.ruleset-map-panel .map-commit-strip [data-panel-action-id]');
const mapPanel = (page) => page.locator('.ruleset-map-panel');
const token = (page, id) => mapPanel(page).locator(`[data-tactical-entity="${id}"]`).first();

/** The strip's button enabled (or, with `off`, disabled with a rule's reason, not one of the page's passing
 * notices). Returns its text or reason. */
async function stripReady(page, off = false) {
  await page.waitForFunction(
    (off) => {
      const button = document.querySelector('.ruleset-map-panel .map-commit-strip [data-panel-action-id]');
      if (!button) return false;
      const reason = button.getAttribute('aria-description') || '';
      const passing =
        /Sylvia is responding|Sending your last action|Finishing queued actions|campaign is still loading/.test(reason) ||
        reason === 'Not available right now.';
      return off ? button.disabled && Boolean(reason) && !passing : !button.disabled;
    },
    off,
    { timeout: 120000 },
  );
  return off ? strip(page).getAttribute('aria-description') : strip(page).innerText();
}

/** Queue the strip's action, then Execute it when actions queue first; the queued row's text. */
async function commit(page) {
  const queueing = /^Queue\b/.test((await strip(page).innerText()).trim());
  await strip(page).click();
  if (!queueing) return '';
  // The queue can sit behind another tab; the map's note opens it, as a player would.
  const show = mapPanel(page).getByRole('button', { name: 'Show queue' });
  await show.waitFor();
  await show.click();
  const execute = page.locator('[data-sequence-execute]').first();
  await execute.waitFor();
  await page.waitForFunction(() => {
    const button = document.querySelector('[data-sequence-execute]');
    return button && !button.disabled;
  });
  const row = await page.locator('.ruleset-queue-panel').first().innerText();
  await execute.click();
  // Back to the Character panel's tab, as a player does before choosing the next action.
  await page.locator('[role="tab"]', { hasText: 'Character' }).first().click();
  return row;
}

/** Cast an area spell from the map's spell cards, aimed by clicking the wolf, and run it; the text of
 * the spell's result card in the story, which names every creature the spell reached. */
async function castAtWolf(page, hero, spell, name) {
  const cards = page.locator('#chronology .result-card');
  const before = await cards.count();
  const card = mapPanel(page).locator(`.map-spell-row [data-cast-spell="${spell}"]`).first();
  await card.waitFor();
  const off = async () =>
    (await card.getAttribute('aria-disabled')) === 'true' && ((await card.getAttribute('aria-description')) || 'off');
  await comes(off, (reason) => !reason, `${name} is offered on the map`);
  await card.click();
  await token(page, WOLF).click();
  await comes(() => stripReady(page), new RegExp(name), 'the commit strip names the spell');
  await commit(page);
  await until(page, hero, (state) => state.action_available === false, `${name} to spend the action`);
  await settled(page);
  await page.waitForFunction(
    ([count, title]) =>
      [...document.querySelectorAll('#chronology .result-card')]
        .slice(count)
        .some((card) => (card.textContent || '').includes(title)),
    [before, name],
    { timeout: 120000 },
  );
  const added = await cards.evaluateAll(
    (all, count) => all.slice(count).map((card) => card.textContent || ''),
    before,
  );
  const result = added.filter((text) => text.includes(name)).pop() || '';
  assert.doesNotMatch(result, /obstruction|Cover from the actual area source/i, `${name} is not refused for a creature`);
  return result;
}

/** The place [x, y] in feet on the map as it is drawn now: where it lies on the screen, `ground` when it is open
 * to a click, and `away`, how far the map has to scroll, when it lies outside the part in view. Nothing until both
 * tokens are drawn. */
function placeOnMap([ids, x, y]) {
  const view = document.querySelector('.ruleset-map-panel .tactical-scroll');
  const world = view?.querySelector('.tactical-world');
  if (!ids.every((id) => world?.querySelector(`[data-tactical-entity="${id}"]`)?.getBoundingClientRect().width))
    return null;
  const [box, edge] = [world.getBoundingClientRect(), view.getBoundingClientRect()];
  // The part in view, inside the map's border.
  const [left, top] = [edge.left + view.clientLeft, edge.top + view.clientTop];
  // The road runs from -30 to 40 ft east and from -30 to 30 ft south.
  const at = {
    x: Math.round(box.x + ((x + 30) / 70) * box.width),
    y: Math.round(box.y + ((y + 30) / 60) * box.height),
  };
  const middle = { x: left + view.clientWidth / 2, y: top + view.clientHeight / 2 };
  if (Math.abs(at.x - middle.x) > view.clientWidth / 2 - 2 || Math.abs(at.y - middle.y) > view.clientHeight / 2 - 2)
    return { middle, away: [at.x - middle.x, at.y - middle.y], scrolled: [view.scrollLeft, view.scrollTop] };
  return (
    document.elementFromPoint(at.x, at.y) === world && {
      ...at,
      ground: [((at.x - box.x) / box.width) * 70 - 30, ((at.y - box.y) / box.height) * 60 - 30],
    }
  );
}

/** Click the place [x, y] in feet on open ground; the ground clicked, to the pixel. */
async function clickMap(page, hero, place) {
  // The map is drawn anew after a click on it: wait for both tokens and for open ground at the place.
  const find = async () => (await page.waitForFunction(placeOnMap, [[hero.id, WOLF], ...place])).jsonValue();
  let at = await find();
  // How the map is framed varies a little, and it is lower while a line stands under it: a place out of view is
  // scrolled to with the wheel, as a player does.
  for (let turns = 0; at.away && turns < 3; turns += 1) {
    await page.mouse.move(at.middle.x, at.middle.y);
    await page.mouse.wheel(...at.away);
    await page.waitForFunction(
      ([left, top]) => {
        const view = document.querySelector('.ruleset-map-panel .tactical-scroll');
        return view && (view.scrollLeft !== left || view.scrollTop !== top);
      },
      at.scrolled,
    );
    at = await find();
  }
  assert.ok(at.ground, `the wheel brings ${place} into view on the map`);
  await page.mouse.click(at.x, at.y);
  return at.ground;
}

/** Where the hero's body stands on the saved map. */
async function standsAt(page, hero) {
  const bodies = JSON.parse(await mapBodies(page, hero.campaign)).flatMap((map) => map.bodies);
  return bodies.find((body) => [body.id, body.actor_ref, body.participant_ref].includes(hero.id))?.position;
}

/** Choose Move, click the place [x, y] and commit: the hero then stands on that very place, and the feet
 * spent are the feet to there. The queued row's text. */
async function moveTo(page, hero, place) {
  const movement = async () => (await combat(page, hero.campaign)).movement_remaining;
  const [before, from] = [await movement(), await standsAt(page, hero)];
  await mapPanel(page).locator('[data-tactical-action="move-walk"]').click();
  const ground = await clickMap(page, hero, place);
  await stripReady(page);
  const row = await commit(page);
  await until(page, hero, (state) => state.movement_remaining < before, `the move to ${place}`);
  await settled(page);
  const stands = await standsAt(page, hero);
  const off = Math.hypot(stands[0] - ground[0], stands[1] - ground[1]);
  assert.ok(off < 0.1, `${hero.name} stands at ${stands}, clicked ${ground}`);
  const feet = Math.hypot(stands[0] - from[0], stands[1] - from[1]);
  const spent = before - (await movement());
  assert.ok(Math.abs(spent - feet) < 0.01, `${feet} ft cost ${spent}`);
  return row;
}

/** The campaign's player character, read from its party panel. */
async function playerId(page, campaignId) {
  return page.evaluate(async (campaignId) => {
    const response = await fetch('/api/command', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Sylvia-WebUI': '1' },
      body: JSON.stringify({
        id: `journey-${Date.now()}`,
        method: 'campaign_panels',
        params: { campaign_id: campaignId },
      }),
    });
    const party = ((await response.json()).result?.surfaces || []).find((surface) => surface.renderer === 'party');
    return (party?.data?.participants || []).find((member) => member.data?.party_role === 'player_character')?.id;
  }, campaignId);
}

/** The map surface's bodies as the panels projection gives them, for a failure message. */
async function mapBodies(page, campaignId) {
  return page.evaluate(async (campaignId) => {
    const response = await fetch('/api/command', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Sylvia-WebUI': '1' },
      body: JSON.stringify({
        id: `journey-${Date.now()}`,
        method: 'campaign_panels',
        params: { campaign_id: campaignId },
      }),
    });
    const surfaces = (await response.json()).result?.surfaces || [];
    return JSON.stringify(
      surfaces
        .filter((surface) => Array.isArray(surface.data?.entities))
        .map((surface) => ({
          id: surface.id,
          renderer: surface.renderer,
          actor_reference: surface.data.actor_reference,
          bodies: surface.data.entities.map((body) => ({
            id: body.id,
            actor_ref: body.actor_ref,
            participant_ref: body.participant_ref ?? body.metadata?.participant_ref,
            position: body.position,
            keys: Object.keys(body).join(','),
          })),
        })),
    );
  }, campaignId);
}

/** Open a campaign from Home. */
async function openCampaign(page, hero) {
  await page.goto(origin + '/app.html');
  await page.locator('#home-view').waitFor({ state: 'visible' });
  await page.locator('#connecting-overlay').waitFor({ state: 'hidden' });
  await page.locator('#home-tutorial').waitFor({ state: 'hidden' });
  // Home lists the campaign under Recent, or as the Continue card when it was the last one played.
  await page.locator(`[data-home-campaign-id="${hero.campaign}"]`).last().click();
  await page.locator('#home-view').waitFor({ state: 'hidden' });
  await page.locator('#player-input').waitFor({ state: 'visible' });
  await settled(page);
  hero.id = await playerId(page, hero.campaign);
  assert.ok(hero.id, `${hero.name} is the player character`);
}

/** The Character panel shows the player's own character. */
async function characterPanelShows(page, hero) {
  const panel = page.locator('.ruleset-character-panel').first();
  await panel.waitFor({ state: 'visible' });
  await page.waitForFunction(
    (name) => (document.querySelector('.ruleset-character-panel')?.innerText || '').includes(name),
    hero.name,
    { timeout: 120000 },
  );
}

/** End the turn from the map and check the controls are off, with a reason, while the GM plays the wolf. */
async function endTurn(page, hero) {
  // End turn comes on once Sylvia has finished narrating the last queued step.
  const end = mapPanel(page).locator('.map-end-turn:enabled').filter({ hasText: /end/i }).first();
  await end.waitFor({ state: 'visible', timeout: 120000 });
  await end.click();
  await until(page, hero, (state) => (state.current_actor || state.active_actor) === WOLF, "the wolf's turn");
  await page.waitForTimeout(1500);
  await mapSays(page, /Grey Wolf.?s turn/);
  await comes(
    () => mapPanel(page).innerText(),
    (text) => !/Choose an acting character/.test(text),
    'the monster turn does not ask the player to act',
  );
  await shot(page, `${hero.tag}-wolf-turn`);
  // Any map action now is off and says it is the wolf's turn.
  await mapPanel(page).locator('[data-tactical-action^="attack-melee"]').first().click();
  await token(page, WOLF).click();
  await stripReady(page, true);
  await comes(
    () => mapPanel(page).locator('.map-commit-strip').innerText(),
    /Grey Wolf.?s turn/,
    'the commit strip says whose turn it is',
  );
  await settled(page);
}

// The map panel repaints a moment after the Story, so wait for its words rather than read them once.
async function mapSays(page, words) {
  await page.waitForFunction(
    (source) => new RegExp(source).test(document.querySelector('.ruleset-map-panel')?.innerText || ''),
    words.source,
    { timeout: 120000 },
  );
}

/**
 * The stand-in GM is given no call for the wolf's turn, so after three mistakes the Story asks the
 * player. Leaving the turn there (`stop`: Stop here, then a message; `end`: a message, then End its
 * turn and send) ends the wolf's turn without a model call, and the hero's turn comes back.
 * @param {import('playwright').Page} page @param {{id: string, name: string, campaign: string}} hero
 * @param {'stop' | 'end'} how
 */
async function leaveWolfTurn(page, hero, how) {
  const story = page.locator('#chronology');
  const stop = page.locator('[data-action="leave-interrupted-turn"]');
  await stop.waitFor({ state: 'visible', timeout: 180000 });
  await comes(() => story.innerText(), /struggling with Grey Wolf.s turn/, 'the Story says why it waits');
  await comes(
    () => story.innerText(),
    /If you stop, Grey Wolf takes no new action and its turn ends when you send your next message\./,
    'the Story says what stopping does',
  );
  // While the card waits, the map's controls point at it, not at a send in progress.
  await mapSays(page, /The GM didn.t finish Grey Wolf.s turn\. Use Keep trying or Stop here in the Story\./);
  await comes(
    () => mapPanel(page).innerText(),
    (text) => !/Sending your last action/.test(text),
    'the map does not wait for a send',
  );
  await shot(page, `${hero.name === CASTER.name ? 'caster' : 'martial'}-wolf-turn-failed`);
  const repliesBefore = await story.locator('.story-card.talk:not(:has(.player-message-text))').count();
  if (how === 'stop') {
    await stop.click();
    await page.waitForFunction(
      () => /takes no new action, its turn ends and the game goes on/.test(document.querySelector('#chronology')?.innerText || ''),
    );
    await mapSays(page, /The GM didn.t finish Grey Wolf.s turn\. It ends when you send your next message\./);
    await page.locator('#player-input').fill('I catch my breath.');
    await page.locator('#send-btn').click();
  } else {
    await page.locator('#player-input').fill('I catch my breath.');
    await page.locator('#send-btn').click();
    const end = page.locator('[data-action="discard-and-send"]');
    await end.waitFor({ state: 'visible' });
    assert.equal((await end.innerText()).trim(), 'End its turn and send');
    await comes(
      () => story.innerText(),
      /retry the turn, or end Grey Wolf.s turn here and send your message/,
      'the Story offers both ways on',
    );
    await mapSays(page, /The GM didn.t finish Grey Wolf.s turn\. Use Retry or End its turn and send in the Story\./);
    await end.click();
  }
  await until(page, hero, (state) => (state.current_actor || state.active_actor) === hero.id, `${hero.name}'s turn back`);
  await settled(page);
  // The hero's controls are back, and the GM answered the message.
  await mapPanel(page).locator('.map-end-turn:enabled').first().waitFor({ state: 'visible', timeout: 120000 });
  await comes(
    () => mapPanel(page).innerText(),
    (text) => !/The GM didn.t finish|Sending your last action/.test(text),
    'the map is past the wolf turn',
  );
  await comes(
    () => story.locator('.story-card.talk:not(:has(.player-message-text))').count(),
    (replies) => replies > repliesBefore,
    'the GM answered the message',
  );
  await shot(page, `${hero.name === CASTER.name ? 'caster' : 'martial'}-wolf-turn-left-${how}`);
}

test('click-through basic play: a caster and a martial character each play a whole turn from the panels', async () => {
  const browser = await chromium.launch({
    headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  const errors = [];
  try {
    const context = await browser.newContext({ viewport: { width: 1920, height: 1080 } });
    const page = await context.newPage();
    page.setDefaultTimeout(120000);
    page.on('pageerror', (error) => errors.push(error.message));
    const cards = previewCards(page);

    // The caster: a cantrip from the Character panel, a refused second cast, a move, End turn.
    const caster = { ...CASTER, wolfDistance: 20 };
    await openCampaign(page, caster);
    await characterPanelShows(page, caster);
    await shot(page, 'caster-opened');
    await gm(page, `A wolf steps out of the trees. ${fightMarkers(caster, caster.wolfDistance)}`);
    await heroTurn(page, caster);
    await characterPanelShows(page, caster);
    await comes(
      () => mapPanel(page).innerText(),
      (text) => !/Choose an acting character/.test(text),
      'the map acts for the player character',
    );
    await shot(page, 'caster-turn');

    await page.locator('[data-grimoire-spell="vicious_mockery"]').first().click();
    await token(page, WOLF).click();
    await comes(() => stripReady(page), /Vicious Mockery/, 'the commit strip names the spell');
    // 20 ft between their middles is 15 between their circles, and the map says it once.
    await mapSays(page, /Target: Grey Wolf, 15 ft from Neri Vale/);
    await mapSays(page, /Firing line meets: Grey Wolf\./);
    assert.doesNotMatch(await mapPanel(page).innerText(), /Distance/, 'one distance to one target');
    await shot(page, 'caster-distance');
    const castRow = await commit(page);
    if (castRow) {
      assert.match(castRow, /Vicious Mockery/, 'the queued row names the spell');
      assert.match(castRow, /Grey Wolf/, 'the queued row names the target');
    }
    await until(page, caster, (state) => state.action_available === false, 'the cast to spend the action');
    await settled(page);
    await shot(page, 'caster-cast');

    // A second action spell is off, on the Character panel and on the map's spell cards, and says why.
    // The card is off with a busy note while the queue finishes; wait for the rules' own reason.
    await page.waitForFunction(
      () => {
        const card = document.querySelector('.grim-spell[data-grimoire-spell="dissonant_whispers"]');
        const reason = card?.getAttribute('aria-description') || card?.getAttribute('title') || '';
        return card?.getAttribute('aria-disabled') === 'true' && /\baction\b/i.test(reason);
      },
      null,
      { timeout: 120000 },
    );
    const whispers = page.locator('.grim-spell[data-grimoire-spell="dissonant_whispers"]').first();
    const spentReason =
      (await whispers.getAttribute('aria-description')) || (await whispers.getAttribute('title')) || '';
    assert.match(spentReason, /\baction\b/i, 'a second cast is off because the action is spent');
    assert.doesNotMatch(spentReason, /responding/, 'the reason is the rules, not a busy GM');
    const mapWhispers = mapPanel(page).locator('.map-spell-row [data-cast-spell="dissonant_whispers"]');
    if (await mapWhispers.count())
      await comes(() => mapWhispers.first().getAttribute('aria-disabled'), /^true$/, 'the map card is off too');
    await shot(page, 'caster-action-spent');

    // Off every line of the map's grid, then a few feet on, at an angle.
    const moveRow = await moveTo(page, caster, [-11.3, 3.8]);
    if (moveRow) {
      assert.match(
        moveRow,
        /Move \d+(\.\d)? ft/,
        `the queued move reads to a tenth; the map has ${await mapBodies(page, caster.campaign)}`,
      );
      assert.doesNotMatch(moveRow, /\[/, 'no raw coordinates');
    }
    await moveTo(page, caster, [-14.6, 8.9]);
    await comes(
      () => mapPanel(page).innerText(),
      (text) => !/remaining \d+\.\d\d|\d\.\d\d+ ft/.test(text),
      'no feet on the map read finer than a tenth',
    );
    await shot(page, 'caster-moved');
    await endTurn(page, caster);
    await leaveWolfTurn(page, caster, 'end');

    // The martial: step in, a queued and withdrawn set switch, a greatsword attack from the map bar, a refused second attack, End turn.
    const martial = { ...MARTIAL, wolfDistance: 10 };
    await openCampaign(page, martial);
    await characterPanelShows(page, martial);
    await gm(page, `A wolf blocks the cart. ${fightMarkers(martial, martial.wolfDistance)}`);
    await heroTurn(page, martial);
    await characterPanelShows(page, martial);
    await shot(page, 'martial-turn');

    await moveTo(page, martial, [4.6, 0]);

    // Inventory: the set in hand offers nothing; switching sets queues one step, says so, and can't be queued twice.
    await page.locator('[role="tab"]', { hasText: 'Inventory' }).first().click();
    const inventory = page.locator('[data-panel-id="dnd-inventory"]').first();
    await comes(
      () => inventory.locator('[data-equipment-row="melee"] [data-panel-action-id]').count(),
      (buttons) => buttons === 0,
      'the set in hand offers nothing',
    );
    const useRanged = inventory.locator('[data-equipment-row="ranged"] [data-panel-action-id]');
    await comes(() => useRanged.innerText(), /^Use this set$/, 'the other set can be used');
    await useRanged.click();
    const note = inventory.locator('.map-queue-note');
    await note.waitFor();
    await comes(
      () => note.innerText(),
      /Queued a switch to the Ranged set · 1 waiting in the queue/,
      'the Inventory says what is queued',
    );
    await page.waitForFunction(
      () =>
        document.querySelector('[data-panel-id="dnd-inventory"] [data-equipment-row="ranged"] [data-panel-action-id]')
          ?.disabled,
    );
    await comes(() => useRanged.getAttribute('aria-description'), /Already in the queue/, 'the set says why it is off');
    // Bram's ranged pair holds a shortbow: with the switch to it queued, Ranged is a choice.
    const ranged = mapPanel(page).locator('[data-tactical-action="attack-ranged-dexterity"]');
    await page
      .waitForFunction(
        () => document.querySelector('[data-tactical-action="attack-ranged-dexterity"]')?.disabled === false,
        null,
        { timeout: 120000 },
      )
      .catch(async () =>
        assert.fail(`Ranged is a choice once the switch is queued (${await ranged.getAttribute('aria-description')})`),
      );
    await shot(page, 'martial-set-queued');
    await note.getByRole('button', { name: 'Show queue' }).click();
    await page.locator('[data-sequence-remove]').first().click();
    await note.waitFor({ state: 'detached' });
    await page.waitForFunction(
      () =>
        !document.querySelector('[data-panel-id="dnd-inventory"] [data-equipment-row="ranged"] [data-panel-action-id]')
          ?.disabled,
    );

    // With the melee set in hand and no switch queued, Ranged is off and says what to do; he has
    // no Fly Speed, so Fly is off.
    await page.waitForFunction(() => document.querySelector('[data-tactical-action="attack-ranged-dexterity"]')?.disabled);
    await comes(
      () => ranged.getAttribute('aria-description'),
      /^Shortbow isn’t in hand\. Use its weapon set first\.$/,
      'Ranged says what to do',
    );
    const fly = mapPanel(page).locator('[data-tactical-action="move-fly"]');
    await comes(() => fly.isDisabled(), (off) => off, 'Fly is off without a Fly Speed');
    await comes(() => fly.getAttribute('aria-description'), /^No Fly Speed\.$/, 'Fly says why it is off');
    await fly.click({ force: true });
    assert.equal(await fly.getAttribute('aria-pressed'), 'false', 'clicking the off Fly choice changes nothing');

    const melee = mapPanel(page).locator('[data-tactical-action="attack-melee-strength"]');
    await comes(() => melee.innerText(), /Greatsword/i, 'the bar names the weapon in full');
    await melee.click();
    await token(page, WOLF).click();
    await comes(() => stripReady(page), /Greatsword/i, 'the commit strip names the weapon');
    await commit(page);
    await until(page, martial, (state) => state.action_available === false, 'the attack to spend the action');
    await settled(page);
    await shot(page, 'martial-attacked');

    // The attack stays chosen on the map; with the action spent its button is off with the reason.
    if (!(await strip(page).count())) {
      await melee.click();
      await token(page, WOLF).click();
    }
    await comes(() => stripReady(page, true), /action|attack/i, 'a second attack is off with its reason');
    await shot(page, 'martial-action-spent');
    // Stepping away from the wolf draws its Reaction. The queue stops after the move for the GM's
    // decision. The GM's answer to the move leaves it unsettled, so the rest of the queue waits with
    // one sentence and Execute on; the player asks in the message box, the GM settles it, and Execute
    // ends the turn. The player never needs Clear queue to get the turn back.
    await mapPanel(page).locator('[data-tactical-action="move-walk"]').click();
    await clickMap(page, martial, [-5.4, 0]);
    await comes(() => stripReady(page), /^Queue\b/, 'the step away can be queued');
    await strip(page).click();
    await mapPanel(page).getByRole('button', { name: 'Show queue' }).waitFor();
    const endMove = mapPanel(page).locator('.map-end-turn:enabled').filter({ hasText: /end/i }).first();
    await endMove.waitFor({ state: 'visible', timeout: 120000 });
    await endMove.click();
    // The queue sits behind the Character tab; the player opens it, as one would to see why.
    await settled(page);
    await page.locator('[role="tab"]', { hasText: 'Queued actions' }).first().click();
    await page.waitForFunction(
      () => /the rest of the queue waits/.test(document.querySelector('.ruleset-queue-panel')?.textContent || ''),
      null,
      { timeout: 120000 },
    );
    await settled(page);
    const waiting = await comes(
      () => page.locator('.ruleset-queue-panel').first().innerText(),
      /Ask the GM about it in the message box, then press Execute\./,
      'the queue says what to do',
    );
    assert.doesNotMatch(waiting, /selection is invalid|Resolve .*decision/);
    assert.match(waiting, /End combat turn/, 'End turn is still queued');
    await shot(page, 'martial-reaction-waiting');
    await gm(page, `I ask whether the wolf lets Bram go. ${reactionMarkers()}`);
    await comes(
      () => page.locator('#chronology').innerText(),
      /Saved movement completion/i,
      'the GM settled the Reaction and the move finished',
    );
    const execute = page.locator('[data-sequence-run]').first();
    await execute.waitFor({ timeout: 120000 });
    await page.waitForFunction(() => document.querySelector('[data-sequence-run]')?.disabled === false, null, {
      timeout: 120000,
    });
    await execute.click();
    await until(page, martial, (state) => (state.current_actor || state.active_actor) === WOLF, "the wolf's turn");
    await settled(page);
    await shot(page, 'martial-reaction-settled');
    await leaveWolfTurn(page, martial, 'stop');

    // Area spells aimed at a creature: Thunderwave from Neri through the wolf reaches the Briar Wolf
    // behind it, and in another fight Sleep's point lands on the wolf itself.
    const area = { ...AREA, wolfDistance: 5 };
    await openCampaign(page, area);
    await characterPanelShows(page, area);
    await gm(page, `Two wolves come up the road. ${fightMarkers(area, area.wolfDistance, 12)}`);
    await heroTurn(page, area);
    const wave = await castAtWolf(page, area, 'thunderwave', 'Thunderwave');
    assert.match(wave, /Grey Wolf/, 'Thunderwave reaches the wolf');
    assert.match(wave, /Briar Wolf/, 'Thunderwave reaches the wolf behind it');
    await shot(page, 'area-thunderwave');
    const sleeper = { ...SLEEPER, wolfDistance: 20 };
    await openCampaign(page, sleeper);
    await characterPanelShows(page, sleeper);
    // Here the wolf goes first: its turn stops, and the hero's turn comes after Stop here and a message.
    await gm(page, `Two wolves come up the road. ${fightMarkers(sleeper, sleeper.wolfDistance, 23, true)}`);
    await heroTurn(page, sleeper);
    const sleep = await castAtWolf(page, sleeper, 'sleep', 'Sleep');
    assert.match(sleep, /Grey Wolf/, 'Sleep reaches the wolf it was aimed at');
    await shot(page, 'area-sleep');
    await everyCardIsDrawn(page, cards);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
