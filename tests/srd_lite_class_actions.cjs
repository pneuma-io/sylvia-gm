// Class features, standard actions, rests and the Healer's Kit from the panels in real SRD Lite
// play: real rendered UI, the Rust host and owner, and a stand-in model whose call markers make the
// GM start fights and end the wolf's turns. The browser session
// crates/sylvia-compare/browser/srd-lite-class-actions.session.json starts three ready campaigns
// and names them here: Last Cart Through (the player's fighter, Bram Alder, with a cleric companion),
// Rift Awakening (the player's bard, Neri Vale, with a fighter and a cleric companion) and The
// Cartographer's Wake (the player's level-2 rogue, Pip Venn).
//
// Each control is clicked as a player would, and each one that can't be used now is shown off with
// its reason in words: a used-up Second Wind, a spent Bonus Action or Action, a rest in a fight, a
// companion's feature the player doesn't control, a Healer's Kit on a creature that isn't dying.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');

const origin = process.env.SYLVIA_TEST_WEBUI_ORIGIN;
const cartId = process.env.SYLVIA_TEST_CART_CAMPAIGN_ID;
const riftId = process.env.SYLVIA_TEST_RIFT_CAMPAIGN_ID;
const wakeId = process.env.SYLVIA_TEST_WAKE_CAMPAIGN_ID;
const shots = process.env.SYLVIA_WEBUI_QA_OUTPUT;
const WOLF = 'rift-wolf';

