// The level-up card before a ready campaign's opening, played through the shipped frontend with a
// scripted owner standing in for the desktop host (tests/stop_resume/). A Plan that starts the
// party above its level offers the cards in the empty story. A card's button takes the level at once,
// and the opening runs when nobody in the party has a starting level left. Browser journeys only: not the owner's own check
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
const { cardFor, recommendedFor } = require('./level_up_rules.cjs');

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

const ONE_LEFT = 'still has a starting level to take on the card in the story. The adventure starts after that.';
const WREN_LEFT = 'Wren still has starting levels to take on the card in the story. The adventure starts after that.';
const MISTAKE = "These rules have a mistake, so this level can't be taken.";
const OPENING = 'Rain beads on the ferry rail as the far bank comes out of the fog.';

// The scripted owner, with a ready campaign whose Plan starts the party above its level.
class StartingLevelOwner extends ScriptedOwner {
  constructor({
    refusal = null,
    levels = { neri: [2] },
    companions = [],
    closed = [],
    failedStarts = 0,
    size = null,
    models = null,
  } = {}) {
    super(['Greyhook']);
    // Why the action refuses the next press, once.
    this.refusal = refusal;
    // The starting levels each character still has to take, in order.
    this.levels = structuredClone(levels);
    // The characters in `levels` the player doesn't play.
    this.companions = companions;
    // The characters whose level a mistake in the rules closes, so no start waits for it.
    this.closed = closed;
    // Starts that fail before anything is saved, as a lost connection does.
    this.failedStarts = failedStarts;
    // The opening's size beside the model's window, as the owner measures it.
    this.size = size;
    // The configured models' names, when the player can choose between them; the chat has the first.
    this.models = models;
    this.model = models?.[0];
  }

  // The card of a character's next starting level, with the answers so far.
  offer(character, picks = {}) {
    const [next] = this.levels[character] || [];
    if (!next || !this.started) return null;
    const closed = this.closed.includes(character);
    return cardFor(picks, {
      holds_start: !closed,
      ...(closed ? { ready: false, choices: [], reason: MISTAKE } : {}),
      character,
      name: { neri: 'Neri Vale', wren: 'Wren' }[character],
      played: !this.companions.includes(character),
      level: next - 1,
      next_level: next,
      earned_level: this.levels[character].at(-1),
      campaign_revision: this.campaigns.find((c) => c.campaign_id === 'campaign-ashfall').revision,
    });
  }

  // Every starting level a character still has to take, with the choices the rules recommend.
  recommended(character) {
    const { name, next_level, campaign_revision } = this.offer(character);
    if (this.closed.includes(character)) {
      const left = { next_level, picks: {}, choices: [], yours: [], refused: null };
      return recommendedFor([], { character, name, campaign_revision, left });
    }
    return recommendedFor(this.levels[character], { character, name, campaign_revision });
  }

  // The level's story entry, as the owner saves a player's own action.
  saveLevel(c, character, level) {
    for (const event_type of ['tool_call', 'tool_result']) {
      const sequence = c.canonical.length + 1;
      const safe = {
        tool_name: 'level_up_character',
        ...(event_type === 'tool_result'
          ? {
              status: 'committed',
              result: {
                status: 'committed',
                result_card: {
                  version: 1,
                  title: `Level ${level} reached`,
                  summary: [{ label: 'Character', value: character, emphasis: false }],
                  details: [],
                  actions: [],
                },
              },
            }
          : {}),
      };
      c.canonical.push({
        sequence,
        event_type,
        turn_id: c.turn_id,
        action_id: `level-${level}`,
        safe_payload: safe,
        visibility: 'player_safe',
        attempt_id: null,
        attempt_ordinal: 0,
      });
      c.messages.push({
        kind: 'canonical_reference',
        message_id: `canonical-${sequence}`,
        canonical_sequence: sequence,
        content: { event_type, safe_payload: safe, visibility: 'player_safe' },
      });
    }
  }

