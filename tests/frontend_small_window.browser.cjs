// The card a campaign start waits on when its opening is larger than the model's context window,
// played through the shipped frontend with a scripted owner standing in for the desktop host
// (tests/stop_resume/). The sizes and the sentence are the owner's; how they are measured is
// checked in crates/sylvia-owner/tests/opening_size.rs.
//
// SYLVIA_SMALL_WINDOW_SHOTS names a folder for review screenshots; the checks never depend on it.
'use strict';

const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { ScriptedOwner } = require('./stop_resume/scripted-owner.cjs');
const { launchBrowser, hostContext, openSylvia, controls } = require('./stop_resume/journey-page.cjs');

const SHOTS = process.env.SYLVIA_SMALL_WINDOW_SHOTS || null;
const CATALOG = JSON.parse(
  fs.readFileSync(
    path.resolve(__dirname, '../crates/sylvia-app/tests/vectors/ready_campaigns/catalog_vectors.json'),
    'utf8',
  ),
).cases.find((item) => item.name === 'shipped').outcome.ok;
const OPENING = 'Rain beads on the ferry rail as the far bank comes out of the fog.';
const SMALL = 'Small Model';
const LARGE = 'Large Model';
const sentence = (window) =>
  `This model's context window holds ${window} tokens, and Sylvia needs about 32,000 to start this campaign. ` +
  'Load the model with a larger context window, or choose another model.';

// The scripted owner with two models. `windows` gives each model's window in tokens; null is one
// nobody has declared.
class SmallWindowOwner extends ScriptedOwner {
  constructor({ windows = { small: 8192, large: 200000 }, failedStarts = 0 } = {}) {
    super(['Greyhook']);
    this.windows = windows;
    this.model = 'small';
    this.failedStarts = failedStarts;
  }

  choice(model) {
    return {
      provider_id: 'test.transport',
      provider_name: 'Test Transport',
      model_id: model,
      model_name: model === 'small' ? SMALL : LARGE,
      context_window: this.windows[model],
      capability_registry_version: 'sylvia.capability.registry.v1',
      capability_tier_id: null,
      capability_evidence_sha256: null,
    };
  }

  async invoke(command, args = {}) {
    const own = {
      ready_campaign_catalog: () => CATALOG,
      model_choices: () => [this.choice('small'), this.choice('large')],
      switch_session_model: ({ modelId, model_id: snake }) => {
        this.model = modelId || snake;
        return { status: 'switched' };
      },
      opening_size: () => {
        if (this.unmeasured) throw new Error('provider_error: Sylvia could not connect to the provider.');
        const window = this.windows[this.model];
        if (window == null) return null;
        const shown = window.toLocaleString('en-US');
        return { window, needed: 31730, too_large: window < 31730, sentence: sentence(shown) };
      },
      start_ready_campaign: () => {
        this.campaigns.push({
          name: 'Ashfall Ferry',
          campaign_id: 'campaign-ashfall',
          session_id: 'session-dm-ashfall',
          turn_id: 'turn-dm-ashfall',
          revision: 3,
          ordinal: ++this.ordinal,
          messages: [],
          canonical: [],
          interruption: null,
          attempt: null,
          retries: new Map(),
          failed: new Set(),
        });
        return {
          local_ready: true,
          campaign_id: 'campaign-ashfall',
          dm_session_id: 'session-dm-ashfall',
          dm_turn_id: 'turn-dm-ashfall',
          dm_attempt_id: 'attempt-open-ashfall',
        };
      },
      start_dm_session: ({ turnId }) => {
        const c = this.campaigns.find((entry) => entry.campaign_id === 'campaign-ashfall');
        if (turnId !== c.turn_id) throw new Error('command_rejected: Campaign start session authority does not match');
        c.messages.push({ kind: 'evidence', message_id: 'campaign-start', content: { kind: 'campaign_start' } });
        if (this.failedStarts > 0) {
          this.failedStarts -= 1;
          throw new Error(
            "provider_error: This model's context window is too small to start the campaign. It holds 8,192 tokens, " +
              'and Sylvia needs about 32,000. Your campaign is saved. Load the model with a larger context window or ' +
              'choose another model, then press Retry.',
          );
        }
        const safe = { response_blocks: [{ kind: 'narration', text: OPENING }], text: OPENING };
        c.canonical.push({
          sequence: 1,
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
          message_id: 'canonical-1',
          canonical_sequence: 1,
          content: { event_type: 'talk', safe_payload: safe, visibility: 'player_safe' },
        });
        return { canonical: [c.canonical.at(-1)], receipts: [] };
      },
    };
    if (own[command]) {
      this.calls.push({ command, args });
      return structuredClone(own[command](args));
    }
    return super.invoke(command, args);
  }
}

