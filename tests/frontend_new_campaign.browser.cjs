// New Campaign as a new player meets it, at the desktop size: Home, then each Interview page to
// Review, with the shipped Plan catalogue and built-in characters behind a scripted owner that
// keeps the owner's step order. Browser composition proof only, not the owner's own saves.
// SYLVIA_NEW_CAMPAIGN_SHOTS names a folder for a screenshot of each page.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { loadTolerant, TEST_TIMEOUT_MS } = require('./browser_timeouts.cjs');
const { frontendFile } = require('./frontend_sources.cjs');
const frontend = path.resolve(__dirname, '../src-tauri/frontend');
const repository = path.resolve(__dirname, '..');
const shots = process.env.SYLVIA_NEW_CAMPAIGN_SHOTS || '';

const RULESET = { id: 'sylvia.srd-lite.bg3', version: '0.3.34', content_sha256: 'a'.repeat(64) };
const SETTING = { id: 'pneuma.severed-lands', version: '1.0.0', content_sha256: 'b'.repeat(64) };

// What the creation catalogue offers: SRD Lite with Severed Lands and the shipped Plans.
function catalog() {
  const plans = JSON.parse(fs.readFileSync(path.join(repository, 'campaign-plans/catalogue.json'), 'utf8'));
  return [
    { kind: 'ruleset', ...RULESET, selection_id: RULESET.id, title: 'SRD Lite',
      compatible_settings: [{ ...SETTING, candidate_id: 'severed-copy', ruleset: RULESET }] },
    { kind: 'campaign_setting', ...SETTING, title: 'Severed Lands' },
    ...plans.map((row) => ({ kind: 'campaign_plan', id: row.id, title: row.title, summary: row.pitch,
      content_sha256: 'c'.repeat(64), browsing: row, ruleset: RULESET, campaign_setting: SETTING,
      starting_party: { player_character: { mode: row.character_mode },
        required_companions: [], custom_companions: { minimum: 0, maximum: 2 } } })),
  ];
}

// The built-in characters as the party step lists them: each as a Player Character and, for a
// Plan that takes companions, as a companion naming its Player Character form.
function partyOptions(planId) {
  const starters = JSON.parse(fs.readFileSync(path.join(repository, 'app-data/campaign/srd-starters.json'), 'utf8'));
  const preview = (row) => ({ authored_profile: row.authored_profile, participant: row.participant,
    entity_state: { ...row.entity_state, armor_class: 12, speed: 30 } });
  return { template_id: planId, description: 'Choose who goes.',
    starting_party: { player_character: { mode: 'compatible' }, required_companions: [],
      custom_companions: { minimum: 0, maximum: 2 } },
    player_archetypes: starters.map((row) => ({ id: `starter-${row.id}`, name: row.participant.name,
      summary: row.summary, reusable: true, builtin_starter: true, campaign_ready: true,
      content_sha256: '1'.repeat(64), starter_preview: preview(row) })),
    companions: starters.map((row) => ({ id: `starter-companion-${row.id}`, name: row.participant.name,
      summary: row.summary, reusable: true, builtin_starter: true, campaign_ready: true,
      starter_player_character_id: `starter-${row.id}` })) };
}

// The character the Builder chat saves: the player's own, which the owner lists after the starters.
const WREN = {
  id: 'builder-participant-wren', name: 'Wren', label: 'Wren', kind: 'player_character', reusable: true,
  campaign_ready: true, profile_status: 'authored',
  summary: 'Wren · Half-elf Ranger · Level 1, quiet and sure with a longbow.',
  starter_preview: { authored_profile: 'Wren grew up on the ferry roads.',
    participant: { name: 'Wren', level: 1, classes: [{ id: 'ranger', level: 1 }], abilities: { dexterity: 16 },
      saving_throw_proficiencies: ['dexterity'], skill_proficiencies: ['stealth'] },
    entity_state: { max_hp: 11, armor_class: 14, speed: 35, inventory: ['longbow'], prepared_spells: [] } },
};

