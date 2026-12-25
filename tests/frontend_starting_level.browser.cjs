// The level-up card before a ready campaign's opening, played through the shipped frontend with a
// scripted owner standing in for the desktop host (tests/stop_resume/). A Plan that starts the
// party above its level offers the card in the empty story; the opening waits until the card's
// "Start the adventure" sends the picks with it. Browser journeys only: not the owner's own check
// of the picks, nor a real model's opening.
//
// SYLVIA_STARTING_LEVEL_SHOTS names a folder for review screenshots; the checks never depend on it.
'use strict';

const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { ScriptedOwner } = require('./stop_resume/scripted-owner.cjs');
const { launchBrowser, hostContext, openSylvia, controls } = require('./stop_resume/journey-page.cjs');

const SHOTS = process.env.SYLVIA_STARTING_LEVEL_SHOTS || null;
async function shot(page, name, locator = null) {
  if (!SHOTS) return;
  await page.evaluate(() =>
    document
      .getAnimations()
      .filter(
        (animation) => animation.playState === 'running' && animation.effect?.getComputedTiming().endTime !== Infinity,
      )
      .forEach((animation) => animation.finish()),
  );
  const file = path.join(SHOTS, `${name}.png`);
  if (locator) await locator.screenshot({ path: file, animations: 'disabled' });
  else await page.screenshot({ path: file });
}

// The shipped prepared catalog, as the owner projects it.
const CATALOG = JSON.parse(
  fs.readFileSync(
    path.resolve(__dirname, '../crates/sylvia-app/tests/vectors/ready_campaigns/catalog_vectors.json'),
    'utf8',
  ),
).cases.find((item) => item.name === 'shipped').outcome.ok;

// SRD Lite's card wording (srd_advancement_card_labels), with the setup card's own words.
const LABELS = {
  award_title: 'Advancement earned',
  class: 'Class',
  multiclass: 'Multiclass',
  locked_one: "1 class {name} can't take yet",
  locked_many: "{count} classes {name} can't take yet",
  hit_points: 'Hit Points',
  hit_points_request: 'Hit points',
  fixed: 'Fixed',
  roll: 'Roll',
  roll_note: 'When the level is applied',
  bonus: 'Con',
  fixed_request: 'the fixed {fixed} plus Constitution modifier',
  roll_request: 'roll 1d{die} plus Constitution modifier',
  spells: '{source} spells',
  cantrips: 'New cantrips',
  new_spells: 'New spells, up to level {max_level}',
  swap_spell: 'Optional: swap a spell',
  keep_all: 'Keep all',
  choose: 'Choose',
  new_spells_request: 'new spells',
  replace_request: 'replace {from} with {to}',
  starting_level_kicker: 'Starts at level {level}',
  starting_level_prompt: 'Choose the starting level on the card, then start the adventure.',
  starting_level_status:
    '{name} starts this adventure at level {level}. Choose what they gain, then start the adventure.',
};

// The rules' offer for the party's bard at the Plan's starting level.
const OFFER = {
  character: 'neri',
  name: 'Neri Vale',
  level: 1,
  next_level: 2,
  blocked: '',
  campaign_revision: 3,
  constitution_modifier: 1,
  labels: LABELS,
  abilities: { strength: 8, dexterity: 14, constitution: 13, intelligence: 11, wisdom: 12, charisma: 17 },
  classes: [
    {
      id: 'bard',
      name: 'Bard',
      class_level: 2,
      multiclass: false,
      eligible: true,
      reason: '',
      hit_die: 8,
      hp_fixed: 5,
      features: ['Expertise', 'Jack of All Trades'],
      ability_budget: 0,
      feat_slot: '',
      feats: [],
      subclasses: [],
      fighting_style: null,
      choices: [
        {
          id: 'expertise',
          label: 'Expertise',
          kind: 'expertise',
          choose: 2,
          options: [
            { id: 'performance', name: 'Performance' },
            { id: 'persuasion', name: 'Persuasion' },
            { id: 'insight', name: 'Insight' },
          ],
        },
      ],
      spells: [
        {
          source: 'bard',
          name: 'Bard',
          choice: '',
          book: false,
          cantrips: 0,
          spells: 1,
          cantrip_swaps: 0,
          spell_swaps: 0,
          spellbook: 0,
          savant: 0,
          max_level: 1,
          known: ['vicious_mockery', 'sleep'],
          known_names: [{ id: 'sleep', name: 'Sleep' }],
          cantrip_options: [],
          prepare_options: [],
          spell_options: [
            { id: 'healing_word', name: 'Healing Word' },
            { id: 'bane', name: 'Bane' },
            { id: 'thunderwave', name: 'Thunderwave' },
          ],
        },
      ],
    },
  ],
};