  // The start event and the opening narration, as the owner saves them.
  saveOpening(c) {
    c.messages.push({
      kind: 'evidence',
      message_id: 'campaign-start',
      content: { kind: 'campaign_start' },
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
        this.started = true;
        return {
          local_ready: true,
          campaign_id: `campaign-${id}`,
          dm_session_id: `session-dm-${id}`,
          dm_turn_id: `turn-dm-${id}`,
          dm_attempt_id: `attempt-open-${id}`,
        };
      },
      start_dm_session: ({ campaignId, turnId }) => {
        const c = this.campaigns.find((entry) => entry.campaign_id === campaignId);
        // The owner opens the adventure only on the campaign's open turn.
        if (turnId !== c.turn_id) throw new Error('command_rejected: Campaign start session authority does not match');
        if (this.failedStarts > 0) {
          this.failedStarts -= 1;
          throw new Error('provider_unavailable: The connection to the model was lost.');
        }
        this.saveOpening(c);
        return { canonical: [c.canonical.at(-1)], receipts: [] };
      },
      character_offer: ({ character, picks, recommended }) =>
        recommended ? this.recommended(character) : this.offer(character, picks),
      preview_player_action: ({ expectedRevision }) => {
        if (expectedRevision !== ashfall(this).revision) throw new Error('stale_revision: The campaign has changed.');
        return { confirmation_required: false, confirmation: 'token', preview: null };
      },
      execute_player_action: ({ selection }) => {
        if (this.refusal) {
          const refusal = this.refusal;
          this.refusal = null;
          throw new Error(`command_rejected: ${refusal}`);
        }
        const c = ashfall(this);
        this.saveLevel(c, selection.character, this.levels[selection.character].shift());
        c.revision += 1;
        return { status: 'committed' };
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
      result.level_up_offers = Object.keys(this.levels)
        .map((character) => this.offer(character))
        .filter(Boolean);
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

const card = (page, character = 'neri') => page.locator(`[data-level-up-card="${character}"]`);
const take = (locator) => locator.getByRole('button', { name: /^Level up to \d+$/ });
const presses = (owner) => owner.calls.filter((call) => call.command === 'execute_player_action');
const starts = (owner) => owner.calls.filter((call) => call.command === 'start_dm_session');
const ashfall = (owner) => owner.campaigns.find((c) => c.campaign_id === 'campaign-ashfall');
const savedStart = (page) => page.evaluate(() => localStorage.getItem('sylvia.pendingCampaignStarts.v1'));

// The setup card's picks, all made.
async function pickAll(setup) {
  await setup.getByRole('button', { name: 'Performance' }).click();
  await setup.getByRole('button', { name: 'Persuasion' }).click();
  await setup.getByRole('button', { name: 'Healing Word' }).click();
  await setup.getByText('What this level gives').waitFor();
}

// Leave the campaign and open it again, so its story draws from the saved history.
async function reopen(page, ui) {
  await ui.home.click();
  await ui.campaign('Ashfall Ferry').click();
}

test(
  'the setup card waits for the picks, survives leaving, and the adventure starts once the level is taken',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const owner = new StartingLevelOwner();
    await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
      await startReadyCampaign(page);
      const setup = card(page);
      await setup.waitFor();
      assert.match(await setup.locator('.level-up-kicker').textContent(), /Starting level 2/);
      assert.equal(await take(setup).isDisabled(), true, 'the level waits for each needed pick');
      assert.equal(starts(owner).length, 0, 'the opening waits for the card');
      assert.equal(await ui.composer.isDisabled(), true, 'the message box is closed while the card waits');
      assert.equal(await page.locator('#player-input').getAttribute('placeholder'), `Neri Vale ${ONE_LEFT}`);
      await shot(page, 'setup-card-1920');
      await pickAll(setup);
      assert.equal(await take(setup).isEnabled(), true);

      // Leaving and coming back finds the card again, with the picks, and still nothing started.
      await reopen(page, ui);
      await card(page).waitFor();
      assert.equal(await card(page).getByRole('button', { name: 'Performance' }).getAttribute('aria-pressed'), 'true');
      assert.equal(await card(page).getByRole('button', { name: 'Healing Word' }).getAttribute('aria-pressed'), 'true');
      assert.equal(starts(owner).length, 0);
      await shot(page, 'setup-card-ready-1920');

      await take(card(page)).click();
      await ui.story.getByText(OPENING).waitFor();
      const [{ args }] = presses(owner);
      assert.deepEqual(args.source, { kind: 'level_up' });
      assert.deepEqual(args.selection, {
        character: 'neri',
        picks: {
          class: 'bard',
          hit_points: 'fixed',
          choice: { expertise: ['performance', 'persuasion'] },
          spell_learning: { bard_spells: ['healing_word'] },
        },
      });
      // The level is in the story, before the opening, and nothing was said to the Game Master.
      const story = await ui.story.textContent();
      assert(story.indexOf('Level 2 reached') >= 0 && story.indexOf('Level 2 reached') < story.indexOf(OPENING));
      assert.equal(starts(owner).length, 1, 'the opening ran once');
      assert.equal(owner.calls.filter((call) => call.command === 'submit_session_input').length, 0);
      await card(page).waitFor({ state: 'detached' });
      await shot(page, 'setup-opened-1920');
    });
  },
);

test(
  'a refused press says why on the card and changes nothing; the next one takes the level',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const owner = new StartingLevelOwner({ refusal: 'Finish the fight before levelling up.' });
    await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
      await startReadyCampaign(page);
      const setup = card(page);
      await setup.waitFor();
      await pickAll(setup);
      await take(setup).click();
      const reason = 'The level was not taken: Finish the fight before levelling up.';
      await setup.getByRole('alert').waitFor();
      assert.equal(await setup.getByRole('alert').innerText(), reason);
      assert.equal(await page.getByText(reason).count(), 1, 'the reason shows once');
      assert.equal(await setup.getByRole('button', { name: 'Performance' }).getAttribute('aria-pressed'), 'true');
      assert.equal(starts(owner).length, 0, 'the opening still waits');
      await shot(page, 'setup-refused-1920');
      await take(setup).click();
      await ui.story.getByText(OPENING).waitFor();
      assert.equal(presses(owner).length, 2);
    });
  },
);