const wolfMarker =
  '[call:prepare_srd_creature ' +
  JSON.stringify({
    creature_id: WOLF,
    name: 'Rift Wolf',
    source: 'A test wolf for the class actions journey.',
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

/** Whose turn it is in the fight. @param {any} combat */
function onTurn(combat) {
  return combat.current_actor || combat.active_actor;
}

/** @param {any} projection @param {string} id */
function entityOf(projection, id) {
  return (projection?.surfaces || []).find((surface) => surface.id === 'dnd-character')?.data?.entities?.[id] || {};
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

/** Waits until `check` holds for the campaign's panels. */
async function untilPanels(
  /** @type {import('playwright').Page} */ page,
  /** @type {string} */ campaignId,
  /** @type {(projection: any) => boolean} */ check,
  /** @type {string} */ what,
) {
  for (let tries = 0; tries < 120; tries += 1) {
    const projection = await panels(page, campaignId);
    if (check(projection)) return projection;
    await page.waitForTimeout(1000);
  }
  assert.fail(`never: ${what}`);
}

/** The Game Master's next reply, once it is complete. @param {import('playwright').Page} page */
function replied(page) {
  return page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === '/api/command' &&
      response.request().postDataJSON()?.method === 'submit_session_input',
    { timeout: 120000 },
  );
}

/**
 * Sends the player's words; the stand-in GM acts on their call markers. Starting a fight or ending
 * the player's turn may hand the turn to the wolf, whose move the markers can't know: given the fight's
 * campaign as `wolfMayAct`, the GM's "needs the player" stop is then accepted on the wolf's turn alone,
 * and `turnOf` ends that turn.
 * @param {import('playwright').Page} page @param {string} text @param {string} [wolfMayAct]
 */
async function say(page, text, wolfMayAct = '') {
  // A turn the GM was owed and left (see wolfMayAct) offers to stop there first.
  const stop = page.locator('button').filter({ hasText: /^Stop here$/ });
  if (await stop.count()) await stop.first().click();
  await page.waitForFunction(() => !document.getElementById('player-input').disabled);
  await page.locator('#player-input').fill(text);
  const done = replied(page);
  await page.locator('#send-btn').click();
  const answer = await (await done).json();
  if (wolfMayAct && answer.error?.code === 'provider_turn_needs_player') {
    await stop
      .first()
      .waitFor({ state: 'visible', timeout: 10000 })
      .then(() => stop.first().click())
      .catch(() => {});
    const combat = combatOf(await panels(page, wolfMayAct));
    assert.equal(onTurn(combat), WOLF, "only the wolf's turn may stop the reply");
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

/** Confirms the action if Sylvia asks, then runs the queued step if one waits. @param {import('playwright').Page} page */
async function confirmAndRun(page) {
  const dialog = page.locator('dialog.player-action-dialog');
  if (
    await dialog
      .waitFor({ state: 'visible', timeout: 4000 })
      .then(() => true)
      .catch(() => false)
  )
    await dialog.locator('button[value="confirm"]').click();
  // The queue may be a docked tab behind the Character panel: open it to run the step, then go back.
  const queueTab = page.locator('.ruleset-panel-tab[data-workspace-panel="sylvia.action-queue"]').first();
  const reopen = (await page.locator('[data-sequence-execute]').count()) === 0 && (await queueTab.isVisible());
  if (reopen) await queueTab.click();
  const ready = await page
    .waitForFunction(
      () => {
        const button = document.querySelector('[data-sequence-execute]');
        return button && !button.disabled;
      },
      null,
      { timeout: 6000 },
    )
    .then(() => true)
    .catch(() => false);
  if (ready) await page.locator('[data-sequence-execute]').click();
  if (reopen) await page.locator('.ruleset-panel-tab[data-workspace-panel="dnd-character"]').first().click();
}

/**
 * Answers the question a rest asks before it runs, and waits for the reply the rest brings: words sent before
 * its end would wait behind it.
 * @param {import('playwright').Page} page @param {string} name
 */
async function takeRest(page, name) {
  const dialog = page.locator('dialog.ask-dialog');
  await dialog.waitFor({ state: 'visible' });
  assert.equal(await dialog.locator('h2').innerText(), name);
  assert.match(await dialog.locator('.ask-dialog-message').innerText(), /can’t be undone\.$/);
  const done = replied(page);
  await dialog.locator('button[value="confirm"]').click();
  await done;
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

/** Shows one character on the Character panel, chosen from the party panel, or in a fight from the map. */
async function inspect(/** @type {import('playwright').Page} */ page, /** @type {string} */ id) {
  const party = page.locator(`[data-party-select-actor="${id}"]`).first();
  const onMap = page.locator(`.ruleset-map-panel [data-tactical-entity="${id}"]`).first();
  await party.or(onMap).first().waitFor({ state: 'visible' });
  await ((await party.isVisible()) ? party : onMap).click();
  await page.locator(`.ruleset-character-panel [data-character-details="${id}"]`).waitFor({ state: 'visible' });
  // The panels act once the GM's reply has ended.
  await page.waitForFunction(() => !document.querySelector('[aria-description^="Sylvia is responding"]'), null, {
    timeout: 60000,
  });
}

/** The Character panel's button for a feature, by its action. @param {import('playwright').Page} page @param {string} id */
function feature(page, id) {
  return page.locator(
    `.ruleset-character-panel :is([data-panel-action-id="${id}"], [data-say-action="${id}"], [data-ready-map-action="${id}"])`,
  );
}

/** A feature button is off, with this reason on the button in words. */
async function offWith(
  /** @type {import('playwright').Page} */ page,
  /** @type {string} */ id,
  /** @type {RegExp} */ reason,
) {
  // The reason can first be the reply's gate ("Sylvia is responding"); wait for this one.
  let seen = '';
  for (const deadline = Date.now() + 30000; Date.now() < deadline; await page.waitForTimeout(250)) {
    const buttons = await feature(page, id).evaluateAll((items) =>
      items.map((item) => ({
        off: /** @type {HTMLButtonElement} */ (item).disabled,
        why: item.querySelector('[data-action-why]')?.textContent || '',
      })),
    );
    seen = JSON.stringify(buttons);
    if (buttons.length && buttons[0].off && reason.test(buttons[0].why)) return;
  }
  assert.fail(`${id} is not off with ${reason}: ${seen}`);
}

/** The message box gets these words for the GM, unsent; then it is cleared. */
async function composed(/** @type {import('playwright').Page} */ page, /** @type {string} */ words) {
  await page.waitForFunction((words) => document.getElementById('player-input').value.includes(words), words);
  await page.locator('#player-input').fill('');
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
    if (onTurn(combat) !== id) {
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
      await say(page, waiting ? 'The wolf hangs back.' : `The wolf circles. ${endTurnMarker}`, campaignId);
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

/** Readies a map action from the map's action bar and queues it, with a target when one is given. */
async function mapAction(
  /** @type {import('playwright').Page} */ page,
  /** @type {string} */ actionId,
  /** @type {string | null} */ target,
) {
  const map = page.locator('.ruleset-map-panel');
  await map.locator(`[data-tactical-action="${actionId}"]`).first().click();
  if (target) await map.locator(`[data-tactical-entity="${target}"]`).click();
}

/** The map's commit button turns on, is clicked, and the step runs. @param {import('playwright').Page} page */
async function commitMapAction(page) {
  await page.waitForFunction(() => {
    const button = document.querySelector('.ruleset-map-panel .map-commit-strip [data-panel-action-id]');
    return button && !button.disabled;
  });
  await page.locator('.ruleset-map-panel .map-commit-strip [data-panel-action-id]').click();
  await confirmAndRun(page);
}

/** The map's commit button stays off and says why. @param {import('playwright').Page} page @param {RegExp} reason */
async function commitRefused(page, reason) {
  await page.waitForFunction(
    () => {
      const button = document.querySelector('.ruleset-map-panel .map-commit-strip [data-panel-action-id]');
      return button && button.disabled && button.getAttribute('aria-description');
    },
    null,
    { timeout: 30000 },
  );
  assert.match(
    await page.locator('.ruleset-map-panel .map-commit-strip [data-panel-action-id]').getAttribute('aria-description'),
    reason,
  );
}

async function launch() {
  return chromium.launch({
    headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
}

test("a fighter's features, the rests, the standard actions and a companion's features", async () => {
  const browser = await launch();
  try {
    const context = await browser.newContext({ viewport: { width: 1920, height: 1032 } });
    const page = await context.newPage();
    page.setDefaultTimeout(20000);
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await open(page, cartId);
    const start = await panels(page, cartId);
    const party = charactersByClass(start);
    const { fighter, cleric } = party;
    assert.ok(fighter && cleric, `the party: ${JSON.stringify(party)}`);
    const secondWind = async () => entityOf(await panels(page, cartId), fighter).resources?.second_wind;

    // Second Wind from its tile, twice; then the tile is off: no uses left.
    await inspect(page, fighter);
    const uses = await secondWind();
    assert.equal(uses, 2, 'a level-2 fighter has two uses of Second Wind');
    await shot(page, 'cart-1-fighter-sheet');
    await feature(page, 'second-wind').click();
    await confirmAndRun(page);
    await untilPanels(page, cartId, (p) => entityOf(p, fighter).resources?.second_wind === 1, 'Second Wind used once');
    await settled(page);
    await feature(page, 'second-wind').click();
    await confirmAndRun(page);
    await untilPanels(page, cartId, (p) => entityOf(p, fighter).resources?.second_wind === 0, 'Second Wind used twice');
    await settled(page);
    await offWith(page, 'second-wind', /No uses left/);
    // Action Surge needs a turn in a fight.
    await offWith(page, 'action-surge', /Only in a fight/);
    await shot(page, 'cart-2-second-wind-spent');

    // A Short Rest brings one use back, for the whole party in one step.
    await feature(page, 'short-rest').click();
    await takeRest(page, 'Short Rest');
    await untilPanels(page, cartId, (p) => entityOf(p, fighter).resources?.second_wind === 1, 'the Short Rest');
    await settled(page);
    await page.getByText('Short rest', { exact: false }).first().waitFor({ state: 'visible' });
    await shot(page, 'cart-3-short-rest');

    // The cleric is the GM's companion: Channel Divinity is shown off, and says why.
    await inspect(page, cleric);
    await offWith(page, 'channel-divinity', /control this character/);
    await shot(page, 'cart-4-companion-feature-off');

    // A Long Rest brings both uses back.
    await inspect(page, fighter);
    await feature(page, 'long-rest').click();
    await takeRest(page, 'Long Rest');
    await untilPanels(page, cartId, (p) => entityOf(p, fighter).resources?.second_wind === 2, 'the Long Rest');
    await settled(page);

    // A fight: the fighter beside the wolf.
    const fight =
      '[call:start_combat_encounter_entities ' +
      JSON.stringify({
        first_actor: fighter,
        second_actor: WOLF,
        first_surprised: false,
        second_surprised: false,
        tie_winner: 'first',
        combat_scenes: scene([body(fighter, 'Fighter', [0, 0, 0]), body(WOLF, 'Rift Wolf', [5, 0, 0])]),
      }) +
      ']';
    await say(page, `The wolf bursts out of the brush. ${wolfMarker} ${fight}`, cartId);
    await turnOf(page, cartId, fighter);
    await inspect(page, fighter);
    await shot(page, 'cart-5-fighter-turn');

    // The fighter has no Bardic Inspiration: the map's choice is off and says so.
    await page.waitForFunction(
      () =>
        document
          .querySelector('.ruleset-map-panel [data-tactical-action="bardic-inspiration"]')
          ?.getAttribute('aria-description') === 'No Bardic Inspiration.',
    );
    assert.equal(
      await page.locator('.ruleset-map-panel [data-tactical-action="bardic-inspiration"]').isDisabled(),
      true,
    );

    // No rest in a fight.
    await offWith(page, 'long-rest', /Not during a fight/);
    await offWith(page, 'short-rest', /Not during a fight/);

    // The Healer's Kit readies on the map; the wolf isn't dying, so the commit is off and says so,
    // in the rule's own words where the build shows them and in the general words otherwise.
    await feature(page, 'healers-kit').click();
    await page.locator(`.ruleset-map-panel [data-tactical-entity="${WOLF}"]`).click();
    await commitRefused(page, /Only a dying creature at 0 Hit Points can be stabilized|prerequisites are not currently met/);
    await shot(page, 'cart-6-healers-kit-refused');

    // Hide asks the GM: the words go in the message box.
    await page.locator('.ruleset-map-panel [data-say-action="hide"]').click();
    await composed(page, 'I take the Hide action.');

    // Second Wind as the Bonus Action; then the tile is off: the Bonus Action is spent.
    await feature(page, 'second-wind').click();
    await confirmAndRun(page);
    await untilPanels(
      page,
      cartId,
      (p) => entityOf(p, fighter).resources?.second_wind === 1,
      'Second Wind in the fight',
    );
    await settled(page);
    const wound = entityOf(await panels(page, cartId), fighter);
    assert.equal(
      wound.bonus_action_available,
      false,
      `Second Wind spends the Bonus Action: ${JSON.stringify({ bonus: wound.bonus_action_available, last: wound.last_bonus_action })}`,
    );
    await offWith(page, 'second-wind', /Bonus action used/);

    // Dodge spends the Action; Disengage then can't be committed, and says why.
    await mapAction(page, 'dodge', null);
    await commitMapAction(page);
    await untilPanels(page, cartId, (p) => combatOf(p).action_available === false, 'the Dodge');
    await settled(page);
    await mapAction(page, 'disengage', null);
    await commitRefused(page, /action/i);
    await shot(page, 'cart-7-action-spent');

    // Action Surge gives another Action; Disengage goes through.
    await feature(page, 'action-surge').click();
    await confirmAndRun(page);
    await untilPanels(page, cartId, (p) => combatOf(p).action_available === true, 'the Action Surge');
    await settled(page);
    await mapAction(page, 'disengage', null);
    await commitMapAction(page);
    await untilPanels(page, cartId, (p) => combatOf(p).action_available === false, 'the Disengage');
    await settled(page);
    await shot(page, 'cart-8-surge-and-disengage');

    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("a companion's features, a bard's Bardic Inspiration on an ally, and Help against the wolf", async () => {
  const browser = await launch();
  try {
    const context = await browser.newContext({ viewport: { width: 1920, height: 1032 } });
    const page = await context.newPage();
    page.setDefaultTimeout(20000);
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await open(page, riftId);
    const start = await panels(page, riftId);
    const { bard, fighter, cleric } = charactersByClass(start);
    assert.ok(bard && fighter && cleric, 'the Rift party has a bard, a fighter and a cleric');
    const inspiration = async () => entityOf(await panels(page, riftId), bard).resources?.bardic_inspiration;

    // Bram is the GM's companion here: his Second Wind is off, and says why.
    await inspect(page, fighter);
    await offWith(page, 'second-wind', /control this character/);
    await shot(page, 'rift-0-companion-features-off');

    const fight =
      '[call:start_combat_encounter_entities ' +
      JSON.stringify({
        first_actor: bard,
        second_actor: WOLF,
        first_surprised: false,
        second_surprised: false,
        tie_winner: 'first',
        combat_scenes: scene([
          body(bard, 'Neri Vale', [0, 0, 0]),
          body(fighter, 'Fighter', [0, 5, 0]),
          body(cleric, 'Cleric', [25, 0, 0]),
          body(WOLF, 'Rift Wolf', [5, 0, 0]),
        ]),
      }) +
      ']';
    await say(page, `The wolf steps out of the rift. ${wolfMarker} ${fight}`, riftId);
    await turnOf(page, riftId, bard);
    await inspect(page, bard);
    const before = await inspiration();

    // Help on the cleric 25 ft away is refused in player words, not the rules' schema words.
    await mapAction(page, 'help', cleric);
    await commitRefused(page, /^This action can’t be used on that target from where you are\.$/);
    await shot(page, 'rift-1-help-out-of-reach');
    await page.keyboard.press('Escape');

    // The bard has Bardic Inspiration: the map's choice is not off for want of it.
    assert.notEqual(
      await page
        .locator('.ruleset-map-panel [data-tactical-action="bardic-inspiration"]')
        .getAttribute('aria-description'),
      'No Bardic Inspiration.',
    );

    // In the fight the tile readies the feature on the map; the fighter is chosen there.
    await feature(page, 'bardic-inspiration').click();
    await page.locator(`.ruleset-map-panel [data-tactical-entity="${fighter}"]`).click();
    await shot(page, 'rift-1-inspiration-ready');
    await commitMapAction(page);
    await untilPanels(
      page,
      riftId,
      (p) => entityOf(p, bard).resources?.bardic_inspiration === before - 1,
      'the inspiration',
    );
    await settled(page);
    await offWith(page, 'bardic-inspiration', /Bonus action used/);
    await shot(page, 'rift-2-bonus-action-spent');

    // Help against the wolf, no ally named: the Action is spent.
    await mapAction(page, 'help', WOLF);
    await commitMapAction(page);
    await untilPanels(page, riftId, (p) => combatOf(p).action_available === false, 'the Help');
    await settled(page);
    await mapAction(page, 'help', WOLF);
    await commitRefused(page, /action/i);
    await shot(page, 'rift-3-help-given');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test("a rogue's Cunning Action from the Character panel", async () => {
  const browser = await launch();
  try {
    const context = await browser.newContext({ viewport: { width: 1920, height: 1032 } });
    const page = await context.newPage();
    page.setDefaultTimeout(20000);
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await open(page, wakeId);
    const { rogue } = charactersByClass(await panels(page, wakeId));
    assert.ok(rogue, 'the party has a rogue');

    // Outside a fight Cunning Action is off, and says why.
    await inspect(page, rogue);
    await offWith(page, 'cunning-dash', /Only in a fight|Not your turn/);
    await shot(page, 'wake-0-cunning-off');

    const fight =
      '[call:start_combat_encounter_entities ' +
      JSON.stringify({
        first_actor: rogue,
        second_actor: WOLF,
        first_surprised: false,
        second_surprised: false,
        tie_winner: 'first',
        combat_scenes: scene([body(rogue, 'Pip Venn', [0, 0, 0]), body(WOLF, 'Rift Wolf', [25, 0, 0])]),
      }) +
      ']';
    await say(page, `The wolf lopes out of the fog. ${wolfMarker} ${fight}`, wakeId);
    await turnOf(page, wakeId, rogue);
    await inspect(page, rogue);

    // Cunning Dash doubles the turn's movement and spends the Bonus Action. Each tile is shown once.
    assert.equal(await feature(page, 'cunning-dash').count(), 1, 'Cunning Dash is one tile');
    assert.equal(await feature(page, 'cunning-disengage').count(), 1, 'Cunning Disengage is one tile');
    await feature(page, 'cunning-dash').click();
    await confirmAndRun(page);
    await untilPanels(page, wakeId, (p) => combatOf(p).movement_remaining === 60, 'the Dash');
    await settled(page);
    // With the Bonus Action spent, Disengage is off and says why.
    await offWith(page, 'cunning-disengage', /Bonus action used/);
    await shot(page, 'wake-1-cunning-dash');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});