const OPENING = 'Rain beads on the ferry rail as the far bank comes out of the fog.';

// The scripted owner, with a ready campaign whose Plan starts the party at level 2.
class StartingLevelOwner extends ScriptedOwner {
  constructor({ refusal = null, second = false, failedStarts = 0, size = null, models = null } = {}) {
    super(['Greyhook']);
    this.offerOpen = false;
    this.refusal = refusal;
    // A second player character, Wren, who also has a level to choose.
    this.second = second;
    // Starts that fail before anything is saved, as a lost connection does.
    this.failedStarts = failedStarts;
    // The opening's size beside the model's window, as the owner measures it.
    this.size = size;
    // The configured models' names, when the player can choose between them; the chat has the first.
    this.models = models;
    this.model = models?.[0];
  }

  // The start event and the opening narration, as the owner saves them.
  saveOpening(c, levelUpChoice = null) {
    c.messages.push({
      kind: 'evidence',
      message_id: 'campaign-start',
      content: {
        kind: 'campaign_start',
        ...(levelUpChoice
          ? {
              level_up_choice: levelUpChoice,
              starting_level_text: 'Level-up choices for Neri Vale, character level 2:\n- Class: Bard 2',
            }
          : {}),
      },
    });
    const sequence = c.canonical.length + 1;
    const safe = { response_blocks: [{ kind: 'narration', text: OPENING }], text: OPENING };
    c.canonical.push({
      sequence,
      event_type: 'talk',
      turn_id: c.turn_id,
      action_id: null,
      safe_payload: safe,
      visibility: 'player_safe',
      attempt_id: 'attempt-open-ashfall',
      attempt_ordinal: 0,
    });
    c.messages.push({
      kind: 'canonical_reference',
      message_id: `canonical-${sequence}`,
      canonical_sequence: sequence,
      content: { event_type: 'talk', safe_payload: safe, visibility: 'player_safe' },
    });
  }

  async invoke(command, args = {}) {
    const own = {
      ready_campaign_catalog: () => CATALOG,
      opening_size: () => this.size,
      start_ready_campaign: () => {
        const id = 'ashfall';
        this.campaigns.push({
          name: 'Ashfall Ferry',
          campaign_id: `campaign-${id}`,
          session_id: `session-dm-${id}`,
          turn_id: `turn-dm-${id}`,
          revision: 3,
          ordinal: ++this.ordinal,
          messages: [],
          canonical: [],
          interruption: null,
          attempt: null,
          retries: new Map(),
          failed: new Set(),
        });
        this.offerOpen = true;
        this.started = true;
        return {
          local_ready: true,
          campaign_id: `campaign-${id}`,
          dm_session_id: `session-dm-${id}`,
          dm_turn_id: `turn-dm-${id}`,
          dm_attempt_id: `attempt-open-${id}`,
        };
      },
      start_dm_session: ({ campaignId, turnId, levelUpChoice }) => {
        const c = this.campaigns.find((entry) => entry.campaign_id === campaignId);
        // The owner opens the adventure only on the campaign's open turn.
        if (turnId !== c.turn_id) throw new Error('command_rejected: Campaign start session authority does not match');
        if (this.failedStarts > 0) {
          this.failedStarts -= 1;
          throw new Error('provider_unavailable: The connection to the model was lost.');
        }
        const refused = levelUpChoice && this.refusal;
        const accepted = levelUpChoice && !refused;
        this.saveOpening(c, accepted ? levelUpChoice : null);
        // The opening applies the accepted picks; a refused card stays open for play.
        if (accepted) this.offerOpen = false;
        return {
          canonical: [c.canonical.at(-1)],
          receipts: [],
          ...(refused ? { level_up_choice_refused: this.refusal } : {}),
        };
      },
    };
    if (this.models) {
      own.model_choices = () =>
        this.models.map((name) => ({
          provider_id: 'test.transport',
          provider_name: 'Test Transport',
          model_id: name,
          model_name: name,
          context_window: 8192,
          capability_registry_version: 'sylvia.capability.registry.v1',
          capability_tier_id: null,
          capability_evidence_sha256: null,
        }));
      own.switch_session_model = ({ modelId }) => {
        this.model = modelId;
        return { status: 'switched' };
      };
    }
    if (own[command]) {
      this.calls.push({ command, args });
      return structuredClone(own[command](args));
    }
    const result = await super.invoke(command, args);
    if (this.models && command === 'session_history_page') result.session.model_id = this.model;
    if (command === 'session_history_page' && args.sessionId === 'session-dm-ashfall') {
      const wren = { ...structuredClone(OFFER), character: 'wren', name: 'Wren' };
      result.level_up_offers = [
        ...(this.offerOpen ? [structuredClone(OFFER)] : []),
        ...(this.second && this.started ? [wren] : []),
      ];
    }
    return result;
  }
}