test('every starting level is taken before the opening, one card at a time', { timeout: TEST_TIMEOUT_MS }, async () => {
  const owner = new StartingLevelOwner({ levels: { neri: [2, 3, 4, 5], wren: [2] } });
  await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
    await startReadyCampaign(page);
    for (const [character, level, last] of [
      ['neri', 2, ' of 5'],
      ['neri', 3, ' of 5'],
      ['neri', 4, ' of 5'],
      ['neri', 5, ''],
      ['wren', 2, ''],
    ]) {
      const setup = card(page, character);
      await setup.locator('.level-up-kicker', { hasText: `Starting level ${level}` }).waitFor();
      assert.equal(await setup.locator('.level-up-kicker').textContent(), `✦ Starting level ${level}${last}`);
      assert.equal(await page.locator('[data-level-up-card]').count(), 1, 'one card at a time');
      assert.equal(starts(owner).length, 0, 'the opening waits for every level');
      await pickAll(setup);
      await shot(page, `starting-${character}-${level}`);
      await take(setup).click();
    }
    await ui.story.getByText(OPENING).waitFor();
    assert.deepEqual(
      presses(owner).map((call) => call.args.selection.character),
      ['neri', 'neri', 'neri', 'neri', 'wren'],
    );
    assert.equal(starts(owner).length, 1);
    assert.equal(await page.locator('[data-level-up-card]').count(), 0);
  });
});

