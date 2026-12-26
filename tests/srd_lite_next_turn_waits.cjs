// The player's character falls in a fight, and each reply gives them one turn: real rendered UI, the
// Rust host and owner, SRD Lite, and a stand-in model that plays the Game Master. The page says that
// the next turn waits, and Go on lets it begin, round after round, until the character is stable or has
// died. The dice are real, so a fight that ends the other way is played again in a new campaign.
// First, an enemy the map does not show takes its turns, and no panel names it.
//
// The browser session crates/sylvia-compare/browser/srd-lite-next-turn-waits.session.json runs it.
const { after, test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { command, gameMaster, settled, useModel } = require('./scripted_game_master.cjs');

const origin = process.env.SYLVIA_TEST_WEBUI_ORIGIN;
const shots = process.env.SYLVIA_WEBUI_QA_OUTPUT;
const WOLF = 'grey-wolf';
const WAITS = 'The next turn waits for you. Say something, or let it begin.';
/** @typedef {import('./scripted_game_master.cjs').Call} Call */
const wolf = {
  creature_id: WOLF,
  name: 'Grey Wolf',
  source: 'A test wolf.',
  creature_type: 'beast',
  armor_class: 12,
  hit_points: 40,
  speed: 40,
  initiative_modifier: 5,
  size_rank: 2,
  strength_score: 14,
  dexterity_score: 15,
  constitution_score: 12,
  intelligence_score: 3,
  wisdom_score: 12,
  charisma_score: 6,
};
/** A body on the map; the player is shown one that has a label. @param {string} id @param {string | null} label @param {number[]} position */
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
    creature_type: id === WOLF ? 'beast' : 'humanoid',
    ...(label ? { player: { label, kind: 'creature' } } : {}),
  },
});
/** @type {(hero: string, name: string, wolfLabel?: string | null) => Call[]} */
const opening = (hero, name, wolfLabel = wolf.name) => [
  ['prepare_srd_creature', wolf],
  [
    'start_combat_encounter_entities',
    {
      first_actor: hero,
      second_actor: WOLF,
      first_surprised: false,
      second_surprised: false,
      tie_winner: 'second',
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
          entities: [body(hero, name, [0, 0, 0]), body(WOLF, wolfLabel, [5, 0, 0])],
          geometry: [],
          zones: [],
          terrain: [],
        },
      ],
    },
  ],
];
/** @type {(hero: string) => Call} */
const bite = (hero) => [
  'resolve_adjudicated_creature_attack',
  {
    actor_can_see_target: true,
    target_can_see_actor: true,
    target_is_charmer: false,
    fear_source_in_sight: false,
    attack_distance: 5,
    advantage: false,
    disadvantage: false,
    target: hero,
    attack_name: 'Bite',
    attack_modifier: 15,
    damage_expression: 'd8',
    damage_modifier: 5,
    damage_type: 'piercing',
    attack_mode: 'melee',
    normal_range: 5,
    long_range: 5,
  },
];

/** @type {Call} */ const endTurn = ['end_combat_turn', {}];

/** A player whose character fights a wolf alone. */
class Fallen {
  constructor(page, gm, tag, wolfLabel = wolf.name) {
    Object.assign(this, { page, gm, tag, wolfLabel, step: 0, presses: 0 });
  }

  async shot(name) {
    if (!shots) return;
    fs.mkdirSync(shots, { recursive: true });
    this.step += 1;
    await this.page.screenshot({ path: path.join(shots, `next-turn-${this.tag}-${this.step}-${name}.png`) });
  }

  async start() {
    const { page } = this;
    const template = (await command(page, 'ready_campaign_catalog')).find((row) => row.id === 'last-cart-through');
    const [{ provider_id, model_id }] = await command(page, 'model_choices');
    this.title = `The road, ${this.tag}`;
    const started = await command(page, 'start_ready_campaign', {
      operation_id: `road-${this.tag}`,
      template_id: template.id,
      expected_content_sha256: template.content_sha256,
      display_name: this.title,
      provider_id,
      model_id,
      model_guidance_override: true,
    });
    this.campaign = started.campaign_id;
    await this.open();
    const { party } = await this.state();
    const hero = party.find((member) => member.data.party_role === 'player_character');
    Object.assign(this, { hero: hero.id, name: hero.data.name });
  }