async function openHome(browser, { plans = [], viewport = { width: 1920, height: 1032 } } = {}) {
  const page = await browser.newPage({ viewport });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-new-campaign.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.join(frontend, name);
    if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
    const body = frontendFile(name, { init: false, expose: { newCampaignTest: ['state', 'wireControls', 'showHome'] } });
    await route.fulfill({ body, contentType: name.endsWith('.js') ? 'text/javascript' : name.endsWith('.css')
      ? 'text/css' : name.endsWith('.png') ? 'image/png' : 'text/html' });
  });
  await page.goto('https://sylvia-new-campaign.test/app.html');
  await page.evaluate(({ catalog, partyOptions, wren }) => {
    const { state, wireControls, showHome } = window.newCampaignTest;
    localStorage.setItem('sylvia-gm-home-tutorial-v1', JSON.stringify({ status: 'completed', step: 0 }));
    document.getElementById('connecting-overlay').classList.add('hidden');
    document.getElementById('session-frame').style.display = 'flex';
    const order = ['ruleset', 'setting', 'plan', 'name', 'participants', 'boundaries_preferences',
      'specific_requests', 'review'];
    window.saved = [];
    window.calls = [];
    let revision = 0;
    let sequence = 1;
    // Each session's saved history. The Interview's holds its answers and, last, its current state.
    const answers = [];
    const interviewState = { kind: 'campaign_interview_state', phase: 'draft', construction_revision: 0,
      current_step: 'ruleset', answers: {}, subflows: [] };
    const chats = { 'pc-chat': [] };
    const history = (sessionId) => sessionId === 'draft-1-interview'
      ? [...answers, { message_id: `state-${revision}`, sequence: sequence + 1, kind: 'evidence',
        content: { ...interviewState, construction_revision: revision } }]
      : chats[sessionId] || [];
    const sessionFor = (sessionId) => ({ session_id: sessionId, role: 'builder',
      campaign_id: sessionId === 'draft-1-interview' ? 'draft-1' : null, status: 'active' });
    const draftEntry = { campaign_id: 'draft-1', display_name: 'New campaign interview', lifecycle: 'active',
      availability: 'draft', revision: 0, ruleset_label: 'Not selected', campaign_setting_label: 'Not selected',
      sessions: [{ session_id: 'draft-1-interview', role: 'builder', status: 'active' }] };
    window.builderChats = [];
    Object.assign(state, {
      campaigns: [], builderChats: [], campaignIndexStatus: 'ready',
      modelChoices: [{ provider_id: 'synthetic', provider_name: 'Synthetic', model_id: 'synthetic-model',
        model_name: 'Synthetic model', supported_reasoning_efforts: ['high', 'xhigh'],
        reasoning_mode_defaults: { dm: 'high', builder: 'xhigh' } }],
      providerSettings: { default_model: { provider_id: 'synthetic', model_id: 'synthetic-model' } },
      bridge: {
        campaign_index: async () => state.campaigns,
        builder_chat_index: async () => window.builderChats,
        ready_campaign_catalog: async () => [],
        snapshot: async (id) => ({ campaign_id: id, revision, lifecycle: 'active', writer: 'builder',
          display_name: draftEntry.display_name }),
        session_context: async (sessionId) => ({ session: sessionFor(sessionId), messages: history(sessionId) }),
        session_history_page: async (sessionId) => {
          const messages = history(sessionId);
          return { messages, latest_sequence: messages.at(-1)?.sequence || 0 };
        },
        create_guided_campaign_draft: async () => {
          state.campaigns.push(draftEntry);
          return { campaign_id: 'draft-1', builder_session_id: 'draft-1-interview', construction_revision: 0 };
        },
        campaign_creation_catalog: async () => catalog,
        campaign_party_options: async (request) => {
          const options = structuredClone(partyOptions[request.plan_id] || null);
          if (options && window.wrenSaved) options.player_archetypes.push(wren);
          return options;
        },
        advance_guided_campaign_draft: async (command) => {
          window.saved.push(command.current_step);
          if (command.current_step === 'name') draftEntry.display_name = command.answer.display_name;
          revision += 1;
          sequence += 1;
          const messageId = `answer-${revision}`;
          answers.push({ message_id: messageId, sequence, kind: 'user',
            content: { text: command.visible_answer, interview_value: command.answer } });
          interviewState.answers[command.current_step] = messageId;
          interviewState.current_step = order[order.indexOf(command.current_step) + 1];
          return { construction_revision: revision, current_step: interviewState.current_step,
            answer_message_id: messageId };
        },
        navigate_guided_campaign_draft: async (command) => {
          revision += 1;
          interviewState.current_step = command.target_step;
          return { construction_revision: revision, current_step: command.target_step };
        },
        // The party step's Create New Player Character: a campaign-free Builder chat whose launch
        // record names the Interview it came from.
        start_guided_creation_subflow: async (command) => {
          window.calls.push(['launch', command.purpose, command.provider_id, command.reasoning_effort]);
          chats['pc-chat'] = [{ message_id: 'launch', sequence: 1, kind: 'evidence', content: {
            kind: 'builder_launch_context', purpose: command.purpose, interview_step: 'participants',
            launch_request: { campaign_id: 'draft-1', parent_session_id: 'draft-1-interview',
              session_id: 'pc-chat', purpose: command.purpose } } }];
          window.builderChats = [{ session: sessionFor('pc-chat'), display_name: 'New character · Last Cart Through' }];
          return { status: 'independent', campaign_id: 'draft-1', parent_session_id: 'draft-1-interview',
            child_session_id: 'pc-chat', purpose: command.purpose, current_step: 'participants',
            construction_revision: revision };
        },
        // Builder's first turn runs until the test saves the character.
        submit_session_input: (command) => {
          window.calls.push(['submit', command.session_id, command.builder_start]);
          return new Promise((resolve) => {
            window.saveWren = () => {
              chats['pc-chat'].push(
                { message_id: 'talk', sequence: 2, kind: 'talk', content: { text: 'Wren is ready for the road.' } },
                { message_id: 'saved', sequence: 3, kind: 'evidence', content: {
                  tool_name: 'publish_participant_artifact', result: { success: true, status: 'published',
                    kind: 'player_character', id: wren.id, name: 'Wren', title: 'Wren', campaign_ready: true } } });
              window.wrenSaved = true;
              resolve({ status: 'completed' });
            };
          });
        },
        start_guided_campaign: async (command) => {
          window.calls.push(['start', command.player_character_id, command.companion_ids]);
          return { campaign_id: 'draft-1', builder_session_id: 'draft-1-interview' };
        },
        finalize_campaign_construction: async (...args) => {
          window.calls.push(['handoff', args[1], args[2], args[3]?.reasoning_effort]);
          throw new Error('The scripted owner stops at the handoff');
        },
      },
    });
    const model = document.getElementById('chat-model-choice');
    model.innerHTML = '<option value="0">Synthetic model</option>';
    model.value = '0';
    wireControls();
    showHome();
  }, { catalog: [...catalog(), ...plans], wren: WREN,
    partyOptions: Object.fromEntries([...catalog(), ...plans].map(({ id }) => [id, partyOptions(id)])) });
  return { page, errors };
}