async function journey(owner, run, viewport = { width: 1920, height: 1032 }) {
  const browser = await launchBrowser();
  try {
    const context = await hostContext(browser, owner, { viewport });
    const { page, errors } = await openSylvia(context);
    await run(page, controls(page), context);
    assert.deepEqual(errors, [], 'no page errors');
    assert.deepEqual(owner.unsupported, [], 'the frontend used only commands the scripted owner implements');
  } finally {
    await browser.close();
  }
}

async function startReadyCampaign(page) {
  await page.locator('#home-ready-campaign-btn').click();
  await page.waitForFunction(() => document.getElementById('ready-campaign-choice').options.length > 0);
  await page.locator('#ready-campaign-start').click();
  await page.locator('#chat-start-confirm').click();
}

const card = (page) => page.locator('[data-small-window-card]');
const starts = (owner) => owner.calls.filter((call) => call.command === 'start_dm_session');
const savedStart = (page) => page.evaluate(() => localStorage.getItem('sylvia.pendingCampaignStarts.v1'));

// Both ways on, always: the card must never trap the player.
async function assertBothWaysOn(page) {
  assert.equal(await card(page).getByRole('button', { name: 'Start anyway' }).isEnabled(), true);
  assert.equal(await card(page).getByRole('button', { name: 'Choose another model' }).isEnabled(), true);
}

test(
  'a model too small for the opening is named before anything is sent, and Start anyway sends it',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const owner = new SmallWindowOwner();
    await journey(owner, async (page, ui) => {
      await startReadyCampaign(page);
      await card(page).getByText(sentence('8,192')).waitFor();
      await assertBothWaysOn(page);
      assert.equal(starts(owner).length, 0, 'nothing is sent before the card');
      assert.equal(await ui.composer.isDisabled(), true);
      assert.equal(
        await page.locator('#player-input').getAttribute('placeholder'),
        'Choose another model, or start anyway on the card.',
      );
      if (SHOTS) await page.screenshot({ path: path.join(SHOTS, 'small-window-1920.png') });
      await card(page).getByRole('button', { name: 'Start anyway' }).click();
      await ui.story.getByText(OPENING).waitFor();
      assert.equal(starts(owner).length, 1);
      await card(page).waitFor({ state: 'detached' });
      assert.equal(await savedStart(page), null);
    });
  },
);

test('the card is still there after a restart, with both ways on', { timeout: TEST_TIMEOUT_MS }, async () => {
  const owner = new SmallWindowOwner();
  await journey(owner, async (page, ui, context) => {
    await startReadyCampaign(page);
    await card(page).waitFor();
    // A second window over the same saved state, as reopening the app does.
    await page.close();
    const { page: again, errors } = await openSylvia(context);
    const controlsAgain = controls(again);
    await controlsAgain.campaign('Ashfall Ferry').click();
    await card(again).getByText(sentence('8,192')).waitFor();
    await assertBothWaysOn(again);
    assert.equal(starts(owner).length, 0);
    await card(again).getByRole('button', { name: 'Start anyway' }).click();
    await controlsAgain.story.getByText(OPENING).waitFor();
    assert.deepEqual(errors, []);
  });
});

test('a size that cannot be measured leaves the card as it was', { timeout: TEST_TIMEOUT_MS }, async () => {
  const owner = new SmallWindowOwner();
  await journey(owner, async (page, ui, context) => {
    await startReadyCampaign(page);
    await card(page).waitFor();
    await page.close();
    // The model's server is off when the app opens again.
    owner.unmeasured = true;
    const measured = owner.calls.filter((call) => call.command === 'opening_size').length;
    const { page: again } = await openSylvia(context);
    await controls(again).campaign('Ashfall Ferry').click();
    await card(again).getByText(sentence('8,192')).waitFor();
    while (owner.calls.filter((call) => call.command === 'opening_size').length === measured)
      await again.waitForTimeout(20);
    await again.waitForTimeout(300);
    await assertBothWaysOn(again);
    assert.equal(starts(owner).length, 0, 'the opening waits for the player');
  });
});

