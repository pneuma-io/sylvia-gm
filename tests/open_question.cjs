// A question the rules ask ("Choice required"), answered late and set aside, in the real app: real
// rendered UI, the Rust host and owner, and a stand-in model whose call markers make the GM award a
// level and propose it, which asks the player. The browser session
// crates/sylvia-compare/browser/open-question.session.json starts the campaign and names it here.
//
// The question to the player's own character: the player types a message first and the GM answers and
// saves a note, then the card still on screen takes the answer. The question about a companion, on a
// phone: set aside with the card's own button, then asked again and set aside by typing. The app is
// then closed and opened again: both entries are still told, nothing of the companion changed, and the
// same question asked once more waits while the player stops the session, reloads the page and resumes,
// and takes its answer then. A question that comes after a roll can't be set aside: the card says that the
// roll stands and takes an answer.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');

const origin = process.env.SYLVIA_TEST_WEBUI_ORIGIN;
const campaignId = process.env.SYLVIA_TEST_CAMPAIGN_ID;
const phase = process.env.SYLVIA_TEST_OPEN_QUESTION_PHASE;
const shots = process.env.SYLVIA_WEBUI_QA_OUTPUT;
const CARD = '.mechanics-choice-card';
const ENTRY = '.question-set-aside';

const party = JSON.parse(
  fs.readFileSync(path.join(__dirname, '../app-data/campaign/ready-campaigns.json'), 'utf8'),
).campaigns.find((/** @type {{id: string}} */ campaign) => campaign.id === 'rift-awakening').party;

/** The first level the campaign's own plan awards. */
const milestone = JSON.parse(
  fs.readFileSync(path.join(__dirname, '../campaign-plans/rift-awakening/plan.json'), 'utf8'),
).initial_state.mechanics.flatMap((/** @type {any} */ entry) => entry.value.advancement?.milestones || [])[0].id;

/** @param {string} tool @param {object} args */
const call = (tool, args) => `[call:${tool} ${JSON.stringify(args)}]`;

/** The GM awards the level the story has earned. @param {string} id */
const award = (id) =>
  call('award_srd_advancement', {
    character: id,
    character_state: id,
    award_id: milestone,
    xp: 0,
    evidence: 'The party drove off the wolves and reached the refuge.',
  });

/**
 * The GM proposes the character's next level, everything they have now kept and `gains` added.
 * @param {string} id @param {number} index the character's place in the ready party
 * @param {Record<string, unknown>} gains
 */
const propose = (id, index, gains) => {
  const { participant, entity_state: state } = party[index].character;
  const cls = participant.classes[0].id;
  return call('level_up_srd_character', {
    character: id,
    character_state: id,
    class_id: cls,
    hp_method: 'fixed',
    choices_summary: `${participant.name} takes the next ${cls} level.`,
    ...(gains.expertise ? { expertise: gains.expertise } : {}),
    build: [
      {
        abilities: participant.abilities,
        skill_proficiencies: participant.skill_proficiencies,
        tool_proficiencies: participant.tool_proficiencies,
        weapon_proficiencies: participant.weapon_proficiencies,
        weapon_masteries: participant.weapon_masteries ?? [],
        saving_throw_proficiencies: participant.saving_throw_proficiencies,
        armor_class: gains.armor_class,
        speed: 30,
        feature_hp_gain: 0,
        mechanical_sources: `SRD 5.2.1 ${cls} class table, level 2.`,
        spellcasting: gains.spellcasting,
        resources: gains.resources,
        prepared_spells: gains.prepared_spells ?? state.prepared_spells,
        features: gains.features,
      },
    ],
  });
};

const BARD = ['vicious_mockery', 'mage_hand', 'cure_wounds', 'dissonant_whispers', 'sleep', 'thunderwave', 'bane'];
const CLERIC = ['guidance', 'light', 'healing_word'];
const proposeToPlayer = (/** @type {string} */ id) =>
  propose(id, 0, {
    armor_class: 13,
    expertise: ['performance', 'persuasion'],
    spellcasting: [
      { source: 'bard', ability: 'charisma', spells: BARD },
      { source: 'magic_initiate_cleric', ability: 'charisma', spells: CLERIC },
    ],
    resources: [
      { id: 'bardic_inspiration', maximum: 3, source: 'bard' },
      { id: 'spell_slot_1', maximum: 3, source: 'bard' },
    ],
    prepared_spells: [...BARD, ...CLERIC],
    features: [
      { id: 'expertise', source: 'bard', choice: 'performance, persuasion' },
      { id: 'jack_of_all_trades', source: 'bard', choice: 'none' },
    ],
  });
