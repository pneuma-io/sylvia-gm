// Casting and attacking from the panels in a real SRD Lite fight: real rendered UI, the Rust host
// and owner, and a stand-in model whose call markers make the GM start the fight and end the wolf's
// turns. The browser session crates/sylvia-compare/browser/srd-lite-panel-cast.session.json starts
// the campaign (Rift Awakening: Neri Vale, a level-1 Bard) and names it here.
//
// Neri's first turn, with no token click: the Character panel opens on Neri; a spell card readies
// Vicious Mockery, a click on the wolf targets it, and Queue takes it. A second cast is then off at
// Queue time, saying the action is already queued; Execute resolves the first. The spent action then
// turns the cards and Queue off with the rules check's reason. Neri's next turn: a move queued from
// the map bar, then a melee attack queued behind it. When Execute refuses the attack because the
// wolf is still out of reach, the queue says why and the map keeps Neri acting with the wolf
// targeted; a second move and attack then resolve.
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
    initiative_modifier: -10,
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
    second_surprised: true,
    tie_winner: 'first',
    combat_scenes: [
      {
        format: 1,
        map: {
          id: 'clearing',
          revision: 1,
          bounds: { min: [-20, -20, 0], max: [60, 30, 20] },
          grid: { cell_size: 5, unit: 'ft', origin: [-20, -20] },
          layers: [{ id: 'ground', min_elevation: 0, max_elevation: 20 }],
        },
        entities: [body(neri, [0, 0, 0]), body(WOLF, [30, 0, 0])],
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

/**
 * @param {import('playwright').Page} page
 * @param {string} text
 * @param {string} [refusal] a refusal the caller answers for the player
 * @returns {Promise<boolean>} whether the reply finished
 */
async function say(page, text, refusal) {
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
  assert.ok(answer.ok || (refusal && answer.error?.code === refusal), JSON.stringify(answer).slice(0, 600));
  await settled(page);
  return answer.ok;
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

/** The map's Queue/Commit button: its text, whether it is off, and why. @param {import('playwright').Page} page */
async function queueState(page) {
  return page.evaluate(() => {
    const button = document.querySelector('.ruleset-map-panel .map-commit-strip [data-panel-action-id]');
    return button
      ? {
          text: button.textContent?.trim() || '',
          disabled: /** @type {HTMLButtonElement} */ (button).disabled,
          reason: button.getAttribute('aria-description') || '',
        }
      : null;
  });
}

/** Picks a map point by its coordinate field, as a keyboard player would. @param {import('playwright').Page} page @param {number} x */
async function pickPoint(page, x) {
  await page.evaluate((x) => {
    const input = /** @type {HTMLInputElement} */ (
      document.querySelector('.ruleset-map-panel [data-coordinate-axis="0"]')
    );
    input.value = String(x);
    input.dispatchEvent(new Event('change', { bubbles: true }));
  }, x);
}

/** Waits for the Queue button to settle on or off. @param {import('playwright').Page} page @param {boolean} on */
async function queueSettles(page, on) {
  await page.waitForFunction(
    (on) => {
      const button = /** @type {HTMLButtonElement | null} */ (
        document.querySelector('.ruleset-map-panel .map-commit-strip [data-panel-action-id]')
      );
      return Boolean(button) && button.disabled === !on && (on || Boolean(button.getAttribute('aria-description')));
    },
    on,
    { timeout: 20000 },
  );
}

/** Waits for the Queue button to be off with a reason matching `pattern`. @param {import('playwright').Page} page @param {string} pattern */
async function queueSays(page, pattern) {
  await page.waitForFunction(
    (pattern) => {
      const button = /** @type {HTMLButtonElement | null} */ (
        document.querySelector('.ruleset-map-panel .map-commit-strip [data-panel-action-id]')
      );
      const strip = button?.closest('.map-commit-strip');
      // Off means off to the eye too: a dashed, unfilled button with the reason in the strip beside it.
      return (
        Boolean(button?.disabled) &&
        new RegExp(pattern).test(button?.getAttribute('aria-description') || '') &&
        new RegExp(pattern, 'm').test(/** @type {HTMLElement | null | undefined} */ (strip)?.innerText || '') &&
        getComputedStyle(/** @type {HTMLElement} */ (button)).borderTopStyle === 'dashed'
      );
    },
    pattern,
    { timeout: 20000 },
  );
}

/** Waits for Execute to finish: no step left queued, sending or awaiting a choice. @param {import('playwright').Page} page */
async function queueRuns(page) {
  await page.waitForFunction(() => document.getElementById('queue-badge')?.hidden !== false, null, {
    timeout: 120000,
  });
  // The badge can disappear before the saved steps have finished their follow-up narration.
  await page.locator('.map-end-turn:enabled').waitFor({ state: 'visible', timeout: 120000 });
}

/** Brings a panel's tab to the front, as a player would. @param {import('playwright').Page} page @param {string} title */
async function tab(page, title) {
  await page.locator('[role="tab"]', { hasText: title }).first().click();
}

/** Polls the encounter until `field` holds `value`. @param {import('playwright').Page} page @param {string} field @param {unknown} value */
async function combatUntil(page, field, value) {
  await page.waitForFunction(
    async ({ campaignId, field, value }) => {
      const response = await fetch('/api/command', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'X-Sylvia-WebUI': '1' },
        body: JSON.stringify({ id: 'poll', method: 'campaign_panels', params: { campaign_id: campaignId } }),
      });
      const combat = (await response.json()).result?.surfaces?.find((s) => s.renderer === 'encounter')?.data?.combat;
      return Boolean(combat) && combat[field] === value;
    },
    { campaignId, field, value },
    { timeout: 120000, polling: 1000 },
  );
}

test('casting from the Character panel and moving then attacking from the map, on an SRD Lite fight', async () => {
  const browser = await chromium.launch({
    headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  try {
    const context = await browser.newContext({ viewport: { width: 1920, height: 1080 } });
    const page = await context.newPage();
    /** @type {any} */ (globalThis).lastPage = page;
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

    // On a rare roll the wolf goes first, and the stand-in GM has no action for it. The player chooses
    // Stop here, and the wolf's turn ends with the next message.
    const opening = `I ready myself as the wolf steps out of the rift. ${wolfMarker} ${fightMarker()}`;
    if (!(await say(page, opening, 'provider_turn_needs_player'))) {
      const first = await combat(page);
      assert.equal(first?.current_actor || first?.active_actor, WOLF, "only the wolf's first turn may stop the reply");
      await page.locator('[data-action="leave-interrupted-turn"]').click();
      await say(page, 'I watch the wolf circle.');
    }
    await neriTurn(page);
    if (shots) {
      fs.mkdirSync(shots, { recursive: true });
      const panels = await command(page, 'campaign_panels', { campaign_id: campaignId });
      fs.writeFileSync(path.join(shots, 'panels.json'), JSON.stringify(panels.result, null, 1));
    }
    // An in-progress projection already shows the new actor. Wait for the post-turn controls.
    await page.locator('.grim-spell[data-grimoire-spell="vicious_mockery"]:not([aria-disabled="true"])')
      .waitFor({ state: 'visible', timeout: 30000 });
    await shot(page, '1-neri-turn');

    // The map acts as Neri at once, and the Character panel's cards are ready.
    const map = page.locator('.ruleset-map-panel');
    await map.waitFor({ state: 'visible' });
    assert.doesNotMatch(await map.innerText(), /Choose an acting character/);
    const card = page.locator('.grim-spell[data-grimoire-spell="vicious_mockery"]');
    await card.waitFor({ state: 'visible' });
    assert.equal(await card.getAttribute('aria-disabled'), null);
    // The map's spell cards: every prepared spell shows in full, none clipped at the panel's edge.
    const mapSpells = await map.locator('.map-spell-row [data-cast-spell]').evaluateAll((cards) =>
      cards.map((card) => {
        const row = /** @type {HTMLElement} */ (card.closest('.map-spell-row')).getBoundingClientRect();
        const box = card.getBoundingClientRect();
        const name = /** @type {HTMLElement | null} */ (card.querySelector('b'));
        return {
          name: name?.textContent || '',
          inside: box.left >= row.left - 0.5 && box.right <= row.right + 0.5 && box.bottom <= row.bottom + 0.5,
          clipped:
            Boolean(name) &&
            /** @type {HTMLElement} */ (name).scrollWidth > /** @type {HTMLElement} */ (name).clientWidth + 0.5,
        };
      }),
    );
    assert.ok(mapSpells.length >= 5, `the map shows Neri's spells: ${JSON.stringify(mapSpells)}`);
    assert.deepEqual(
      mapSpells.filter((spell) => !spell.inside || spell.clipped),
      [],
      'every map spell card is fully in view with its whole name',
    );
    const queue = map.locator('.map-commit-strip [data-panel-action-id]');
    const execute = page.locator('[data-sequence-execute]');

    // What the Play Sweep found the rules would refuse only on Execute, as Queue shows it now.
    /** @type {Record<string, unknown>} */
    const probes = {};
    await map.locator('[data-tactical-action="move-walk"]').click();
    await queueSettles(page, false);
    probes.moveWithoutDestination = await queueState(page);
    assert.equal(probes.moveWithoutDestination.reason, 'Choose a destination on the map.');
    // Neri has no Fly or Climb Speed and nothing in her ranged pair: these choices are off and say why.
    for (const [id, reason] of [
      ['move-fly', 'No Fly Speed.'],
      ['move-climb', 'No Climb Speed.'],
      ['attack-ranged-dexterity', 'No ranged weapon ready.'],
    ]) {
      const choice = map.locator(`[data-tactical-action="${id}"]`);
      assert.equal(await choice.isDisabled(), true, `${id} is off`);
      assert.equal(await choice.getAttribute('aria-description'), reason);
    }
    for (const id of ['attack-melee-strength', 'attack-melee-dexterity']) {
      const choice = map.locator(`[data-tactical-action="${id}"]`);
      if (!(await choice.count())) continue;
      await choice.click();
      await map.locator(`[data-tactical-entity="${WOLF}"]`).click();
      await page.waitForTimeout(2500);
      probes[`${id} at 30 ft`] = await queueState(page);
    }
    if (shots) fs.writeFileSync(path.join(shots, 'probes.json'), JSON.stringify(probes, null, 1));
    await shot(page, '1b-probe-last');

    // Card, enemy, Queue: no token click on Neri first.
    await card.click();
    await shot(page, '2-card-target-prompt');
    await map.locator(`[data-tactical-entity="${WOLF}"]`).click();
    await queueSettles(page, true);
    assert.match((await queueState(page)).text, /Queue|Commit/);
    await shot(page, '3-cast-ready');
    const before = await combat(page);
    assert.ok(before.action_available, 'the action is free before the cast');
    await queue.click();
    await tab(page, 'Queued actions');
    await page.waitForFunction(() => document.querySelectorAll('.action-sequence .sequence-step').length >= 1);
    await shot(page, '3b-cast-queued');
    await tab(page, 'Character');

    // A second cast can't be queued behind the first: the cards and Queue say the action is taken.
    await page.waitForFunction(() =>
      /already queued/.test(
        document
          .querySelector('.grim-spell[data-grimoire-spell="vicious_mockery"]')
          ?.getAttribute('aria-description') || '',
      ),
    );
    assert.equal(await card.getAttribute('aria-disabled'), 'true');
    assert.match(await card.getAttribute('aria-description'), /^Your action is already queued \(Cast /);
    await card.click({ force: true });
    await queueSays(page, '^Your action is already queued');
    await shot(page, '4-second-cast-off');

    // Execute resolves the cast.
    await tab(page, 'Queued actions');
    assert.equal(await page.locator('.action-sequence .sequence-step').count(), 1);
    await page.waitForFunction(() => {
      const button = /** @type {HTMLButtonElement | null} */ (document.querySelector('[data-sequence-execute]'));
      return Boolean(button) && !button.disabled;
    });
    await execute.click();
    await queueRuns(page);
    await combatUntil(page, 'action_available', false);
    await settled(page);
    await shot(page, '5-cast-resolved');

    // The spent action turns the next cast off, with the rules check's reason, on Queue and the cards.
    await tab(page, 'Character');
    await card.click({ force: true });
    await map.locator(`[data-tactical-entity="${WOLF}"]`).click();
    await queueSays(page, 'Your action is spent');
    await page.waitForFunction(() =>
      Boolean(document.querySelector('.grim-spell[data-grimoire-spell="vicious_mockery"][aria-disabled="true"]')),
    );
    assert.match(await card.getAttribute('aria-description'), /action/i);
    // The map's spell cards are off too. The map panel says why once, in the commit strip beside
    // Queue: not again over the bar, under Spells, or on each card.
    const reason = /** @type {string} */ (await queue.getAttribute('aria-description'));
    assert.ok((await map.locator('.map-spell-row [data-cast-spell]').count()) >= 5);
    const healing = map.locator('.map-spell-row [data-cast-spell="healing_word"]');
    await healing.waitFor();
    assert.notEqual(await healing.getAttribute('aria-disabled'), 'true', 'Healing Word uses the free bonus action');
    assert.equal(await map.locator('.map-spell-row [data-cast-spell="vicious_mockery"]').getAttribute('aria-disabled'), 'true');
    assert.equal(await map.locator('.map-commit-strip .map-commit-reason').count(), 1);
    assert.ok((await map.locator('.map-commit-strip').innerText()).includes(reason), 'beside Queue');
    // The map's own buttons that need the action look off and say why; Move, still paid for, doesn't.
    for (const id of ['dash', 'dodge', 'attack-melee-strength']) {
      const button = map.locator(`[data-tactical-action="${id}"]`);
      const why = (await button.getAttribute('aria-description')) || '';
      assert.match(why, /action|attack/i, `${id} says why`);
      assert.doesNotMatch(why, /prerequisites/, `${id} says why in the rules' words`);
      assert.equal(await button.evaluate((item) => getComputedStyle(item).borderTopStyle), 'dashed', `${id} looks off`);
    }
    const walk = map.locator('[data-tactical-action="move-walk"]');
    assert.equal(await walk.evaluate((item) => getComputedStyle(item).borderTopStyle), 'solid', 'Move is still lit');
    await shot(page, '6-action-spent');

    // Neri's next turn: move, then attack from the map bar. The first move stops short of the wolf.
    // Ending Neri's turn starts the wolf's in the same reply; the GM ends that one too.
    await say(page, `I step back. ${endTurnMarker} The wolf hesitates. ${endTurnMarker}`);
    await neriTurn(page);
    await map.locator('[data-tactical-action="move-walk"]').click();
    await pickPoint(page, 10);
    await queueSettles(page, true);
    await queue.click();
    await tab(page, 'Queued actions');
    await page.waitForFunction(() => document.querySelectorAll('.action-sequence .sequence-step').length >= 1);
    await map.locator('[data-tactical-action^="attack-melee"]').first().click();
    await map.locator(`[data-tactical-entity="${WOLF}"]`).click();
    await queueSettles(page, true);
    await queue.click();
    await page.waitForFunction(() => document.querySelectorAll('.action-sequence .sequence-step').length >= 2);
    await shot(page, '7-move-then-attack-queued');
    await tab(page, 'Character');
    await card.click({ force: true });
    await queueSays(page, '^Your action is already queued');
    assert.equal(await card.getAttribute('aria-disabled'), 'true');
    await shot(page, '7b-cast-off-behind-attack');
    await tab(page, 'Queued actions');

    // Execute moves Neri, then refuses the attack: the wolf is still out of reach. The queue says
    // why, and the map still has Neri acting with the wolf targeted.
    await execute.click();
    await page.waitForFunction(() => Boolean(document.querySelector('.action-sequence .sequence-dropped')), null, {
      timeout: 120000,
    });
    await settled(page);
    const issue = page.locator('.action-sequence .sequence-dropped').first();
    const refusal = (await issue.innerText()).trim();
    assert.ok(refusal.length > 20, `the refusal says why: ${refusal}`);
    assert.doesNotMatch(refusal, /Panel action selection is invalid|Panel mechanic/);
    assert.match(await map.innerText(), /Acting: Neri Vale/);
    await shot(page, '8-execute-refusal-shown');
    if (shots) fs.writeFileSync(path.join(shots, 'refusal.txt'), refusal);
    assert.equal((await combat(page)).action_available, true, 'the refused attack spent nothing');

    // The refused attack is already gone. The move stays committed and the player can try again.
    assert.equal(await page.locator('[data-sequence-remove]').count(), 0);
    assert.equal(await page.locator('[data-sequence-reconfirm]').count(), 0);
    await queueRuns(page);
    await map.locator('[data-tactical-action="move-walk"]').click();
    await pickPoint(page, 25);
    await queueSettles(page, true);
    await queue.click();
    await map.locator('[data-tactical-action^="attack-melee"]').first().click();
    await map.locator(`[data-tactical-entity="${WOLF}"]`).click();
    await queueSettles(page, true);
    await queue.click();
    await page.waitForFunction(() => {
      const button = /** @type {HTMLButtonElement | null} */ (document.querySelector('[data-sequence-execute]'));
      return Boolean(button) && !button.disabled;
    });
    await execute.click();
    await queueRuns(page);
    await combatUntil(page, 'action_available', false);
    await settled(page);
    await shot(page, '9-attack-resolved');
    // With the action spent, the attack is off in player words, never the owner's internal wording.
    await queueSays(page, 'No attacks left|action is spent');
    assert.doesNotMatch(await page.locator('body').innerText(), /Panel (mechanic|action) is/);
    assert.deepEqual(errors, []);
  } catch (error) {
    if (shots) await shot(/** @type {any} */ (globalThis).lastPage, 'zz-failure').catch(() => {});
    throw error;
  } finally {
    await browser.close();
  }
});