async function journey(owner, viewport, run) {
  const browser = await launchBrowser();
  try {
    const context = await hostContext(browser, owner, { viewport });
    const { page, errors } = await openSylvia(context);
    await run(page, controls(page));
    assert.deepEqual(errors, [], 'no page errors');
    assert.deepEqual(owner.unsupported, [], 'the frontend used only commands the scripted owner implements');
  } finally {
    await browser.close();
  }
}

// Start the shipped catalogue's first adventure from Home, as a player does.
async function startReadyCampaign(page) {
  await page.locator('#home-ready-campaign-btn').click();
  await page.waitForFunction(() => document.getElementById('ready-campaign-choice').options.length > 0);
  await page.locator('#ready-campaign-start').click();
  await page.locator('#chat-start-confirm').click();
}

const card = (page) => page.locator('[data-level-up-card="neri"]');
const starts = (owner) => owner.calls.filter((call) => call.command === 'start_dm_session');
const ashfall = (owner) => owner.campaigns.find((c) => c.campaign_id === 'campaign-ashfall');
const savedStart = (page) => page.evaluate(() => localStorage.getItem('sylvia.pendingCampaignStarts.v1'));

// The setup card's picks, all made.
async function pickAll(setup) {
  await setup.getByRole('button', { name: 'Performance' }).click();
  await setup.getByRole('button', { name: 'Persuasion' }).click();
  await setup.getByRole('button', { name: 'Healing Word' }).click();
  await setup.getByRole('button', { name: /^Fixed/ }).click();
}

// Leave the campaign and open it again, so its story draws from the saved history.
async function reopen(page, ui) {
  await ui.home.click();
  await ui.campaign('Ashfall Ferry').click();
}

test(
  'the setup card waits for the picks, survives leaving, and starts the opening with them',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const owner = new StartingLevelOwner();
    await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
      await startReadyCampaign(page);
      const setup = card(page);
      await setup.waitFor();
      assert.match(await setup.locator('.level-up-kicker').textContent(), /Starts at level 2/);
      const start = setup.getByRole('button', { name: 'Start the adventure' });
      assert.equal(await start.isDisabled(), true, 'the start waits for each needed pick');
      assert.equal(starts(owner).length, 0, 'nothing is sent before the card');
      assert.equal(await ui.composer.isDisabled(), true, 'the message box is closed while the card waits');
      assert.equal(
        await page.locator('#player-input').getAttribute('placeholder'),
        'Choose the starting level on the card, then start the adventure.',
      );
      await shot(page, 'setup-card-1920');

      await setup.getByRole('button', { name: 'Performance' }).click();
      await setup.getByRole('button', { name: 'Persuasion' }).click();
      await setup.getByRole('button', { name: 'Healing Word' }).click();
      await setup.getByRole('button', { name: /^Fixed/ }).click();
      assert.equal(await start.isEnabled(), true);

      // Leaving and coming back finds the card again, with the picks, and still nothing sent.
      await ui.home.click();
      await ui.campaign('Ashfall Ferry').click();
      await card(page).waitFor();
      assert.equal(await card(page).getByRole('button', { name: 'Performance' }).getAttribute('aria-pressed'), 'true');
      assert.equal(await card(page).getByRole('button', { name: 'Healing Word' }).getAttribute('aria-pressed'), 'true');
      assert.equal(starts(owner).length, 0);
      await shot(page, 'setup-card-ready-1920');

      await card(page).getByRole('button', { name: 'Start the adventure' }).click();
      await ui.story.getByText(OPENING).waitFor();
      const [{ args }] = starts(owner);
      assert.deepEqual(args.levelUpChoice, {
        character: 'neri',
        level: 2,
        class_id: 'bard',
        hp_method: 'fixed',
        choices: { expertise: ['performance', 'persuasion'] },
        spells: [{ source: 'bard', spells: ['healing_word'] }],
      });
      // The picks went as data with the start, never as the player's words.
      assert.equal(owner.calls.filter((call) => call.command === 'submit_session_input').length, 0);
      assert.doesNotMatch(await ui.story.innerText(), /Level-up choices/);
      await card(page).waitFor({ state: 'detached' });
      await shot(page, 'setup-opened-1920');
    });
  },
);