test(
  "the opening waits for a companion's levels too, and the message box says whose are left",
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const owner = new StartingLevelOwner({ levels: { neri: [2], wren: [2, 3] }, companions: ['wren'] });
    await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
      const says = async (text) => {
        await page.locator(`#player-input[placeholder="${text}"]`).waitFor();
        assert.equal(starts(owner).length, 0, 'nothing starts');
      };
      await startReadyCampaign(page);
      const [mine, companion] = [card(page), card(page, 'wren')];
      const open = companion.getByText(/^Choose what levels? \d.* gives? Wren$/);
      await mine.waitFor();
      assert.deepEqual(
        await page.locator('[data-level-up-card] h3').allTextContents(),
        ['Neri Vale: level 1 → 2', 'Wren: level 1 → 2'],
        "the player's own card comes first",
      );
      assert.equal(await take(companion).isVisible(), false, "a companion's card is folded");
      await says(
        'Neri Vale and Wren still have starting levels to take on the cards in the story. The adventure starts after that.',
      );
      await shot(page, 'starting-party');

      // The player's own last level starts nothing while Wren's are left, also after leaving.
      await pickAll(mine);
      await take(mine).click();
      await mine.waitFor({ state: 'detached' });
      await says(WREN_LEFT);
      await reopen(page, ui);
      await open.waitFor();
      await says(WREN_LEFT);
      await shot(page, 'starting-companion-left');

      // One level by the player's own picks, the last with the recommended ones.
      await open.click();
      await companion.getByRole('button', { name: 'Level up to 3', exact: true }).waitFor();
      await shot(page, 'starting-companion-recommended');
      await companion.getByRole('button', { name: 'Choose myself' }).click();
      await pickAll(companion);
      await take(companion).click();
      await companion.getByRole('heading', { name: 'Wren: level 2 → 3' }).waitFor();
      await says(`Wren ${ONE_LEFT}`);
      if (!(await take(companion).isVisible())) await open.click();
      await companion.getByText('Performance, Persuasion').waitFor();
      await take(companion).click();
      await ui.story.getByText(OPENING).waitFor();
      assert.deepEqual(
        presses(owner).map((call) => call.args.selection.character),
        ['neri', 'wren', 'wren'],
      );
      assert.equal(starts(owner).length, 1, 'the opening ran once, after the last level');
      assert.equal(await ui.composer.isDisabled(), false, 'the message box is open');
    });
  },
);

test("a companion's starting level that can't be taken holds nothing up", { timeout: TEST_TIMEOUT_MS }, async () => {
  const owner = new StartingLevelOwner({
    levels: { neri: [2], wren: [2] },
    companions: ['wren'],
    closed: ['wren'],
  });
  await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
    await startReadyCampaign(page);
    const [mine, companion] = [card(page), card(page, 'wren')];
    await page.locator(`#player-input[placeholder="Neri Vale ${ONE_LEFT}"]`).waitFor();
    await companion.waitFor();
    assert.equal(starts(owner).length, 0, "the player's own level is still to take");
    await pickAll(mine);
    await take(mine).click();
    await ui.story.getByText(OPENING).waitFor();
    assert.equal(starts(owner).length, 1, 'the opening ran once');
    assert.equal(await savedStart(page), null);
    assert.equal(await ui.composer.isDisabled(), false, 'the message box is open');
    await companion.getByText(/^Choose what level 2 gives Wren$/).click();
    await companion.getByText(MISTAKE).waitFor();
    await shot(page, 'starting-companion-closed');
  });
});

test('an adventure whose only starting levels are closed starts at once', { timeout: TEST_TIMEOUT_MS }, async () => {
  const owner = new StartingLevelOwner({ closed: ['neri'] });
  await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
    await startReadyCampaign(page);
    await ui.story.getByText(OPENING).waitFor();
    assert.equal(starts(owner).length, 1, 'the opening ran once');
    assert.equal(await savedStart(page), null, 'nothing is left waiting');
    await card(page).getByText(MISTAKE).waitFor();
  });
});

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
      await card(page).getByText('Level 2 earned').waitFor();
      assert.equal(await savedStart(page), null, 'the record is dropped');
      assert.equal(await ui.composer.isDisabled(), false, 'the message box is open for play');
      assert.equal(starts(owner).length, 0, 'the opening is not run again');
    });
  },
);