  /** The page from nothing, then the campaign from Home. */
  async open() {
    const { page } = this;
    await page.goto(`${origin}/app.html`);
    await page.locator('#connecting-overlay').waitFor({ state: 'hidden' });
    await page.locator('#home-btn').click();
    await page.locator(`[data-home-campaign-id="${this.campaign}"]`).first().click();
    await page.locator('#player-input').waitFor({ state: 'visible', timeout: 120000 });
    await settled(page);
  }

  async state() {
    const { surfaces } = await command(this.page, 'campaign_panels', { campaign_id: this.campaign });
    const of = (renderer) => surfaces.find((surface) => surface.renderer === renderer)?.data;
    return {
      combat: of('encounter')?.combat,
      entities: of('encounter')?.entities || {},
      party: of('party')?.participants || [],
    };
  }

  /** `act`, then the whole reply to it, in which the wolf's turn is `turn`. */
  async reply(turn, act) {
    let calls = null;
    // The player's own turn ends once a reply, on what they said.
    let ended = false;
    this.gm.plays(async () => {
      const { combat, entities } = await this.state();
      if (!calls) calls = combat?.encounter_active ? [] : opening(this.hero, this.name, this.wolfLabel);
      if (calls.length) return calls.shift();
      if (!combat?.encounter_active) return null;
      // The panels name nobody while a creature the player isn't shown has the turn.
      const actor = combat.current_actor || combat.active_actor;
      if (!actor || actor === WOLF) calls = [...turn];
      else if (entities[this.hero].hp > 0 && !ended) {
        ended = true;
        calls = [endTurn];
      }
      return calls.length ? calls.shift() : null;
    });
    const done = this.page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === '/api/command' &&
        response.request().postDataJSON()?.method === 'submit_session_input',
      { timeout: 120000 },
    );
    await act();
    await done;
    await settled(this.page);
  }

  async say(words, turn) {
    await this.page.locator('#player-input').fill(words);
    await this.reply(turn, () => this.page.locator('#send-btn').click());
  }

  async goOn(turn) {
    const said = await this.said();
    await this.reply(turn, () => this.page.getByRole('button', { name: 'Go on', exact: true }).click());
    assert.equal(await this.said(), said + 1, 'the story shows Go on as what the player said');
    this.presses += 1;
  }

  said() {
    return this.page.locator('#chronology').evaluate((story) => (story.textContent.match(/Go on\./g) || []).length);
  }

  /** What each Death Saving Throw in the story shows. @returns {Promise<string[]>} */
  saves() {
    return this.page
      .locator('#chronology .result-card')
      .evaluateAll((cards) => cards.map((card) => card.innerText).filter((text) => /^death saving throw/i.test(text)));
  }

  /** The page says the turn waits, in one place, with the message box free and in view. */
  async waits() {
    const card = this.page.locator('.whats-next-card');
    assert.equal(await card.count(), 1, 'the page says what the player can do');
    assert.ok((await card.innerText()).replace(/\s+/g, ' ').startsWith(WAITS));
    const box = await this.page.locator('#player-input').boundingBox();
    const { width, height } = this.page.viewportSize();
    assert.ok(box && box.y >= 0 && box.y + box.height <= height && box.x + box.width <= width, 'the box is in view');
    assert.ok(await this.page.locator('#player-input').isEnabled());
  }
}

/** Falls, then goes on round after round. How it ended: `stable`, `died`, or `up` again. */
async function falls(play) {
  await play.start();
  const strike = [bite(play.hero), endTurn];
  const hp = async () => (await play.state()).entities[play.hero].hp;
  await play.say('I stand my ground.', strike);
  for (let round = 0; round < 40 && (await hp()) > 0; round += 1) await play.say('I hold on.', strike);
  assert.equal(await hp(), 0, `${play.name} has fallen`);
  // A campaign opened again shows its latest messages only, so saves are counted from the last one seen.
  // No two of a fight read alike: each adds to its successes or its failures.
  let last = (await play.saves()).at(-1) ?? '';
  for (let round = 0; round < 30; round += 1) {
    const [end] = (await play.saves()).at(-1)?.match(/\b(stable|died)\b/i) || [];
    if (end) return end.toLowerCase();
    if ((await hp()) > 0) return 'up';
    await play.waits();
    if (play.presses === 1) {
      await play.shot('waits');
      await play.open();
      await play.waits();
      assert.equal((await play.saves()).at(-1) ?? '', last, 'opening the campaign again rolls nothing');
      const desk = play.page.viewportSize();
      await play.page.setViewportSize({ width: 390, height: 844 });
      await play.waits();
      await play.shot('phone');
      await play.page.setViewportSize(desk);
    }
    await play.goOn([endTurn]);
    const saves = await play.saves();
    const made = saves.length - 1 - saves.lastIndexOf(last);
    assert.ok(made <= 1, `one reply made ${made} Death Saving Throws`);
    last = saves.at(-1) ?? '';
  }
  return assert.fail('the fight never came to an end');
}