test(
  'a refused card starts the opening without the picks, says why once, and stays for play',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const owner = new StartingLevelOwner({ refusal: 'This level-up card is out of date' });
    await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
      await startReadyCampaign(page);
      const setup = card(page);
      await setup.waitFor();
      await setup.getByRole('button', { name: 'Performance' }).click();
      await setup.getByRole('button', { name: 'Persuasion' }).click();
      await setup.getByRole('button', { name: 'Healing Word' }).click();
      await setup.getByRole('button', { name: /^Fixed/ }).click();
      await setup.getByRole('button', { name: 'Start the adventure' }).click();
      await ui.story.getByText(OPENING).waitFor();
      const reason = 'This level-up card is out of date. Choose again on the level-up card in the story.';
      await page.getByText(reason).waitFor();
      assert.equal(await page.getByText(reason).count(), 1, 'the reason shows once');
      assert.equal(starts(owner).length, 1, 'the opening ran once');
      // The card stays in the story for play, where its picks go to the Game Master as usual.
      await card(page).getByRole('button', { name: 'Send to Sylvia' }).waitFor();
      assert.equal(await card(page).getByRole('button', { name: 'Send to Sylvia' }).isEnabled(), true);
      assert.doesNotMatch(await ui.story.innerText(), /Level-up choices/);
      await shot(page, 'setup-refused-1920');
    });
  },
);

test(
  'with two characters to level, the setup shows the first card and the other waits for play',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const owner = new StartingLevelOwner({ second: true });
    await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
      await startReadyCampaign(page);
      const setup = card(page);
      await setup.waitFor();
      const wren = page.locator('[data-level-up-card="wren"]');
      assert.equal(await wren.count(), 0, 'one card starts the adventure');
      await setup.getByRole('button', { name: 'Performance' }).click();
      await setup.getByRole('button', { name: 'Persuasion' }).click();
      await setup.getByRole('button', { name: 'Healing Word' }).click();
      await setup.getByRole('button', { name: /^Fixed/ }).click();
      await setup.getByRole('button', { name: 'Start the adventure' }).click();
      await ui.story.getByText(OPENING).waitFor();
      assert.equal(starts(owner)[0].args.levelUpChoice.character, 'neri');
      // Wren's level is still open, now as an ordinary card in play.
      await wren.getByRole('button', { name: 'Send to Sylvia' }).waitFor();
      await card(page).waitFor({ state: 'detached' });
    });
  },
);

test('the setup card fits a narrow window in one column', { timeout: TEST_TIMEOUT_MS }, async () => {
  const owner = new StartingLevelOwner();
  await journey(owner, { width: 540, height: 960 }, async (page) => {
    await startReadyCampaign(page);
    await page.locator('#view-switch').getByRole('button', { name: 'Story' }).click();
    const setup = card(page);
    await setup.waitFor();
    const lefts = await setup
      .locator('.lu-option')
      .evaluateAll((items) => items.slice(0, 2).map((item) => Math.round(item.getBoundingClientRect().left)));
    assert.equal(lefts[0], lefts[1], 'the options stack in one column');
    const sideways = await page.evaluate(() => document.documentElement.scrollWidth > innerWidth);
    assert.equal(sideways, false, 'no sideways scrolling');
    await shot(page, 'setup-card-540', setup);
  });
});

test(
  'a waiting start whose chat has already opened is dropped, and the chat plays on',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const owner = new StartingLevelOwner();
    await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
      await startReadyCampaign(page);
      await card(page).waitFor();
      assert.notEqual(await savedStart(page), null, 'the start waits for the card');
      // The opening was saved while this window waited, as another window's start saves it.
      owner.saveOpening(ashfall(owner));
      await reopen(page, ui);
      await ui.story.getByText(OPENING).waitFor();
      await card(page).getByRole('button', { name: 'Send to Sylvia' }).waitFor();
      assert.equal(await savedStart(page), null, 'the record is dropped');
      assert.equal(await ui.composer.isDisabled(), false, 'the message box is open for play');
      assert.equal(starts(owner).length, 0, 'the opening is not run again');
    });
  },
);

test(
  'a waiting start whose level-up offer has gone runs the opening without choices',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const owner = new StartingLevelOwner();
    await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
      await startReadyCampaign(page);
      await card(page).waitFor();
      // The rules stop offering the level, as when the party's level was settled elsewhere.
      owner.offerOpen = false;
      await reopen(page, ui);
      await ui.story.getByText(OPENING).waitFor();
      assert.equal(starts(owner).length, 1, 'the opening ran once');
      assert.equal(starts(owner)[0].args.levelUpChoice ?? null, null, 'with no choices');
      assert.equal(await savedStart(page), null);
      assert.equal(await card(page).count(), 0);
    });
  },
);