test('a waiting start whose level has gone runs the opening', { timeout: TEST_TIMEOUT_MS }, async () => {
  const owner = new StartingLevelOwner();
  await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
    await startReadyCampaign(page);
    await card(page).waitFor();
    // The rules stop offering the level, as when the party's level was settled elsewhere.
    owner.levels = {};
    await reopen(page, ui);
    await ui.story.getByText(OPENING).waitFor();
    assert.equal(starts(owner).length, 1, 'the opening ran once');
    assert.equal(await savedStart(page), null);
    assert.equal(await card(page).count(), 0);
  });
});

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
      await take(setup).click();
      await ui.story.getByText(OPENING).waitFor();
      assert.equal(starts(owner)[0].args.turnId, 'turn-dm-ashfall-resumed', 'the start went on the open turn');
    });
  },
);

test(
  'a level taken before an opening that fails stays taken, and play can go on',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const owner = new StartingLevelOwner({ failedStarts: 1 });
    await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
      await startReadyCampaign(page);
      const setup = card(page);
      await setup.waitFor();
      await pickAll(setup);
      await take(setup).click();
      await page.getByText(/Opening narration was interrupted/).waitFor();
      await ui.story.getByText('Level 2 reached').waitFor();
      assert.equal(await card(page).count(), 0, 'the level is not asked again');
      assert.equal(presses(owner).length, 1);
      assert.equal(await ui.composer.isDisabled(), false, 'the message box is open');
    });
  },
);

test(
  'a level taken for a model too small to start stays taken, and the opening runs with one that fits',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const small = { window: 8192, needed: 31730, too_large: true, sentence: 'Too small to start this campaign.' };
    const owner = new StartingLevelOwner({ size: small, models: ['Small Model', 'Large Model'] });
    await journey(owner, { width: 1920, height: 1032 }, async (page, ui) => {
      await startReadyCampaign(page);
      const setup = card(page);
      await setup.waitFor();
      await pickAll(setup);
      await take(setup).click();
      const waiting = page.locator('[data-small-window-card]');
      await waiting.getByText(small.sentence).waitFor();
      owner.size = { ...small, window: 200000, too_large: false };
      await waiting.getByRole('button', { name: 'Choose another model' }).click();
      await page.locator('#chat-model-results').getByText('Large Model', { exact: true }).click();
      await ui.story.getByText(OPENING).waitFor();
      assert.equal(starts(owner).length, 1, 'the opening ran once');
      assert.equal(presses(owner).length, 1, 'the level was taken once');
      assert.equal(await card(page).count(), 0, 'the level is not asked for again');
      assert.equal(await waiting.count(), 0);
      assert.equal(await savedStart(page), null);
    });
  },
);

test(
  'a level taken for a model too small to start stays taken when the adventure is started anyway',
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
      await take(setup).click();
      // The level is taken first; then the card for the window takes its place.
      const small = page.locator('[data-small-window-card]');
      await small.getByText(sentence).waitFor();
      assert.equal(await card(page).count(), 0, 'one card at a time');
      assert.equal(starts(owner).length, 0, 'nothing is sent yet');
      await page.locator('#player-input[placeholder="Choose another model, or start anyway on the card."]').waitFor();
      await reopen(page, ui);
      await small.getByRole('button', { name: 'Start anyway' }).click();
      await ui.story.getByText(OPENING).waitFor();
      assert.equal(starts(owner).length, 1, 'the opening ran once');
      assert.equal(presses(owner).length, 1, 'the level was taken once');
      assert.equal(await savedStart(page), null);
    });
  },
);