/** The page with a stand-in Game Master, past the first welcome. */
async function sitDown() {
  const browser = await chromium.launch();
  const gm = await gameMaster();
  const page = await browser.newPage({ viewport: { width: 1366, height: 768 } });
  page.setDefaultTimeout(30000);
  /** @type {string[]} */ const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.goto(`${origin}/app.html`);
  await page.locator('#connecting-overlay').waitFor({ state: 'hidden' });
  await useModel(page, gm);
  await page.reload();
  await page.locator('#connecting-overlay').waitFor({ state: 'hidden' });
  await page.getByRole('button', { name: 'Explore on my own' }).click();
  return { browser, page, gm, errors };
}

/** The one page both plays use. @type {ReturnType<typeof sitDown> | undefined} */
let seated;
const table = () => (seated ??= sitDown());
after(async () => {
  const { browser, gm } = (await seated) || {};
  await browser?.close();
  gm?.close();
});

test('an enemy the player is not shown is named nowhere, on its turn or off it', { timeout: 600000 }, async () => {
  const { page, gm, errors } = await table();
  const play = new Fallen(page, gm, 'unseen', null);
  await play.start();
  // Everything the page shows of whose turn it is, as it changes: the map, the order, the activity line.
  await page.evaluate(() => {
    /** @type {string[]} */ const said = [];
    Object.assign(window, { said });
    setInterval(() => {
      for (const part of ['.map-turn-label', '.ladder', '[data-activity-status]']) {
        const text = document.querySelector(part)?.textContent?.replace(/\s+/g, ' ').trim();
        if (text && !said.includes(`${part} ${text}`)) said.push(`${part} ${text}`);
      }
    }, 20);
  });
  await play.say('I walk down the road.', [endTurn]);
  await play.say('I look around.', [endTurn]);
  const { surfaces } = await command(page, 'campaign_panels', { campaign_id: play.campaign });
  const encounter = surfaces.find((surface) => surface.renderer === 'encounter');
  assert.equal(encounter.data.combat.encounter_active, true, 'the fight is on');
  const sent = JSON.stringify(surfaces);
  assert.ok(!sent.includes(WOLF) && !sent.includes(wolf.name), 'no panel is sent the wolf');
  const said = await page.evaluate(() => /** @type {any} */ (window).said);
  assert.deepEqual(
    said.filter((/** @type {string} */ text) => /wolf/i.test(text)),
    [],
    'nothing names it',
  );
  assert.ok(
    said.some((/** @type {string} */ text) => /^\.map-turn-label Round \d+$/.test(text)),
    'its turn is the round',
  );
  assert.ok(
    said.some((/** @type {string} */ text) => text.includes(`${play.name}’s turn`)),
    'the player reads their own',
  );
  await play.shot('unseen');
  assert.deepEqual(errors, []);
});

test('a fallen character: Go on, round after round, to stable and to death', { timeout: 1500000 }, async () => {
  const { page, gm, errors } = await table();
  const wanted = new Set(['stable', 'died']);
  for (let tries = 1; wanted.size; tries += 1) {
    assert.ok(tries <= 14, `no fight in 14 ended ${[...wanted].join(' or ')}`);
    const play = new Fallen(page, gm, tries);
    try {
      const end = await falls(play);
      await play.shot(end);
      if (play.presses >= 2) wanted.delete(end);
    } catch (error) {
      await play.shot('failed').catch(() => {});
      throw error;
    }
  }
  assert.deepEqual(errors, []);
});