test(
  'a waiting start opens on the open turn after Stop Session and Resume replace it',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const owner = new StartingLevelOwner();
    await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
      await startReadyCampaign(page);
      const setup = card(page);
      await setup.waitFor();
      await pickAll(setup);
      // Stop Session and Resume open a new turn while the card waits.
      ashfall(owner).turn_id = 'turn-dm-ashfall-resumed';
      await setup.getByRole('button', { name: 'Start the adventure' }).click();
      await ui.story.getByText(OPENING).waitFor();
      const [{ args }] = starts(owner);
      assert.equal(args.turnId, 'turn-dm-ashfall-resumed', 'the start went on the open turn');
      assert.equal(args.levelUpChoice.character, 'neri', 'with the picks');
      await card(page).waitFor({ state: 'detached' });
    });
  },
);

test('a start that fails with the picks waits on the card again', { timeout: TEST_TIMEOUT_MS }, async () => {
  const owner = new StartingLevelOwner({ failedStarts: 1 });
  await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
    await startReadyCampaign(page);
    const setup = card(page);
    await setup.waitFor();
    await pickAll(setup);
    await setup.getByRole('button', { name: 'Start the adventure' }).click();
    await page.getByText(/Opening narration was interrupted/).waitFor();
    // The card still starts the adventure, with the picks kept, and the message box waits for it.
    const again = card(page).getByRole('button', { name: 'Start the adventure' });
    await again.waitFor();
    assert.equal(await again.isEnabled(), true);
    assert.notEqual(await savedStart(page), null);
    assert.equal(await ui.composer.isDisabled(), true);
    await again.click();
    await ui.story.getByText(OPENING).waitFor();
    assert.equal(starts(owner).length, 2, 'the second press opened the adventure');
    assert.equal(starts(owner)[1].args.levelUpChoice.character, 'neri');
    assert.equal(await savedStart(page), null);
  });
});

test(
  'the picks go with the opening when a model that fits is chosen on the card',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const small = { window: 8192, needed: 31730, too_large: true, sentence: 'Too small to start this campaign.' };
    const owner = new StartingLevelOwner({ size: small, models: ['Small Model', 'Large Model'] });
    await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
      await startReadyCampaign(page);
      const setup = card(page);
      await setup.waitFor();
      await pickAll(setup);
      await setup.getByRole('button', { name: 'Start the adventure' }).click();
      const waiting = page.locator('[data-small-window-card]');
      await waiting.getByText(small.sentence).waitFor();
      owner.size = { ...small, window: 200000, too_large: false };
      await waiting.getByRole('button', { name: 'Choose another model' }).click();
      await page.locator('#chat-model-results').getByText('Large Model', { exact: true }).click();
      await ui.story.getByText(OPENING).waitFor();
      assert.equal(starts(owner).length, 1, 'the opening ran once');
      assert.equal(starts(owner)[0].args.levelUpChoice.character, 'neri', 'with the picks');
      assert.deepEqual(starts(owner)[0].args.levelUpChoice.choices, { expertise: ['performance', 'persuasion'] });
      assert.equal(await card(page).count(), 0, 'the level is not asked for again');
      assert.equal(await waiting.count(), 0);
      assert.equal(await savedStart(page), null);
    });
  },
);

test(
  'the picks go with the opening when a model too small for it is started anyway',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const sentence =
      "This model's context window holds 8,192 tokens, and Sylvia needs about 32,000 to start this campaign.";
    const owner = new StartingLevelOwner({
      size: { window: 8192, needed: 31730, too_large: true, sentence },
    });
    await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
      await startReadyCampaign(page);
      const setup = card(page);
      await setup.waitFor();
      await pickAll(setup);
      await setup.getByRole('button', { name: 'Start the adventure' }).click();
      // The level is chosen first; then the card for the window takes its place.
      const small = page.locator('[data-small-window-card]');
      await small.getByText(sentence).waitFor();
      assert.equal(await card(page).count(), 0, 'one card at a time');
      assert.equal(starts(owner).length, 0, 'nothing is sent yet');
      await reopen(page, ui);
      await small.getByRole('button', { name: 'Start anyway' }).click();
      await ui.story.getByText(OPENING).waitFor();
      assert.equal(starts(owner)[0].args.levelUpChoice.character, 'neri', 'the picks were kept');
      assert.deepEqual(starts(owner)[0].args.levelUpChoice.choices, { expertise: ['performance', 'persuasion'] });
      assert.equal(await savedStart(page), null);
    });
  },
);
