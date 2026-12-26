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
// A test that closes the app and opens it again loads it twice. Each wait in it keeps its own limit.
const OPENED_TWICE_MS = 2 * TEST_TIMEOUT_MS;
const CATALOG = JSON.parse(
  fs.readFileSync(
    path.resolve(__dirname, '../crates/sylvia-app/tests/vectors/ready_campaigns/catalog_vectors.json'),
    'utf8',
  ),
).cases.find((item) => item.name === 'shipped').outcome.ok;
const OPENING = 'Rain beads on the ferry rail as the far bank comes out of the fog.';
const SMALL = 'Small Model';
const LARGE = 'Large Model';
const UNREAD =
  "Sylvia couldn't read this model's context window, so it can't tell whether this campaign will start. If the model " +
  'runs in its own program, open that program and check again. You can also set the limit in Settings, Models: ' +
  'Model settings, Advanced model settings, or choose another model.';
const UNKNOWN =
  "Sylvia doesn't know this model's context window, so it can't tell whether this campaign will start. Set the limit " +
  'in Settings, Models: Model settings, Advanced model settings, or choose another model.';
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
    // Where Ashfall Ferry is: on the list of campaigns, or in the Trash.
    this.lifecycle = 'active';
  }

  // The started campaign's saved revision moves as the owner's does.
  move(lifecycle) {
    this.lifecycle = lifecycle;
    this.campaigns.find((c) => c.campaign_id === 'campaign-ashfall').revision += 1;
    return { status: 'committed' };
  }

  // What the owner reads back for Ashfall Ferry: its chat's model, and where the campaign is.
  read(command, args, result) {
    const chat = { provider_id: 'test.transport', model_id: this.model };
    if (command === 'campaign_index')
      for (const row of result.filter((entry) => entry.campaign_id === 'campaign-ashfall')) {
        Object.assign(row, chat, { lifecycle: this.lifecycle });
        Object.assign(row.sessions[0], chat);
      }
    if (command === 'session_history_page' && args.sessionId === 'session-dm-ashfall')
      Object.assign(result.session, chat);
    if (command === 'display_snapshot' && args.campaignId === 'campaign-ashfall') result.lifecycle = this.lifecycle;
    return result;
  }

  choice(model) {
    return {
      provider_id: 'test.transport',
      provider_name: 'Test Transport',
      model_id: model,
      model_name: model === 'small' ? SMALL : LARGE,
      context_window: this.windows[model] === 'unaskable' ? null : this.windows[model],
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
      opening_size: async () => {
        const model = this.model;
        await new Promise((resolve) => setTimeout(resolve, this.measureTakes || 0));
        if (this.unknown) return { unread: true };
        if (this.windows[model] === 'unaskable') return { unread: true, asks: false };
        if (this.unmeasured) throw new Error('provider_error: Sylvia could not connect to the provider.');
        const window = this.windows[model];
        if (window == null) return null;
        if (this.lifecycle !== 'active') throw new Error('command_rejected: The campaign is not active');
        const shown = window.toLocaleString('en-US');
        return { window, needed: 31730, too_large: window < 31730, sentence: sentence(shown) };
      },
      trash_campaign: () => this.move('tombstoned'),
      restore_trashed_campaign: () => this.move('active'),
      purge_campaign: () => {
        this.campaigns = this.campaigns.filter((c) => c.campaign_id !== 'campaign-ashfall');
        return { status: 'committed' };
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
      return structuredClone(await own[command](args));
    }
    return this.read(command, args, await super.invoke(command, args));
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
const measured = (owner) => owner.calls.filter((call) => call.command === 'opening_size').length;
const drawn = (owner) =>
  owner.calls.filter((c) => c.command === 'session_history_page' && c.args.sessionId === 'session-dm-ashfall').length;
const savedStart = (page) => page.evaluate(() => localStorage.getItem('sylvia.pendingCampaignStarts.v1'));

async function until(page, what, reached) {
  for (let tries = 0; !reached(); tries += 1) {
    assert.ok(tries < 500, what);
    await page.waitForTimeout(20);
  }
}

// Leave the campaign and open it again, so its story draws from the saved history.
async function reopen(page, ui) {
  await ui.home.click();
  await ui.campaign('Ashfall Ferry').click();
}

// Both ways on, always: the card must never trap the player.
async function assertBothWaysOn(page) {
  assert.equal(await card(page).getByRole('button', { name: 'Start anyway' }).isEnabled(), true);
  assert.equal(await card(page).getByRole('button', { name: 'Choose another model' }).isEnabled(), true);
  assert.equal(await card(page).getByRole('button', { name: 'Check again' }).isEnabled(), true);
  const outside = await card(page).evaluate((element) => {
    const edge = element.getBoundingClientRect();
    return Array.from(element.querySelectorAll('button'), (button) => ({
      name: button.textContent,
      box: button.getBoundingClientRect(),
    }))
      .filter(({ box }) => box.left < edge.left || box.right > edge.right || box.bottom > edge.bottom)
      .map(({ name }) => name);
  });
  assert.deepEqual(outside, [], 'every button is inside the card');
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

test('the card is still there after a restart, with both ways on', { timeout: OPENED_TWICE_MS }, async () => {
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

for (const [name, answers] of [
  ["the model's server is off or gives no size", { unknown: true }],
  ['the command fails', { unmeasured: true }],
]) {
  test(
    `a size that can't be read keeps the card and starts nothing: ${name}`,
    { timeout: OPENED_TWICE_MS },
    async () => {
      const owner = new SmallWindowOwner();
      await journey(owner, async (page, ui, context) => {
        await startReadyCampaign(page);
        await card(page).waitFor();
        await page.close();
        Object.assign(owner, answers);
        const before = measured(owner);
        const { page: again } = await openSylvia(context);
        const ui2 = controls(again);
        await ui2.campaign('Ashfall Ferry').click();
        await card(again).getByText(UNREAD).waitFor();
        await card(again).getByRole('heading', { name: "This model's context window couldn't be read" }).waitFor();
        assert.equal(measured(owner), before + 1, 'asked once');
        await again.waitForTimeout(500);
        await assertBothWaysOn(again);
        assert.equal(starts(owner).length, 0, 'the opening waits for the player');
        assert.notEqual(await savedStart(again), null);
        if (SHOTS) await card(again).screenshot({ path: path.join(SHOTS, `small-window-unread.png`) });

        // Still no size: checking asks once more, and the card stays as it was.
        await card(again).getByRole('button', { name: 'Check again' }).click();
        await until(again, 'asked again', () => measured(owner) === before + 2);
        await again.waitForTimeout(500);
        await card(again).getByText(UNREAD).waitFor();
        await assertBothWaysOn(again);
        assert.equal(starts(owner).length, 0, 'checking without an answer starts nothing');

        // The server is back, with the model loaded larger: the player asks, and the adventure starts.
        Object.assign(owner, { unknown: false, unmeasured: false });
        owner.windows.small = 65536;
        await card(again).getByRole('button', { name: 'Check again' }).click();
        await ui2.story.getByText(OPENING).waitFor();
        assert.equal(starts(owner).length, 1);
      });
    },
  );
}

test('a model chosen while the size is being measured is measured too', { timeout: TEST_TIMEOUT_MS }, async () => {
  const owner = new SmallWindowOwner();
  await journey(owner, async (page, ui) => {
    await startReadyCampaign(page);
    await card(page).waitFor();
    owner.measureTakes = 2000;
    const before = measured(owner);
    await card(page).getByRole('button', { name: 'Check again' }).click();
    await until(page, 'a measurement is running', () => measured(owner) === before + 1);
    await card(page).getByRole('button', { name: 'Choose another model' }).click();
    await page.locator('#chat-model-results').getByText(LARGE).click();
    await ui.story.getByText(OPENING).waitFor();
    assert.equal(measured(owner), before + 2, 'the model that was chosen was measured');
    assert.equal(starts(owner).length, 1);
  });
});

test('the card shows its first line where the whole card does not fit', { timeout: TEST_TIMEOUT_MS }, async () => {
  for (const viewport of [
    { width: 420, height: 800 },
    { width: 420, height: 560 },
  ]) {
    const owner = new SmallWindowOwner();
    await journey(
      owner,
      async (page) => {
        await startReadyCampaign(page);
        await page.locator('#view-switch').getByRole('button', { name: 'Story' }).click();
        await card(page).waitFor();
        await page.waitForTimeout(600);
        const place = await page.evaluate(() => {
          const line = document.querySelector('[data-small-window-card] .level-up-kicker').getBoundingClientRect();
          const view = document.getElementById('chronology').getBoundingClientRect();
          const bar = document.querySelector('.session-topbar').getBoundingClientRect();
          return { line: line.top, view: view.top, bar: bar.bottom };
        });
        assert.ok(
          place.line >= place.view && place.line >= place.bar,
          `the first line is in view: ${JSON.stringify(place)}`,
        );
        if (SHOTS) await page.screenshot({ path: path.join(SHOTS, `small-window-420x${viewport.height}.png`) });
        // Both ways on can still be reached by scrolling.
        const start = card(page).getByRole('button', { name: 'Start anyway' });
        await start.scrollIntoViewIfNeeded();
        await start.click();
        await page.locator('#chronology').getByText(OPENING).waitFor();
      },
      viewport,
    );
  }
});

test(
  'the opening is measured once for each thing that can change its size, not as the story draws',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const owner = new SmallWindowOwner({ windows: { small: 8192, large: 16384 } });
    await journey(owner, async (page, ui) => {
      await startReadyCampaign(page);
      await card(page).waitFor();
      assert.equal(measured(owner), 1, 'before the card');

      const draws = drawn(owner);
      for (let times = 0; times < 5; times += 1)
        await page.evaluate(() => window.SylviaCampaignActions.refreshSelectedCampaign());
      await page.waitForTimeout(3000);
      assert.ok(drawn(owner) >= draws + 5, 'the story drew again');
      await card(page).waitFor();
      assert.equal(measured(owner), 1, 'nothing changed');

      await reopen(page, ui);
      await card(page).waitFor();
      await until(page, 'measured as the campaign opens', () => measured(owner) === 2);

      await card(page).getByRole('button', { name: 'Choose another model' }).click();
      await page.locator('#chat-model-results').getByText(LARGE).click();
      await card(page).getByText(sentence('16,384')).waitFor();
      assert.equal(measured(owner), 3, 'another model');

      // The model's settings are saved with a larger window, still too small.
      owner.windows.large = 20480;
      await page.evaluate(() => window.SylviaSettingsModels.refreshModelChoices());
      await card(page).getByText(sentence('20,480')).waitFor();
      assert.equal(measured(owner), 4, 'other settings');

      // Loaded with room in its own program, as the card says: the player checks again.
      owner.windows.large = 65536;
      await card(page).getByRole('button', { name: 'Check again' }).click();
      await ui.story.getByText(OPENING).waitFor();
      assert.equal(measured(owner), 5, 'the player asked');
      assert.equal(starts(owner).length, 1);
    });
  },
);

test(
  'the Trash holds the start with the campaign, and Restore brings both back',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const owner = new SmallWindowOwner();
    await journey(owner, async (page, ui) => {
      await startReadyCampaign(page);
      await card(page).waitFor();
      const press = (id) => page.evaluate((button) => document.getElementById(button).click(), id);
      const status = page.locator('#campaign-management-status');
      await press('trash-campaign-btn');
      await page.waitForFunction(() =>
        /moved to Trash/.test(document.getElementById('campaign-management-status').textContent),
      );
      await card(page).waitFor({ state: 'detached' });
      // A model with room changes nothing in the Trash.
      const before = measured(owner);
      owner.windows.small = 200000;
      await page.evaluate(() => window.SylviaSettingsModels.refreshModelChoices());
      await page.waitForTimeout(500);
      assert.equal(measured(owner), before, 'nothing is measured in the Trash');
      assert.equal(starts(owner).length, 0, 'nothing starts in the Trash');
      owner.windows.small = 8192;
      await page.evaluate(() => window.SylviaSettingsModels.refreshModelChoices());
      await press('restore-campaign-btn');
      await status.getByText('Campaign restored').waitFor({ state: 'attached' });
      await card(page).waitFor();
      await assertBothWaysOn(page);
      assert.equal(starts(owner).length, 0);
      await card(page).getByRole('button', { name: 'Start anyway' }).click();
      await ui.story.getByText(OPENING).waitFor();
      assert.equal(starts(owner).length, 1);
      assert.equal(await savedStart(page), null);
    });
  },
);

test('deleting the campaign permanently takes its waiting start with it', { timeout: TEST_TIMEOUT_MS }, async () => {
  const owner = new SmallWindowOwner();
  await journey(owner, async (page, ui) => {
    await startReadyCampaign(page);
    await card(page).waitFor();
    const press = (id) => page.evaluate((button) => document.getElementById(button).click(), id);
    await press('trash-campaign-btn');
    await page.waitForFunction(() => !document.getElementById('purge-campaign-btn').disabled);
    assert.notEqual(await savedStart(page), null);
    await press('purge-campaign-btn');
    const ask = page.getByRole('dialog').filter({ hasText: 'Type DELETE to continue' });
    await ask.getByRole('textbox').fill('DELETE');
    await ask.getByRole('button', { name: 'Delete permanently' }).click();
    await page.waitForFunction(() =>
      /permanently deleted/.test(document.getElementById('campaign-deletion-status').textContent),
    );
    assert.equal(await savedStart(page), null);
    assert.equal(await card(page).count(), 0);
    assert.equal(starts(owner).length, 0);
    assert.equal(await ui.campaign('Ashfall Ferry').count(), 0);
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

test(
  'a model with no window to compare, chosen from the card, starts the adventure',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const owner = new SmallWindowOwner({ windows: { small: 8192, large: null } });
    await journey(owner, async (page, ui) => {
      await startReadyCampaign(page);
      await card(page).getByRole('button', { name: 'Choose another model' }).click();
      await page.locator('#chat-model-results').getByText(LARGE).click();
      await ui.story.getByText(OPENING).waitFor();
      assert.equal(starts(owner).length, 1, 'the opening the player asked for ran once');
      assert.equal(await card(page).count(), 0);
      assert.equal(await savedStart(page), null);
    });
  },
);

test(
  'a model at home with no limit set keeps the card, and a limit saved for it starts the adventure',
  { timeout: TEST_TIMEOUT_MS },
  async () => {
    const owner = new SmallWindowOwner({ windows: { small: 8192, large: 'unaskable' } });
    await journey(owner, async (page, ui) => {
      await startReadyCampaign(page);
      await card(page).getByRole('button', { name: 'Choose another model' }).click();
      await page.locator('#chat-model-results').getByText(LARGE).click();
      await card(page).getByText(UNKNOWN).waitFor();
      await card(page).getByRole('heading', { name: "This model's context window isn't known" }).waitFor();
      assert.equal(await card(page).getByRole('button', { name: 'Check again' }).count(), 0, 'nothing to ask');
      assert.equal(await card(page).getByRole('button', { name: 'Start anyway' }).isEnabled(), true);
      assert.equal(await card(page).getByRole('button', { name: 'Choose another model' }).isEnabled(), true);
      await page.waitForTimeout(500);
      assert.equal(starts(owner).length, 0, 'the opening waits for the player');
      if (SHOTS) await card(page).screenshot({ path: path.join(SHOTS, 'small-window-unknown.png') });

      // The player sets the limit in Settings, as the card says.
      owner.windows.large = 65536;
      await page.evaluate(() => window.SylviaSettingsModels.refreshModelChoices());
      await ui.story.getByText(OPENING).waitFor();
      assert.equal(starts(owner).length, 1);
    });
  },
);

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