const proposeToCompanion = (/** @type {string} */ id) =>
  propose(id, 1, {
    armor_class: 17,
    spellcasting: [],
    resources: [{ id: 'action_surge', maximum: 1, source: 'fighter' }],
    features: [
      { id: 'action_surge', source: 'fighter', choice: 'none' },
      { id: 'tactical_mind', source: 'fighter', choice: 'none' },
    ],
  });
/** The player's bard gives the companion a die, and the companion fails a check it could add it to. */
const rollsAndIsAsked = (/** @type {{player: string, companion: string}} */ { player, companion }) =>
  call('use_srd_bardic_inspiration', {
    actor: player,
    actor_state: player,
    ally_state: companion,
    ally_distance: 10,
    ally_can_see_or_hear_bard: true,
  }) +
  ' ' +
  call('d20_test', {
    actor: companion,
    actor_state: companion,
    kind: 'ability_check',
    skill: 'athletics',
    ability: 'strength',
    target_number: 40,
    circumstantial_modifier: 0,
    advantage: false,
    disadvantage: false,
  });
const savesANote = call('update_campaign_file', {
  state_change: 'changed',
  state_change_summary: 'The party has seen the lamps over the door.',
  scenes: [{ summary: 'A refuge with lamps over the door.' }],
  revised_player_facing_response: [{ kind: 'narration', text: 'Two lamps burn over the door.' }],
});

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

/** @param {import('playwright').Page} page @param {string} name */
async function shot(page, name) {
  if (!shots) return;
  fs.mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: path.join(shots, `${phase}-${name}.png`) });
}

// The reply has ended and the page has drawn what it reads afterwards.
/** @param {import('playwright').Page} page */
async function settled(page) {
  await page.waitForFunction(
    () => !(/** @type {HTMLInputElement} */ (document.getElementById('player-input')).disabled),
    null,
    { timeout: 60000 },
  );
  await page.waitForTimeout(1500);
}

/** @param {import('playwright').Page} page @param {string} text */
async function say(page, text) {
  await settled(page);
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

/** Every character's level and hit points, by name, from the panels the page shows. @param {import('playwright').Page} page */
async function levels(page) {
  const answer = await command(page, 'campaign_panels', { campaign_id: campaignId });
  /** @type {Record<string, number>} */
  const found = {};
  const visit = (/** @type {any} */ value) => {
    if (!value || typeof value !== 'object') return;
    if (typeof value.name === 'string' && Number.isInteger(value.level)) found[value.name] ??= value.level;
    Object.values(value).forEach(visit);
  };
  visit(answer.result);
  if (shots) {
    fs.mkdirSync(shots, { recursive: true });
    fs.writeFileSync(path.join(shots, `${phase}-panels.json`), JSON.stringify(answer.result, null, 1));
  }
  return found;
}

/** The one open question's card and the names it carries. @param {import('playwright').Page} page */
async function openQuestion(page) {
  const card = page.locator(CARD);
  await card.waitFor({ state: 'visible' });
  assert.equal(await card.count(), 1, 'one open question');
  await card.scrollIntoViewIfNeeded();
  const button = card.locator('[data-action="resolve-mechanics-choice"]').first();
  return {
    card,
    action: await button.getAttribute('data-action-id'),
    revision: await button.getAttribute('data-basis-revision'),
  };
}

/** Clicks one of the card's buttons; the app's answer. @param {import('playwright').Page} page @param {string} method @param {string} label */
async function press(page, method, label) {
  const { card } = await openQuestion(page);
  const done = page.waitForResponse(
    (response) =>
      new URL(response.url()).pathname === '/api/command' && response.request().postDataJSON()?.method === method,
  );
  await card.getByRole('button', { name: label, exact: true }).click();
  const answer = await (await done).json();
  await settled(page);
  // An answer can start a reply. The app is closed after the last one: closed during it, the turn would be interrupted.
  await page.locator('#stop-btn').waitFor({ state: 'hidden', timeout: 120000 });
  return answer;
}

/** The question of a stopped session: shown, its buttons held, with the way on. @param {import('playwright').Page} page */
async function waitsForResume(page) {
  const { card } = await openQuestion(page);
  await card.getByText('press Resume Session to answer it').waitFor();
  assert.equal(await card.locator('button:enabled').count(), 0);
}

/** From the home page into the campaign. @param {import('playwright').Page} page */
async function openTheCampaign(page) {
  await page.locator('#home-view').waitFor({ state: 'visible' });
  await page.locator('#connecting-overlay').waitFor({ state: 'hidden' });
  await page.locator('#home-tutorial').waitFor({ state: 'hidden' });
  await page.locator(`#home-recent [data-home-campaign-id="${campaignId}"]`).click();
  await page.locator('#home-view').waitFor({ state: 'hidden' });
  await page.locator('#player-input').waitFor({ state: 'visible' });
}

/** Opens the campaign, plays, and requires that the page threw nothing. @param {(page: import('playwright').Page, ids: {player: string, companion: string}) => Promise<void>} play */
async function inTheApp(play) {
  const browser = await chromium.launch({
    headless: true,
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined),
  });
  let page;
  try {
    const context = await browser.newContext({ viewport: { width: 1440, height: 900 } });
    page = await context.newPage();
    page.setDefaultTimeout(20000);
    /** @type {string[]} */
    const errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.goto(origin + '/app.html');
    await openTheCampaign(page);
    await settled(page);
    const panels = (await command(page, 'campaign_panels', { campaign_id: campaignId })).result;
    const player = panels?.player_control?.focused_actor_id || panels?.player_control?.actors?.[0]?.id || '';
    const members = (panels?.surfaces || []).flatMap((/** @type {any} */ surface) => surface.data?.participants || []);
    const companion =
      members.find((/** @type {any} */ member) => member.data?.name === party[1].character.participant.name)?.id || '';
    await levels(page);
    assert.ok(player && companion, `the party's ids: ${player}, ${companion}`);
    await play(page, { player, companion });
    assert.deepEqual(errors, []);
  } catch (error) {
    if (page) await shot(page, 'zz-failure').catch(() => {});
    throw error;
  } finally {
    await browser.close();
  }
}