const launch = () => chromium.launch({ headless: true, args: ['--disable-gpu'],
  channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });

async function shot(page, name) {
  if (!shots) return;
  fs.mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: path.join(shots, `${name}.png`) });
}

const saved = (page) => page.evaluate(() => window.saved.slice());
const progress = (page) => page.locator('#construction-progress').innerText();
// Continue, then the next page. The party page keeps Continue disabled until a character is chosen.
async function next(page) {
  const before = await progress(page);
  await page.locator('#construction-next-btn').click();
  await page.waitForFunction((text) => document.getElementById('construction-progress').textContent !== text
    && document.getElementById('construction-status').textContent !== 'Saving…', before);
}

test('New Campaign reaches Review in five pages with SRD Lite chosen and the header following the answers',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await launch();
    try {
      const { page, errors } = await openHome(browser);
      await page.locator('#home-new-campaign-btn').click();
      await page.locator('#construction-panel:not([hidden])').waitFor();
      await page.waitForFunction(() => document.getElementById('construction-package').value !== '');

      // Page 1: the rules and the world, together, on a Ruleset that has adventures.
      assert.equal(await progress(page), 'Step 1 of 5');
      assert.equal(await page.locator('#construction-package').inputValue(), RULESET.id);
      assert.equal(await page.locator('#construction-setting').isVisible(), true, 'the Setting is on the first page');
      assert.equal(await page.locator('#construction-setting').inputValue(), SETTING.id);
      assert.equal(await page.locator('#construction-package option[value=""]').count(), 1,
        'No Ruleset is still offered');
      assert.equal(await page.locator('#session-subtitle').isVisible(), false, 'nothing is chosen yet');
      assert.equal(await page.locator('#construction-status').innerText(), 'Check the rules and world, then Continue.');
      assert.equal(await page.locator('#construction-back-btn').isVisible(), false);
      await shot(page, '1-rules-and-world');
      await next(page);
      assert.deepEqual(await saved(page), ['ruleset', 'setting'], 'one Continue saves both answers');

      // Page 2: the adventure and its name.
      assert.equal(await progress(page), 'Step 2 of 5');
      assert.equal(await page.locator('#session-subtitle').innerText(), 'SRD Lite · Severed Lands');
      await page.locator('[data-plan-choice="last-cart-through"]').click();
      assert.match(await page.locator('[data-plan-detail]').innerText(), /Your own character/);
      assert.equal(await page.locator('#construction-name').isVisible(), true, 'the name is on the adventure page');
      assert.equal(await page.locator('#construction-name').inputValue(), 'Last Cart Through');
      assert.equal(await page.locator('#export-campaign-plan-btn').isVisible(), false,
        'Plan export is not in a new player\'s way');
      // Negative: an empty name keeps the page, says why and saves nothing.
      await page.locator('#construction-name').fill('');
      await page.locator('#construction-next-btn').click();
      assert.equal(await page.locator('#construction-status').innerText(), 'Campaign name required');
      assert.equal(await progress(page), 'Step 2 of 5');
      assert.deepEqual(await saved(page), ['ruleset', 'setting']);
      await page.locator('#construction-name').fill('Last Cart Through');
      await shot(page, '2-adventure');
      await next(page);
      assert.deepEqual((await saved(page)).slice(2), ['plan', 'name']);

      // Page 3: the party. Continue waits for a character.
      assert.equal(await progress(page), 'Step 3 of 5');
      await page.waitForFunction(() => document.getElementById('rift-archetype').options.length > 1);
      assert.equal(await page.locator('#construction-next-btn').isDisabled(), true, 'a character is required');
      await page.locator('#rift-archetype').selectOption('starter-ranger');
      assert.equal(await page.locator('#construction-next-btn').isEnabled(), true);
      await shot(page, '3-party');
      await next(page);

      // Page 4: boundaries, preferences and requests, together.
      assert.equal(await progress(page), 'Step 4 of 5');
      assert.equal(await page.locator('#construction-boundaries').isVisible(), true);
      assert.equal(await page.locator('#construction-no-requests').isVisible(), true);
      assert.equal(await page.locator('#construction-no-requests').isChecked(), true);
      await page.locator('#construction-preferences').fill('Quick pacing, a bit of humour');
      await shot(page, '4-preferences');
      await next(page);
      assert.deepEqual((await saved(page)).slice(4), ['participants', 'boundaries_preferences', 'specific_requests']);

      // Page 5: review.
      assert.equal(await progress(page), 'Step 5 of 5');
      assert.equal(await page.locator('#begin-construction-btn').isVisible(), true);
      assert.equal(await page.locator('#begin-construction-btn').isEnabled(), true);
      assert.match(await page.locator('#construction-review').innerText(), /Player Character: Kest Wren/);
      await shot(page, '5-review');

      // Back goes a page at a time and keeps the answers.
      await page.locator('#construction-back-btn').click();
      await page.waitForFunction(() => document.getElementById('construction-progress').textContent === 'Step 4 of 5');
      assert.equal(await page.locator('#construction-preferences').inputValue(), 'Quick pacing, a bit of humour');
      await page.locator('#construction-back-btn').click();
      await page.waitForFunction(() => document.getElementById('construction-progress').textContent === 'Step 3 of 5');
      assert.equal(await page.locator('#rift-archetype').inputValue(), 'starter-ranger');
      assert.deepEqual(errors, []);
    } finally {
      await browser.close();
    }
  });