test('the start goes on the open turn after Stop Session and Resume', { timeout: TEST_TIMEOUT_MS }, async () => {
  const owner = new SmallWindowOwner();
  await journey(owner, async (page, ui) => {
    await startReadyCampaign(page);
    await card(page).waitFor();
    // Stop Session and Resume open a new turn while the card waits.
    owner.campaigns.find((c) => c.campaign_id === 'campaign-ashfall').turn_id = 'turn-dm-ashfall-resumed';
    await assertBothWaysOn(page);
    await card(page).getByRole('button', { name: 'Start anyway' }).click();
    await ui.story.getByText(OPENING).waitFor();
    assert.equal(starts(owner)[0].args.turnId, 'turn-dm-ashfall-resumed');
  });
});

test('a larger model chosen from the card starts the adventure', { timeout: TEST_TIMEOUT_MS }, async () => {
  const owner = new SmallWindowOwner();
  await journey(owner, async (page, ui) => {
    await startReadyCampaign(page);
    await card(page).getByRole('button', { name: 'Choose another model' }).click();
    await page.locator('#chat-model-results').getByText(LARGE).click();
    await ui.story.getByText(OPENING).waitFor();
    assert.equal(starts(owner).length, 1, 'the opening the player asked for ran once');
    assert.equal(await card(page).count(), 0);
    assert.equal(await savedStart(page), null);
  });
});

test('another small model keeps the card, with its own size', { timeout: TEST_TIMEOUT_MS }, async () => {
  const owner = new SmallWindowOwner({ windows: { small: 8192, large: 16384 } });
  await journey(owner, async (page) => {
    await startReadyCampaign(page);
    await card(page).getByRole('button', { name: 'Choose another model' }).click();
    await page.locator('#chat-model-results').getByText(LARGE).click();
    await card(page).getByText(sentence('16,384')).waitFor();
    await assertBothWaysOn(page);
    assert.equal(starts(owner).length, 0);
  });
});

for (const [name, window] of [
  ['large enough', 200000],
  ['not declared', null],
]) {
  test(`a window that is ${name} shows no card`, { timeout: TEST_TIMEOUT_MS }, async () => {
    const owner = new SmallWindowOwner({ windows: { small: window, large: window } });
    await journey(owner, async (page, ui) => {
      await startReadyCampaign(page);
      await ui.story.getByText(OPENING).waitFor();
      assert.equal(starts(owner).length, 1);
      assert.equal(await card(page).count(), 0);
      assert.equal(await savedStart(page), null);
    });
  });
}

test('an opening that is started anyway and refused says so plainly', { timeout: TEST_TIMEOUT_MS }, async () => {
  const owner = new SmallWindowOwner({ failedStarts: 1 });
  await journey(owner, async (page) => {
    await startReadyCampaign(page);
    await card(page).getByRole('button', { name: 'Start anyway' }).click();
    await page
      .getByText(/too small to start the campaign.*Sylvia needs about 32,000/)
      .first()
      .waitFor();
    assert.equal(await page.getByText(/bounded source read/).count(), 0);
  });
});

test('the card fits a narrow window', { timeout: TEST_TIMEOUT_MS }, async () => {
  const owner = new SmallWindowOwner();
  await journey(
    owner,
    async (page) => {
      await startReadyCampaign(page);
      await page.locator('#view-switch').getByRole('button', { name: 'Story' }).click();
      await card(page).waitFor();
      await assertBothWaysOn(page);
      const sideways = await page.evaluate(() => document.documentElement.scrollWidth > innerWidth);
      assert.equal(sideways, false, 'no sideways scrolling');
      if (SHOTS) await card(page).screenshot({ path: path.join(SHOTS, 'small-window-540.png') });
    },
    { width: 540, height: 960 },
  );
});