const PLAYER = party[0].character.participant.name;
const COMPANION = party[1].character.participant.name;

test('a question is answered after typing, and set aside from the card and in words', {
  skip: phase !== 'play',
}, async () => {
  await inTheApp(async (page, ids) => {
    await say(page, `We bar the refuge's door behind us. ${award(ids.player)} ${proposeToPlayer(ids.player)}`);
    const asked = await openQuestion(page);
    await shot(page, '1-asked');

    // The player types first, and the GM's reply saves a note. The same card is still the one to answer.
    await say(page, `First I look at the door. ${savesANote}`);
    const still = await openQuestion(page);
    assert.equal(still.action, asked.action, 'the same question');
    await shot(page, '2-after-a-typed-message');
    const answered = await press(page, 'resolve_mechanics_choice', 'Apply level-up');
    assert.equal(answered.ok, true, JSON.stringify(answered).slice(0, 600));
    await page.locator(CARD).waitFor({ state: 'detached' });
    await shot(page, '3-answered');
    assert.equal((await levels(page))[PLAYER], 2);

    // On a phone, a question about a companion, set aside with the card's own button.
    await page.setViewportSize({ width: 390, height: 844 });
    await say(page, `And how is my friend? ${award(ids.companion)} ${proposeToCompanion(ids.companion)}`);
    const { card } = await openQuestion(page);
    assert.match(await card.innerText(), new RegExp(COMPANION));
    const button = card.locator('[data-action="set-mechanics-choice-aside"]');
    const box = await button.boundingBox();
    assert.ok(box && box.x >= 0 && box.x + box.width <= 390, `the button is on the screen: ${JSON.stringify(box)}`);
    assert.match(await card.innerText(), /The action that asked does not happen, and nothing is spent\./);
    await shot(page, '4-phone-asked');
    /** @type {string[]} */
    const replies = [];
    const watch = (/** @type {import('playwright').Request} */ request) => {
      if (new URL(request.url()).pathname !== '/api/command') return;
      const method = request.postDataJSON()?.method;
      if (method === 'submit_session_input') replies.push(method);
    };
    page.on('request', watch);
    const aside = await press(page, 'set_mechanics_choice_aside', 'Set aside');
    assert.equal(aside.ok, true, JSON.stringify(aside).slice(0, 600));
    await page.locator(CARD).waitFor({ state: 'detached' });
    await page.waitForTimeout(4000);
    page.off('request', watch);
    assert.deepEqual(replies, [], 'an action that did not happen starts no reply');
    assert.equal(await page.locator(ENTRY).count(), 1);
    const entry = await page.locator(ENTRY).innerText();
    assert.match(entry, /Question set aside/);
    assert.match(entry, new RegExp(COMPANION));
    assert.match(entry, /did not happen, and nothing was spent/);
    await page.locator(ENTRY).scrollIntoViewIfNeeded();
    await shot(page, '5-phone-set-aside');

    // Asked again, and set aside in words.
    await say(page, `Ask me that again. ${proposeToCompanion(ids.companion)}`);
    await openQuestion(page);
    await say(page, `OOC: skip that, not yet. ${call('set_question_aside', {})}`);
    await page.locator(CARD).waitFor({ state: 'detached' });
    assert.equal(await page.locator(ENTRY).count(), 2);
    await shot(page, '6-phone-set-aside-by-typing');
    const now = await levels(page);
    assert.equal(now[COMPANION], 1);
    await say(page, 'We rest by the fire.');
    await shot(page, '7-play-goes-on');

    // A question that comes after a roll: a check nobody can pass, by a friend who holds a die to add.
    // The roll stands, so the card asks for an answer, and asking for it in words changes nothing.
    await say(page, `I cheer my friend on. ${rollsAndIsAsked(ids)}`);
    const rolled = await openQuestion(page);
    assert.match(await rolled.card.innerText(), /The roll missed by \d+/);
    assert.match(await rolled.card.innerText(), /The dice are already rolled, so the roll stands/);
    assert.equal(await rolled.card.locator('[data-action="set-mechanics-choice-aside"]').count(), 0);
    await rolled.card.scrollIntoViewIfNeeded();
    await shot(page, '8-phone-the-roll-stands');
    await say(page, `OOC: take that roll back. ${call('set_question_aside', {})}`);
    assert.equal((await openQuestion(page)).action, rolled.action, 'the same question');
    assert.equal(await page.locator(ENTRY).count(), 2, 'nothing was set aside');
    const kept = await press(page, 'resolve_mechanics_choice', 'Keep it for later');
    assert.equal(kept.ok, true, JSON.stringify(kept).slice(0, 600));
    await page.locator(CARD).waitFor({ state: 'detached' });
    await shot(page, '9-the-roll-kept');
  });
});