test('every New Campaign page opens at its top', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await openHome(browser);
    // A laptop's window: the party page is longer than it.
    await page.setViewportSize({ width: 1366, height: 768 });
    await page.locator('#home-new-campaign-btn').click();
    await page.locator('#construction-panel:not([hidden])').waitFor();
    await page.waitForFunction(() => document.getElementById('construction-package').value !== '');
    const opensAtItsTop = async () => {
      // The page can still be filling in, and Story settles in animation frames.
      await page.evaluate(() => new Promise((resolve) =>
        requestAnimationFrame(() => requestAnimationFrame(resolve))));
      const name = await progress(page);
      const above = await page.evaluate(() => document.getElementById('chronology').getBoundingClientRect().top
        - document.getElementById('construction-panel').getBoundingClientRect().top);
      assert.ok(above <= 1, `${name} opens at its top, not ${above} px down`);
      assert.equal(await page.locator('#story-jump-btn').isVisible(), false, `${name} has no latest reply`);
    };
    await opensAtItsTop();
    await next(page);
    await page.locator('[data-plan-choice]').first().click();
    await next(page);
    await page.waitForFunction(() => document.getElementById('rift-archetype').options.length > 1);
    await opensAtItsTop();
    await page.locator('#rift-archetype').selectOption('starter-ranger');
    await next(page);
    await opensAtItsTop();
    await next(page);
    await opensAtItsTop();
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

const visible = (page, selector) => page.locator(selector).isVisible();

test('a character made in Builder from the party step comes back chosen and previewed, and Begin asks for no second model',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await launch();
    try {
      const { page, errors } = await openHome(browser);
      await page.locator('#home-new-campaign-btn').click();
      await page.locator('#construction-panel:not([hidden])').waitFor();
      await page.waitForFunction(() => document.getElementById('construction-package').value !== '');
      await next(page);
      await page.locator('[data-plan-choice="last-cart-through"]').click();
      await next(page);
      assert.equal(await progress(page), 'Step 3 of 5');
      await page.waitForFunction(() => document.getElementById('rift-archetype').options.length > 1);
      // The built-in characters are offered as companions too, since this adventure takes two.
      assert.ok(await page.locator('#rift-companions input[type="checkbox"]').count() >= 12);
      await shot(page, 'b1-party-before-builder');

      // Create New Player Character asks once for the model, effort and speed.
      await page.locator('#rift-create-player').click();
      await page.locator('#chat-start-dialog[open]').waitFor();
      await shot(page, 'b2-model-dialog');
      await page.locator('#chat-start-confirm').click();
      await page.waitForFunction(() => window.calls.some((call) => call[0] === 'submit'));
      const launched = await page.evaluate(() => window.calls.find((call) => call[0] === 'launch'));
      assert.deepEqual(launched, ['launch', 'player_character', 'synthetic', 'mode_default']);

      // Negative: before Builder saves anything, the way back is offered but names no character.
      const back = page.locator('#back-to-campaign-setup-btn');
      await back.waitFor({ state: 'visible' });
      assert.equal((await back.innerText()).trim(), 'Back to campaign setup');
      await shot(page, 'b3-builder-working');

      // Builder saves Wren; the way back now names her.
      await page.evaluate(() => window.saveWren());
      await page.waitForFunction(() =>
        document.getElementById('back-to-campaign-setup-btn').textContent.includes('Wren'));
      assert.equal((await back.innerText()).trim(), 'Back to campaign setup with Wren');
      assert.match(await page.locator('#chronology').innerText(), /Player Character saved/i);
      await shot(page, 'b4-builder-saved');

      // Back on the party step, Wren is chosen and previewed, and listed before the built-ins.
      await back.click();
      await page.locator('#construction-panel:not([hidden])').waitFor();
      await page.waitForFunction(() => document.getElementById('rift-archetype').value === 'builder-participant-wren');
      assert.equal(await progress(page), 'Step 3 of 5');
      assert.equal(await back.isVisible(), false, 'the Interview offers no way back to itself');
      const options = await page.locator('#rift-archetype option').allInnerTexts();
      assert.equal(options[1], 'Wren · Ranger · Level 1', 'the player\'s own character first, named once');
      assert.ok(options.every((text) => !/Wren\s*[-·]\s*Wren/.test(text)));
      assert.equal(await visible(page, '#starter-character-preview'), true);
      assert.equal(await page.locator('#starter-character-heading').innerText(), 'Wren · Ranger · Level 1');
      assert.equal(await page.locator('#starter-character-stats').innerText(), 'HP 11 · AC 14 · Speed 35 ft');
      assert.equal(await visible(page, '#starter-edit-copy'), false, 'only the built-ins offer Edit a copy');
      assert.match(await page.locator('#construction-status').innerText(), /Wren is in your party/);
      // Kest Wren's companion form stays available; choose two companions.
      const companions = page.locator('#rift-companions input[type="checkbox"]:not([disabled])');
      await companions.nth(0).check();
      await companions.nth(1).check();
      await shot(page, 'b5-party-after-builder');
      await next(page);
      await next(page);
      assert.equal(await progress(page), 'Step 5 of 5');
      assert.match(await page.locator('#construction-review').innerText(), /Player Character: Wren/);
      await shot(page, 'b6-review');

      // Ready to Begin uses the choice made for Builder: no second dialog.
      await page.locator('#begin-construction-btn').click();
      await page.waitForFunction(() => window.calls.some((call) => call[0] === 'handoff'));
      assert.equal(await page.locator('#chat-start-dialog[open]').count(), 0);
      const calls = await page.evaluate(() => window.calls.filter((call) => ['start', 'handoff'].includes(call[0])));
      assert.equal(calls[0][1], 'builder-participant-wren');
      assert.equal(calls[0][2].length, 2);
      assert.deepEqual(calls[1], ['handoff', 'synthetic', 'synthetic-model', 'mode_default']);
      assert.deepEqual(errors, []);
    } finally {
      await browser.close();
    }
  });