test('after the app is closed and opened again', { skip: phase !== 'reopened' }, async () => {
  await inTheApp(async (page, ids) => {
    assert.equal(await page.locator(CARD).count(), 0, 'no question is open');
    // The Story opens at its latest part. The page loads the rest when its button is pressed and also when
    // the top is reached, so finding the button and pressing it are one step.
    const loaded = await page.waitForFunction(
      (entry) => {
        const older = document.querySelector('#chronology [data-chronology-key="older-history"]');
        if (!older || document.querySelectorAll(entry).length >= 2) return 'loaded';
        const button = /** @type {HTMLButtonElement | null} */ (older.querySelector('[data-load-older]'));
        if (!button) return false;
        if (/Could not/.test(button.innerText)) return 'refused';
        button.click();
        return false;
      },
      ENTRY,
      { timeout: 60000, polling: 100 },
    );
    assert.equal(await loaded.jsonValue(), 'loaded', 'the page loads its older messages');
    await settled(page);
    assert.equal(await page.locator(ENTRY).count(), 2, 'both entries are still told');
    const before = await levels(page);
    assert.deepEqual([before[PLAYER], before[COMPANION]], [2, 1]);
    await shot(page, '1-reopened');
    await say(page, `Now my friend is ready. ${proposeToCompanion(ids.companion)}`);
    const asked = await openQuestion(page);

    // The player stops with the question open. It stays on the page, held, also after a reload.
    await page.locator('#rail-settings-btn').click();
    await page.locator('#settings-tab-campaign-data').click();
    await page.locator('#stop-session-btn').click();
    await page.locator('#stop-session-btn').waitFor({ state: 'hidden' });
    await page.locator('#close-settings-btn').click();
    await waitsForResume(page);
    await shot(page, '2-stopped');
    await page.reload();
    await openTheCampaign(page);
    await waitsForResume(page);
    await page.locator('#resume-session-btn').click();
    await settled(page);
    const again = await openQuestion(page);
    assert.equal(again.action, asked.action, 'the same question');
    assert.equal(await again.card.locator('button:disabled').count(), 0);
    await shot(page, '3-resumed');
    const answered = await press(page, 'resolve_mechanics_choice', 'Apply level-up');
    assert.equal(answered.ok, true, JSON.stringify(answered).slice(0, 600));
    assert.equal((await levels(page))[COMPANION], 2);
    await shot(page, '4-answered');
  });
});