// Made-up Plans that offer themselves to a new player. Each line is an author's own text.
const starterPlan = (id, title, pitch, extra = {}) => ({ kind: 'campaign_plan', id, title,
  summary: `The premise of ${title}.`, content_sha256: 'd'.repeat(64), starter: { pitch }, ruleset: RULESET,
  campaign_setting: SETTING, starting_party: { player_character: { mode: 'compatible' }, required_companions: [],
    custom_companions: { minimum: 0, maximum: 2 } }, ...extra });
const LANTERN = starterPlan('lantern-errand', 'The Lantern Errand', 'Carry one lantern up one hill before dark.');
const offered = (page) => page.locator('#home-starters h3').allInnerTexts();

test('a new player starts the adventure Home offers without writing anything', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await openHome(browser, { plans: [LANTERN] });
    await page.locator('#home-starters:not([hidden])').waitFor();
    assert.match(await page.locator('#home-starters').innerText(), /New here\? Start with/i);
    assert.deepEqual(await offered(page), ['The Lantern Errand']);
    assert.match(await page.locator('#home-starters').innerText(), /Carry one lantern up one hill before dark\./);
    await shot(page, 'starter-1-home');
    // The live campaign list renders Home again: the button the player is on stays.
    await page.locator('#home-starters button').focus();
    await page.evaluate(() => window.SylviaCampaignIndex.renderHome());
    assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Start');

    await page.locator('#home-starters button').click();
    await page.locator('#construction-panel:not([hidden])').waitFor();
    await page.waitForFunction(() => document.getElementById('construction-template').value === 'lantern-errand');
    assert.equal(await page.locator('#construction-package').inputValue(), RULESET.id);
    assert.equal(await page.locator('#construction-setting').inputValue(), SETTING.id);
    await next(page);
    assert.equal(await page.locator('[data-plan-choice][aria-pressed="true"]').getAttribute('data-plan-choice'),
      'lantern-errand');
    assert.equal(await page.locator('[data-plan-choice]').first().getAttribute('data-plan-choice'), 'lantern-errand');
    assert.match(await page.locator('[data-plan-choice]').first().innerText(), /Good first adventure/);
    assert.equal(await page.locator('.plan-browser-starter').count(), 1, 'only the marked Plan has the mark');
    assert.equal(await page.locator('#construction-name').inputValue(), 'The Lantern Errand');
    await shot(page, 'starter-2-adventure');
    await next(page);

    // The party page says that characters are waiting, and one choice is enough.
    await page.waitForFunction(() => document.getElementById('rift-archetype').options.length > 1);
    const count = await page.locator('#rift-archetype option[value^="starter-"]').count();
    assert.equal(await page.locator('#ready-made-characters').innerText(),
      `${count} ready-made characters are in this list, ready to play as they are. Pick one, or create your own.`);
    await shot(page, 'starter-3-party');
    // The list and the line about it are in view without scrolling.
    assert.equal(await page.evaluate(() => {
      const story = document.getElementById('chronology').getBoundingClientRect();
      return ['construction-progress', 'ready-made-characters', 'rift-archetype'].every((id) => {
        const box = document.getElementById(id).getBoundingClientRect();
        return box.height > 0 && box.top >= story.top && box.bottom <= story.bottom;
      });
    }), true);
    await page.locator('#rift-archetype').selectOption('starter-fighter');
    await shot(page, 'starter-4-party-chosen');
    await next(page);
    await next(page);
    assert.equal(await page.locator('#begin-construction-btn').isEnabled(), true);

    // A player who has a campaign is not offered one.
    await page.evaluate(() => window.SylviaCampaignIndex.showHome());
    await page.locator('#home-recent:not([hidden])').waitFor();
    assert.equal(await page.locator('#home-starters').isVisible(), false);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test('Home without a marked Plan is as it was, and offers three at most, Sylvia\'s own first', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const plain = await openHome(browser);
    await plain.page.evaluate(() => window.SylviaCampaignIndex.readStarterPlans());
    assert.equal(await plain.page.locator('#home-starters').isVisible(), false);
    assert.equal(await plain.page.locator('#home-starters').evaluate((section) => section.childElementCount), 0);

    const own = (id) => starterPlan(id, `Own ${id}`, 'Mine.', { reusable: true });
    const { page, errors } = await openHome(browser, { plans: [own('one'), own('two'), own('three'), LANTERN] });
    await page.locator('#home-starters:not([hidden])').waitFor();
    assert.deepEqual(await offered(page), ['The Lantern Errand', 'Own one', 'Own two']);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test('an author\'s line is only ever text, and the longest one fits a phone', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const markup = '<img src=x onerror="window.injected=true"><b>Bold</b> & "quoted"';
    const longest = 'W'.repeat(160);
    const { page, errors } = await openHome(browser, { viewport: { width: 360, height: 740 }, plans: [
      starterPlan('imported', '<i>Imported</i>', markup, { reusable: true }),
      starterPlan('long', 'L'.repeat(160), longest, { reusable: true })] });
    await page.locator('#home-starters:not([hidden])').waitFor();
    assert.deepEqual(await offered(page), ['<i>Imported</i>', 'L'.repeat(160)]);
    assert.deepEqual(await page.locator('#home-starters p').allInnerTexts(), [markup, longest]);
    assert.equal(await page.locator('#home-starters img, #home-starters b, #home-starters i').count(), 0);
    const fits = await page.evaluate(() => {
      const section = document.getElementById('home-starters');
      return [...section.querySelectorAll('h3, p, button')].every((element) => {
        const box = element.getBoundingClientRect();
        return box.left >= 0 && box.right <= window.innerWidth && element.scrollWidth <= element.clientWidth + 1;
      }) && document.documentElement.scrollWidth <= window.innerWidth;
    });
    await page.locator('#home-starters').scrollIntoViewIfNeeded();
    await shot(page, 'starter-phone');
    assert.equal(fits, true, 'nothing runs off the side');
    // The Plan page shows the same line the same way.
    await page.evaluate((plans) => {
      const list = document.createElement('div');
      document.body.append(list);
      window.SylviaPlanBrowser.create(list, () => {}).update({ plans, selectedId: 'imported', contextKey: 'x' });
      list.id = 'marked-list';
    }, [{ id: 'imported', title: '<i>Imported</i>', starter: { pitch: markup } }]);
    assert.equal(await page.locator('#marked-list .plan-browser-pitch').innerText(), markup);
    assert.equal(await page.locator('#marked-list img, #marked-list b, #marked-list i').count(), 0);
    assert.equal(await page.evaluate(() => window.injected), undefined);
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test('a marked No Ruleset adventure opens without a Ruleset', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await openHome(browser, { plans: [
      starterPlan('tale', 'A Quiet Tale', 'Talk to one old friend.', { reusable: true, ruleset: null,
        campaign_setting: null })] });
    await page.locator('#home-starters button').click();
    await page.locator('#construction-panel:not([hidden])').waitFor();
    await page.waitForFunction(() => document.getElementById('construction-template').value === 'tale');
    assert.equal(await page.locator('#construction-package').inputValue(), '');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

test('Help me start playing leads to the marked adventure and on into the Interview', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const heading = (page, text) => page.waitForFunction(
      (wanted) => document.getElementById('tutorial-title').textContent === wanted, text);
    const { page, errors } = await openHome(browser, { plans: [LANTERN] });
    await page.locator('#home-get-started-btn').click();
    await heading(page, 'Pick your adventure');
    assert.equal(await page.locator('#home-starters').isVisible(), true);
    await shot(page, 'starter-guide');
    await page.locator('#home-starters button').click();
    await heading(page, 'Look it over');
    await next(page);
    await next(page);
    await heading(page, 'Choose your character');
    await page.locator('#rift-archetype').selectOption('starter-wizard');
    await next(page);
    await heading(page, 'Boundaries and requests');
    await next(page);
    await heading(page, 'Begin when you’re ready');
    assert.deepEqual(errors, []);

    // With no Plan marked it opens Ready campaigns, as before.
    const plain = await openHome(browser);
    await plain.page.locator('#home-get-started-btn').click();
    await heading(plain.page, 'Choose an adventure');
  } finally {
    await browser.close();
  }
});
