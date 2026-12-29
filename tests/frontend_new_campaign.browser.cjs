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
// The Plan the tests choose.
const CART = 'last-cart-through';
const SETTING = { id: 'pneuma.severed-lands', version: '1.0.0', content_sha256: 'b'.repeat(64) };

// What the creation catalogue offers: SRD Lite with Severed Lands and the shipped Plans.
function catalog() {
  const plans = JSON.parse(fs.readFileSync(path.join(repository, 'campaign-plans/catalogue.json'), 'utf8'));
  return [
    { kind: 'ruleset', ...RULESET, selection_id: RULESET.id, title: 'SRD Lite',
      compatible_settings: [{ ...SETTING, candidate_id: 'severed-copy', ruleset: RULESET }] },
    { kind: 'campaign_setting', ...SETTING, title: 'Severed Lands' },
    // The owner reads each Plan's level from its own starting state; it does for none here but the first scenario.
    ...plans.map((row) => ({ kind: 'campaign_plan', id: row.id, ...(row.id === CART && { starting_level: 2 }), title: row.title, summary: row.pitch,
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

// A saved lorebook, which the party step offers beside the characters.
const ROADS = { kind: 'lorebook', id: 'lorebook-roads', name: 'Roads of the vale', entry_count: 3, always_on_count: 1,
  off_count: 0, content_sha256: 'e'.repeat(64) };

// The character the Builder chat saves: the player's own, which the owner lists after the starters.
const WREN = {
  id: 'builder-participant-wren', name: 'Wren', label: 'Wren', kind: 'player_character', reusable: true,
  campaign_ready: true, profile_status: 'authored',
  summary: 'Wren · Half-elf Ranger · Level 1, quiet and sure with a longbow.',
  starter_preview: { authored_profile: 'Wren grew up on the ferry roads.',
    participant: { name: 'Wren', level: 1, classes: [{ id: 'ranger', level: 1 }], abilities: { dexterity: 16 },
      saving_throw_proficiencies: ['dexterity'], skill_proficiencies: ['stealth'] },
    entity_state: { max_hp: 11, armor_class: 14, speed: 35, inventory: ['longbow'], prepared_spells: [] },
    made_of: { max_hp: '10 + Con 1' } },
};

async function openHome(browser, viewport = { width: 1920, height: 1032 },
  options = { [CART]: partyOptions(CART) }, books = []) {
  const page = await browser.newPage({ viewport });
  loadTolerant(page);
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  await page.route('https://sylvia-new-campaign.test/**', async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    const file = path.join(frontend, name);
    if (!file.startsWith(frontend) || !fs.existsSync(file)) return route.abort();
    const body = frontendFile(name, { init: false, expose: { newCampaignTest: ['state', 'wireControls', 'showHome',
      'refreshCampaignIndex'] } });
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
    let draft = 'draft-1';
    const interview = () => `${draft}-interview`;
    // Each session's saved history. The Interview's holds its answers and, last, its current state.
    const answers = [];
    const interviewState = { kind: 'campaign_interview_state', phase: 'draft', construction_revision: 0,
      current_step: 'ruleset', answers: {}, subflows: [] };
    const chats = { 'pc-chat': [] };
    const history = (sessionId) => sessionId === interview()
      ? [...answers, { message_id: `state-${revision}`, sequence: sequence + 1, kind: 'evidence',
        content: { ...interviewState, construction_revision: revision } }]
      : chats[sessionId] || [];
    const sessionFor = (sessionId) => ({ session_id: sessionId, role: sessionId.endsWith('-dm') ? 'dm' : 'builder',
      campaign_id: sessionId === interview() ? draft : null, status: 'active' });
    // A Story longer than any window, as a played campaign's Game Master chat saves it.
    const story = (name) => Array.from({ length: 12 }, (_, index) => ({ message_id: `${name}-${index + 1}`,
      sequence: index + 1, kind: 'canonical_reference', canonical_sequence: index + 1, content: { event_type: 'talk',
        safe_payload: { text: `${name}, part ${index + 1}. `
          + 'The carts roll on and the lanterns swing in the wind along the river road. '.repeat(8) } } }));
    window.addPlayedCampaign = () => {
      chats['played-dm'] = story('Played');
      state.campaigns.push({ campaign_id: 'played', display_name: 'A played campaign', lifecycle: 'active',
        availability: 'available', playable: true, writer: 'dm', revision: 3, turn_id: 'turn-3', turn_status: 'open',
        ruleset_label: 'SRD Lite', campaign_setting_label: 'Severed Lands', session_id: 'played-dm',
        sessions: [{ session_id: 'played-dm', role: 'dm', status: 'active', provider_id: 'synthetic',
          model_id: 'synthetic-model' }] });
    };
    const entry = () => ({ campaign_id: draft, display_name: 'New campaign interview', lifecycle: 'active',
      availability: 'draft', revision: 0, ruleset_label: 'Not selected', campaign_setting_label: 'Not selected',
      sessions: [{ session_id: interview(), role: 'builder', status: 'active' }] });
    let draftEntry = entry();
    // The player leaves this Draft where it is and goes Home; the next New Campaign makes another.
    window.secondDraft = () => {
      draft = 'draft-2';
      draftEntry = entry();
      revision = 0;
      answers.length = 0;
      Object.assign(interviewState, { current_step: 'ruleset', answers: {} });
      showHome();
    };
    window.builderChats = [];
    Object.assign(state, {
      campaigns: [], builderChats: [], campaignIndexStatus: 'ready',
      modelChoices: [{ provider_id: 'synthetic', provider_name: 'Synthetic', model_id: 'synthetic-model',
        model_name: 'Synthetic model', supported_reasoning_efforts: ['high', 'xhigh'],
        reasoning_mode_defaults: { dm: 'high', builder: 'xhigh' } }],
      providerSettings: { default_model: { provider_id: 'synthetic', model_id: 'synthetic-model' } },
      bridge: {
        campaign_index: async () => {
          if (window.indexFails) throw new Error('index unavailable');
          draftEntry.revision = revision;
          return state.campaigns;
        },
        // The owner refuses a revision that is behind the campaign's own.
        archive_campaign: async (_operation, id, expected) => {
          if (window.archiveFails || expected !== revision) throw new Error('Stale revision');
          window.calls.push(['archive', id]);
          draftEntry.lifecycle = 'archived';
        },
        trash_campaign: async () => { draftEntry.lifecycle = 'tombstoned'; },
        purge_campaign: async (_operation, id) => {
          state.campaigns = state.campaigns.filter((campaign) => campaign.campaign_id !== id);
        },
        builder_chat_index: async () => window.builderChats,
        ready_campaign_catalog: async () => [],
        snapshot: async (id) => ({ campaign_id: id, revision, lifecycle: draftEntry.lifecycle, writer: 'builder',
          display_name: draftEntry.display_name }),
        session_context: async (sessionId) => ({ session: sessionFor(sessionId), messages: history(sessionId) }),
        session_history_page: async (sessionId) => {
          const messages = history(sessionId);
          return { messages, latest_sequence: messages.at(-1)?.sequence || 0 };
        },
        create_guided_campaign_draft: async () => {
          state.campaigns.push(draftEntry);
          return { campaign_id: draft, builder_session_id: interview(), construction_revision: 0 };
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
            launch_request: { campaign_id: draft, parent_session_id: interview(),
              session_id: 'pc-chat', purpose: command.purpose } } }];
          window.builderChats = [{ session: sessionFor('pc-chat'), display_name: 'New character · Last Cart Through' }];
          return { status: 'independent', campaign_id: draft, parent_session_id: interview(),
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
          draftEntry.turn_id = 'turn-construction';
          return { campaign_id: draft, builder_session_id: interview() };
        },
        finalize_campaign_construction: async (...args) => {
          window.calls.push(['handoff', args[1], args[2], args[3]?.reasoning_effort]);
          if (!window.opensStory) throw new Error('The scripted owner stops at the handoff');
          chats['begun-dm'] = story('Opening');
          Object.assign(draftEntry, { availability: 'available', playable: true, writer: 'dm', session_id: 'begun-dm',
            sessions: [{ session_id: 'begun-dm', role: 'dm', status: 'active', provider_id: 'synthetic',
              model_id: 'synthetic-model' }] });
          return { handoff: { dm_session_id: 'begun-dm' }, dm_turn_id: 'turn-1', dm_attempt_id: 'attempt-1' };
        },
        start_dm_session: async () => ({}),
      },
    });
    const model = document.getElementById('chat-model-choice');
    model.innerHTML = '<option value="0">Synthetic model</option>';
    model.value = '0';
    wireControls();
    showHome();
  }, { catalog: [...catalog(), ...books], wren: WREN,
    partyOptions: options });
  return { page, errors };
}

const launch = () => chromium.launch({ headless: true, args: ['--disable-gpu'],
  channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });

async function shot(page, name) {
  if (!shots) return;
  fs.mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: path.join(shots, `${name}.png`) });
}

const visible = (page, selector) => page.locator(selector).isVisible();
const saved = (page) => page.evaluate(() => window.saved.slice());
const progress = (page) => page.locator('#construction-progress').innerText();
// Continue, then the next page. The party page keeps Continue disabled until a character is chosen.
async function next(page) {
  const before = await progress(page);
  await page.locator('#construction-next-btn').click();
  await page.waitForFunction((text) => document.getElementById('construction-progress').textContent !== text
    && document.getElementById('construction-status').textContent !== 'Saving…', before);
}

// Two Plans whose casts differ: The Honest Thief has a companion of its own, and Dead Inventory's Player Character is fixed.
const REPAIR = '#construction-party-repair';
function castApart(options) {
  const own = { id: 'cast-vesper', name: 'Vesper Lane', summary: 'A lookout.', campaign_ready: true, reusable: false };
  options['the-honest-thief'] = { ...partyOptions('the-honest-thief'), companions: [own] };
  const lead = { id: 'cast-lead', name: 'Ines Marrow', summary: 'A clerk.', campaign_ready: true, source_ref: { id: 'ines', path: 'ines.json' } };
  options['dead-inventory'] = { ...partyOptions('dead-inventory'), player_archetypes: [lead], starting_party: {
    player_character: { mode: 'fixed', character: lead.source_ref }, required_companions: [], custom_companions: { minimum: 0, maximum: 2 } } };
  return options;
}

for (const viewport of [{ width: 1920, height: 1080 }, { width: 1366, height: 768 }, { width: 390, height: 844 }])
  test(`picking a Plan never warns about a character nobody saved, in a first and a second campaign, at ${viewport.width}x${viewport.height}`,
    { timeout: TEST_TIMEOUT_MS }, async () => {
      const browser = await launch();
      try {
        const { page, errors } = await openHome(browser, viewport, castApart({ [CART]: partyOptions(CART) }));
        const pick = async (id) => {
          await page.locator(`[data-plan-choice="${id}"]`).click();
          await page.waitForFunction((id) => window.newCampaignTest.state.campaignPartyOptions?.template_id === id, id);
        };
        const begin = async () => {
          await page.locator('#home-new-campaign-btn').click();
          await page.locator('#construction-panel:not([hidden])').waitFor();
          await page.waitForFunction(() => document.getElementById('construction-package').value !== '');
          await next(page);
        };
        await begin();
        // A Plan that fixes its own Player Character, then another: the player has chosen nobody.
        await pick('dead-inventory');
        await pick('the-honest-thief');
        assert.equal(await visible(page, REPAIR), false, await page.locator(REPAIR).innerText());
        await next(page);
        await page.locator('#rift-archetype').selectOption('starter-ranger');
        await page.locator('#rift-companions input[type="checkbox"]').first().check();

        // A second campaign starts with no Plan and no party of the first one's.
        await page.evaluate(() => window.secondDraft());
        await begin();
        await shot(page, `second-campaign-${viewport.width}x${viewport.height}`);
        assert.equal(await page.locator('[data-plan-choice][aria-pressed="true"]').count(), 0, 'no Plan is chosen yet');
        await pick(CART);
        await shot(page, `second-campaign-plan-${viewport.width}x${viewport.height}`);
        assert.equal(await visible(page, REPAIR), false, await page.locator(REPAIR).innerText());
        await next(page);
        assert.equal(await page.locator('#rift-archetype').inputValue(), '');
        assert.equal(await page.locator('#rift-companions input:checked').count(), 0);

        // A character picked but not saved, then another adventure: opened again from Home, still nothing to warn about.
        await page.locator('#rift-archetype').selectOption('starter-ranger');
        await page.locator('#construction-back-btn').click();
        await page.waitForFunction(() => document.getElementById('construction-progress').textContent === 'Step 2 of 5');
        await pick('the-honest-thief');
        await next(page);
        await page.evaluate(() => window.newCampaignTest.showHome());
        await page.locator('#campaign-shelves [data-home-campaign-id="draft-2"]').click();
        await page.locator('#construction-panel:not([hidden])').waitFor();
        await page.waitForFunction(() => window.newCampaignTest.state.campaignPartyOptions?.template_id === 'the-honest-thief');
        assert.equal(await progress(page), 'Step 3 of 5');
        assert.equal(await visible(page, REPAIR), false, await page.locator(REPAIR).innerText());
        await page.locator('#construction-back-btn').click();
        await page.waitForFunction(() => document.getElementById('construction-progress').textContent === 'Step 2 of 5');
        await pick(CART);
        await next(page);

        // Negative: a party this campaign did save, and its new Plan doesn't have, still asks to be chosen again.
        await page.locator('#rift-archetype').selectOption('starter-ranger');
        await next(page);
        await page.locator('#construction-back-btn').click();
        await page.waitForFunction(() => document.getElementById('construction-progress').textContent === 'Step 3 of 5');
        await page.locator('#construction-back-btn').click();
        await page.waitForFunction(() => document.getElementById('construction-progress').textContent === 'Step 2 of 5');
        await pick('dead-inventory');
        assert.match(await page.locator(REPAIR).innerText(), /A saved Player Character or companion is unavailable/);
        assert.deepEqual(errors, []);
      } finally {
        await browser.close();
      }
    });

for (const viewport of [{ width: 1920, height: 1080 }, { width: 1366, height: 768 }, { width: 390, height: 844 }])
  test(`the party step says what is still missing, and the draft can be kept or discarded, at ${viewport.width}x${viewport.height}`,
    { timeout: TEST_TIMEOUT_MS }, async () => {
      const browser = await launch();
      const size = `${viewport.width}x${viewport.height}`;
      try {
        const options = partyOptions(CART);
        options.starting_party.custom_companions = { minimum: 1, maximum: 1 };
        const { page, errors } = await openHome(browser, viewport, { [CART]: options });
        await page.locator('#home-new-campaign-btn').click();
        await page.locator('#construction-panel:not([hidden])').waitFor();
        await page.waitForFunction(() => document.getElementById('construction-package').value !== '');
        const needed = page.locator('#construction-party-needed');
        assert.equal(await needed.isVisible(), false, 'nothing is missing before the party step');
        await next(page);
        await page.locator(`[data-plan-choice="${CART}"]`).click();
        await next(page);

        await page.waitForFunction(() => document.getElementById('rift-archetype').options.length > 1);
        const button = page.locator('#construction-next-btn');
        const companions = page.locator('#rift-companions input[type="checkbox"]');
        assert.equal(await needed.innerText(), 'Choose a Player Character and at least one companion to continue.');
        assert.equal(await button.isDisabled(), true);
        await button.scrollIntoViewIfNeeded();
        await shot(page, `party-needed-${size}`);
        // The reason is beside the button, not up at the list.
        const [line, box] = [await needed.boundingBox(), await button.boundingBox()];
        assert.ok(Math.abs(box.y - (line.y + line.height)) < 60, `${JSON.stringify(line)} ${JSON.stringify(box)}`);
        await page.locator('#rift-archetype').selectOption('starter-ranger');
        assert.equal(await needed.innerText(), 'Choose at least one companion to continue.');
        await companions.first().check();
        assert.equal(await needed.isVisible(), false);
        assert.equal(await button.isEnabled(), true);
        await page.locator('#rift-archetype').selectOption('');
        assert.equal(await needed.innerText(), 'Choose a Player Character to continue.');

        // Kept: the button says so, and the draft opens again from Home.
        await page.getByRole('button', { name: 'Keep for later', exact: true }).click();
        await page.locator('#home-view').waitFor();
        await shot(page, `draft-kept-${size}`);
        assert.equal(await page.evaluate(() => window.calls.some(([call]) => call === 'archive')), false);

        // Discarded: a refusal keeps the player where they are and says why, then the draft leaves Home's list.
        await page.locator('#campaign-shelves [data-home-campaign-id="draft-1"]').click();
        await page.locator('#construction-panel:not([hidden])').waitFor();
        await page.waitForFunction(() => document.getElementById('construction-progress').textContent === 'Step 3 of 5');
        const discard = page.getByRole('button', { name: 'Discard draft', exact: true });
        await page.evaluate(() => { window.archiveFails = true; });
        await discard.click();
        await page.waitForFunction(() => /wasn’t discarded/.test(document.getElementById('construction-status').textContent));
        assert.equal(await page.locator('#construction-status').innerText(), 'The draft wasn’t discarded and is still '
          + 'saved. If Builder is working on it, wait or stop it, then press Discard draft again.');
        await shot(page, `draft-not-discarded-${size}`);
        assert.equal(await page.locator('#construction-panel').isVisible(), true);
        await page.evaluate(() => { window.archiveFails = false; });
        await discard.click();
        await page.locator('#home-view').waitFor();
        await page.waitForFunction(() => document.getElementById('archive-action-status').textContent.endsWith('archived.'));
        assert.equal(await page.locator('#campaign-shelves [data-home-campaign-id="draft-1"]').count(), 0);
        assert.equal(await page.locator('#archived-items-count').textContent(), '(1)');
        await shot(page, `draft-discarded-${size}`);
        assert.deepEqual(errors, []);
      } finally {
        await browser.close();
      }
    });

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
      await page.locator(`[data-plan-choice="${CART}"]`).click();
      assert.match(await page.locator('[data-plan-detail]').innerText(), /Your own character/);
      // Its details say the level it is written for. A Plan whose level nobody knows says nothing of one.
      const details = async (id) => {
        await page.locator(`[data-plan-choice="${id}"]`).click();
        return (await page.locator('[data-plan-detail] .plan-browser-meta').first().innerText()).trim();
      };
      assert.equal(await details('hold-the-rope'), 'Combat scenario');
      assert.equal(await details('the-honest-thief'), 'One-shot · Level 2');
      assert.equal(await details('rift-awakening'), 'Flagship · Levels 1–12 (milestones)');
      assert.equal(await details(CART), 'Combat scenario · Level 2');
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
      for (const viewport of [{ width: 1366, height: 768 }, { width: 390, height: 844 }, { width: 1920, height: 1080 }]) {
        await page.setViewportSize(viewport);
        await page.locator('#construction-written-for').scrollIntoViewIfNeeded();
        assert.equal(await page.locator('#construction-written-for').innerText(), 'This adventure is written for level 2 characters.');
        await shot(page, `3-party-${viewport.width}x${viewport.height}`);
      }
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
      assert.match(await page.locator('#construction-review').innerText(), /Player Character: Kest Wren\nCompanions: None\n/);
      assert.match(await page.locator('#construction-review').innerText(),
        /\nPlan: Last Cart Through[^\n]*\nWritten for: level 2\nCampaign: /);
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

test('an adventure for a span of levels says where it starts and ends', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await openHome(browser, undefined, { 'rift-awakening': partyOptions('rift-awakening') });
    await page.locator('#home-new-campaign-btn').click();
    await page.locator('#construction-panel:not([hidden])').waitFor();
    await page.waitForFunction(() => document.getElementById('construction-package').value !== '');
    await next(page);
    await page.locator('[data-plan-choice="rift-awakening"]').click();
    await next(page);
    await page.waitForFunction(() => document.getElementById('rift-archetype').options.length > 1);
    assert.equal(await page.locator('#construction-written-for').innerText(),
      'This adventure takes characters from level 1 to level 12.');
    await page.locator('#rift-archetype').selectOption('starter-ranger');
    await next(page);
    await next(page);
    assert.match(await page.locator('#construction-review').innerText(), /\nWritten for: levels 1 to 12\nCampaign: /);
    await shot(page, '5-review-span');
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
});

// The form stands in the Story's place, and none of it is a newest reply.
for (const viewport of [{ width: 1920, height: 1080 }, { width: 1366, height: 768 }, { width: 390, height: 844 }])
  test(`a step taller than the window scrolls as a form, with no Jump to latest over it, at ${viewport.width}x${viewport.height}`,
    { timeout: TEST_TIMEOUT_MS }, async () => {
      const browser = await launch();
      try {
        const { page, errors } = await openHome(browser, viewport);
        const form = () => page.evaluate(() => {
          const story = document.getElementById('chronology');
          const heading = story.querySelector('.construction-fields:not([hidden]) > strong').getBoundingClientRect();
          const view = story.getBoundingClientRect();
          return { top: Math.round(story.scrollTop), left: Math.round(story.scrollHeight - story.scrollTop - story.clientHeight),
            heading: heading.top >= view.top && heading.bottom <= view.bottom,
            jump: document.getElementById('story-jump-btn').getClientRects().length > 0 };
        });
        // Scroll as a player does, and wait until the page has answered it.
        const wheel = async (distance) => {
          await page.locator('#chronology').hover({ position: { x: 12, y: 12 } });
          const { top } = await form();
          await page.mouse.wheel(0, distance);
          await page.waitForFunction((from) => document.getElementById('chronology').scrollTop !== from, top);
          await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
        };
        await page.locator('#home-new-campaign-btn').click();
        await page.locator('#construction-panel:not([hidden])').waitFor();
        await page.waitForFunction(() => document.getElementById('construction-package').value !== '');
        await next(page);
        await page.locator(`[data-plan-choice="${CART}"]`).click();
        for (const step of ['Step 2 of 5', 'Step 3 of 5']) {
          assert.equal(await progress(page), step);
          if (step === 'Step 3 of 5') {
            await page.waitForFunction(() => document.getElementById('rift-archetype').options.length > 1);
            assert.ok((await form()).heading, `the party step opens at its heading: ${JSON.stringify(await form())}`);
          }
          await page.evaluate(() => { document.getElementById('chronology').scrollTop = 0; });
          await wheel(60);
          const after = await form();
          assert.ok(after.left > 48, `${step} is taller than the window: ${JSON.stringify(after)}`);
          assert.equal(after.jump, false, `${step}: ${JSON.stringify(after)}`);
          if (step === 'Step 2 of 5') await next(page);
        }
        // Scrolled to its end, the form stays where the player put it when its own content changes.
        await wheel(5000);
        await wheel(-120);
        const { top } = await form();
        await page.locator('#rift-archetype').evaluate((select) => {
          select.value = 'starter-ranger';
          select.dispatchEvent(new Event('change', { bubbles: true }));
        });
        await page.locator('#starter-character-preview').waitFor();
        assert.equal((await form()).jump, false);
        assert.ok((await form()).left > 120, `the form isn't pulled to its end (it was at ${top}): ${JSON.stringify(await form())}`);
        assert.deepEqual(errors, []);
      } finally {
        await browser.close();
      }
    });

for (const viewport of [{ width: 1920, height: 1080 }, { width: 1366, height: 768 }, { width: 390, height: 844 }])
  test(`Keep for later brings back what was typed and not saved, at ${viewport.width}x${viewport.height}`,
    { timeout: TEST_TIMEOUT_MS }, async () => {
      const browser = await launch();
      try {
        const { page, errors } = await openHome(browser, viewport);
        const size = `${viewport.width}x${viewport.height}`;
        const keep = page.getByRole('button', { name: 'Keep for later', exact: true });
        const step = (number) => page.waitForFunction((text) =>
          document.getElementById('construction-progress').textContent === text, `Step ${number} of 5`);
        const reopen = async (number) => {
          await page.locator('#home-view').waitFor();
          await page.locator('#campaign-shelves [data-home-campaign-id="draft-1"]').click();
          await page.locator('#construction-panel:not([hidden])').waitFor();
          await step(number);
        };
        const typed = async () => [await page.locator('#construction-boundaries').inputValue(),
          await page.locator('#construction-preferences').inputValue(), await page.locator('#construction-premise').inputValue()];
        await page.locator('#home-new-campaign-btn').click();
        await page.locator('#construction-panel:not([hidden])').waitFor();
        await page.waitForFunction(() => document.getElementById('construction-package').value !== '');
        await next(page);

        // The adventure and a name of the player's own.
        await page.locator(`[data-plan-choice="${CART}"]`).click();
        await page.locator('#construction-name').fill('The long road');
        await keep.click();
        await reopen(2);
        assert.equal(await page.locator('#construction-template').inputValue(), CART);
        assert.equal(await page.locator('#construction-name').inputValue(), 'The long road');
        await next(page);
        await page.waitForFunction(() => document.getElementById('rift-archetype').options.length > 1);
        await page.locator('#rift-archetype').selectOption('starter-ranger');
        await next(page);

        // Boundaries, preferences and requests; nothing of the page was saved with Continue.
        const words = ['No spiders', 'Quick pacing', 'Start at the ferry'];
        await page.locator('#construction-boundaries').fill(words[0]);
        await page.locator('#construction-preferences').fill(words[1]);
        await page.locator('#construction-no-requests').uncheck();
        await page.locator('#construction-premise').fill(words[2]);
        // A page that can't be kept stays open, says so, and still holds the words.
        await page.evaluate(() => {
          window.keepsNothing = Storage.prototype.setItem;
          Storage.prototype.setItem = () => { throw new Error('full'); };
        });
        await keep.click();
        assert.equal(await page.locator('#construction-status').innerText(),
          'What you typed on this page couldn’t be kept, so the page is still open. Press Continue to save it.');
        assert.deepEqual(await typed(), words);
        await shot(page, `not-kept-${size}`);
        await page.evaluate(() => { Storage.prototype.setItem = window.keepsNothing; });
        await keep.click();
        await reopen(4);
        assert.deepEqual(await typed(), words);
        assert.equal(await page.locator('#construction-no-requests').isChecked(), false);
        await shot(page, `kept-words-${size}`);

        // Typed on this page, then Back, then kept from the party step: still there, after a restart of the page's own state.
        await page.locator('#construction-back-btn').click();
        await step(3);
        await keep.click();
        await page.evaluate(() => {
          for (const id of ['construction-boundaries', 'construction-preferences', 'construction-premise'])
            document.getElementById(id).value = '';
        });
        await reopen(3);
        assert.equal(await page.locator('#rift-archetype').inputValue(), 'starter-ranger');
        await next(page);
        assert.deepEqual(await typed(), words);

        // Negative: what Continue saved is not replaced by what was kept before it.
        await page.locator('#construction-boundaries').fill('No spiders or snakes');
        await page.locator('#construction-no-requests').check();
        await next(page);
        await step(5);
        await page.evaluate(() => window.newCampaignTest.showHome());
        await reopen(5);
        assert.match(await page.locator('#construction-review').innerText(),
          /Campaign: The long road\n[^]*Boundaries: No spiders or snakes\nPreferences: Quick pacing\nSpecific requests: No additional requests/);
        // Negative: another new campaign starts empty.
        await page.evaluate(() => window.secondDraft());
        await page.locator('#home-new-campaign-btn').click();
        await page.locator('#construction-panel:not([hidden])').waitFor();
        assert.deepEqual(await typed(), ['', '', '']);
        assert.deepEqual(errors, []);
      } finally {
        await browser.close();
      }
    });

for (const viewport of [{ width: 1920, height: 1080 }, { width: 1366, height: 768 }, { width: 390, height: 844 }])
  test(`Keep for later keeps every step's choices, from whichever step it is pressed, at ${viewport.width}x${viewport.height}`,
    { timeout: TEST_TIMEOUT_MS }, async () => {
      const browser = await launch();
      try {
        const THIEF = 'the-honest-thief';
        const { page, errors } = await openHome(browser, viewport,
          { [CART]: partyOptions(CART), [THIEF]: partyOptions(THIEF) }, [ROADS]);
        const step = (number) => page.waitForFunction((text) =>
          document.getElementById('construction-progress').textContent === text, `Step ${number} of 5`);
        const back = async (number) => {
          await page.locator('#construction-back-btn').click();
          await step(number);
        };
        const keepAndReopen = async (number) => {
          await page.getByRole('button', { name: 'Keep for later', exact: true }).click();
          await page.locator('#home-view').waitFor();
          await page.locator('#campaign-shelves [data-home-campaign-id="draft-1"]').click();
          await page.locator('#construction-panel:not([hidden])').waitFor();
          await step(number);
        };
        const adventure = async () => [await page.locator('#construction-template').inputValue(),
          await page.locator('#construction-name').inputValue()];
        const party = () => page.evaluate(() => [document.getElementById('rift-archetype').value,
          ...[...document.querySelectorAll('#rift-companions input:checked, #campaign-lorebook-choices input:checked')]
            .map((input) => input.value)]);
        const listed = () => page.waitForFunction(() => document.getElementById('rift-archetype').options.length > 1);
        const companion = (id) => page.locator(`#rift-companions input[value="starter-companion-${id}"]`);
        const lorebook = page.locator('#campaign-lorebook-choices input');
        const warned = () => visible(page, REPAIR);
        await page.locator('#home-new-campaign-btn').click();
        await page.locator('#construction-panel:not([hidden])').waitFor();
        await page.waitForFunction(() => document.getElementById('construction-package').value !== '');
        await next(page);

        // An adventure and a name chosen on step 2, and the draft left from step 1.
        await page.locator(`[data-plan-choice="${CART}"]`).click();
        await page.locator('#construction-name').fill('The long road');
        await back(1);
        await keepAndReopen(1);
        await next(page);
        assert.deepEqual(await adventure(), [CART, 'The long road']);

        // A party saved once and then changed: the change comes back, from its own step and from an earlier one.
        await next(page);
        await listed();
        await page.locator('#rift-archetype').selectOption('starter-ranger');
        await companion('wizard').check();
        await next(page);
        await back(3);
        await page.locator('#rift-archetype').selectOption('starter-bard');
        await companion('wizard').uncheck();
        await companion('cleric').check();
        await lorebook.check();
        const changed = ['starter-bard', 'starter-companion-cleric', 'book:lorebook-roads'];
        await keepAndReopen(3);
        await listed();
        assert.deepEqual(await party(), changed);
        assert.equal(await warned(), false);
        await shot(page, `changed-party-kept-${viewport.width}x${viewport.height}`);
        await back(2);
        await keepAndReopen(2);
        await next(page);
        await listed();
        assert.deepEqual(await party(), changed);
        await next(page);
        await step(4);
        await back(3);

        // Another adventure after the party was saved: it comes back with its name and that party, and no warning.
        await back(2);
        await page.locator(`[data-plan-choice="${THIEF}"]`).click();
        await page.locator('#construction-name').fill('The other road');
        await page.waitForFunction((id) => {
          const { state } = window.newCampaignTest;
          return state.campaignPartyOptionsStatus === 'ready' && state.campaignPartyOptions?.template_id === id;
        }, THIEF);
        await back(1);
        await keepAndReopen(1);
        await next(page);
        assert.deepEqual(await adventure(), [THIEF, 'The other road']);
        assert.deepEqual(await party(), changed);
        assert.equal(await page.evaluate(() => window.newCampaignTest.state.campaignPartyRepair), null);

        // Negative: the saved answers are still what the draft has until Continue.
        assert.equal(await page.evaluate(() =>
          window.newCampaignTest.state.constructionAnswers.plan.value.plan_id), CART);
        assert.deepEqual(errors, []);
      } finally {
        await browser.close();
      }
    });

test('what was kept of a draft goes when the draft is deleted for good, and an archived or trashed draft keeps it',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await launch();
    try {
      const { page, errors } = await openHome(browser, { width: 1366, height: 768 });
      const kept = () => page.evaluate(() =>
        Object.keys(JSON.parse(localStorage.getItem('sylvia-gm-unsaved-construction-v1') || '{}')).sort());
      const reread = () => page.evaluate(() => window.newCampaignTest.refreshCampaignIndex());
      const words = page.locator('#construction-name');
      const begin = async () => {
        await page.locator('#home-new-campaign-btn').click();
        await page.locator('#construction-panel:not([hidden])').waitFor();
        await page.waitForFunction(() => document.getElementById('construction-package').value !== '');
        await next(page);
        await page.locator(`[data-plan-choice="${CART}"]`).click();
      };
      const reopen = async (draft) => {
        await page.locator(`#campaign-shelves [data-home-campaign-id="${draft}"]`).click();
        await page.locator('#construction-panel:not([hidden])').waitFor();
        await page.waitForFunction(() => document.getElementById('construction-progress').textContent === 'Step 2 of 5');
      };
      const keep = () => page.getByRole('button', { name: 'Keep for later', exact: true }).click();
      const lifecycle = async (value) => {
        await page.evaluate((value) => { window.newCampaignTest.state.campaigns.find(
          (campaign) => campaign.campaign_id === 'draft-1').lifecycle = value; }, value);
        await reread();
      };
      await begin();
      await words.fill('The long road');
      await keep();
      assert.deepEqual(await kept(), ['draft-1']);

      // Archived, in Trash, or in a list that can't be read: the draft can come back, and so can its words.
      for (const value of ['archived', 'tombstoned', 'active']) {
        await lifecycle(value);
        assert.deepEqual(await kept(), ['draft-1'], value);
      }
      await page.evaluate(() => { window.indexFails = true; });
      await reread();
      assert.deepEqual(await kept(), ['draft-1'], 'the list could not be read');
      await page.evaluate(() => { window.indexFails = false; });
      await reread();
      await reopen('draft-1');
      assert.equal(await words.inputValue(), 'The long road');

      // Deleted for good from Settings while its form stands in Story: nothing of it stays, and another draft's words do.
      await keep();
      await page.evaluate(() => {
        const key = 'sylvia-gm-unsaved-construction-v1';
        const all = JSON.parse(localStorage.getItem(key));
        localStorage.setItem(key, JSON.stringify({ ...all, 'draft-2': { ...all['draft-1'], revision: 0 } }));
        const { state } = window.newCampaignTest;
        state.campaigns.push({ ...state.campaigns[0], campaign_id: 'draft-2', sessions: [] });
      });
      await reopen('draft-1');
      await page.locator('#open-settings-btn').click();
      await page.locator('#settings-tab-campaign-data').click();
      await page.locator('#trash-campaign-btn').click();
      await page.waitForFunction(() => !document.getElementById('purge-campaign-btn').disabled);
      assert.deepEqual(await kept(), ['draft-1', 'draft-2'], 'a draft in Trash can be restored');
      await page.locator('#purge-campaign-btn').click();
      await page.locator('.ask-dialog input').fill('DELETE');
      await page.locator('.ask-dialog button[value="confirm"]').click();
      await page.waitForFunction(() =>
        document.getElementById('campaign-deletion-status').textContent === 'Campaign permanently deleted');
      assert.deepEqual(await kept(), ['draft-2']);
      await page.locator('#close-settings-btn').click();
      await page.evaluate(() => window.newCampaignTest.showHome());
      assert.deepEqual(await kept(), ['draft-2'], 'leaving the deleted draft keeps nothing of it again');

      // Gone from the list by another way.
      await page.evaluate(() => { window.newCampaignTest.state.campaigns.length = 0; });
      await reread();
      assert.equal(await page.evaluate(() => localStorage.getItem('sylvia-gm-unsaved-construction-v1')), null);

      // The form itself outlives the draft that was deleted in it.
      await page.evaluate(() => window.secondDraft());
      await begin();
      assert.equal(await words.inputValue(), 'Last Cart Through');
      assert.deepEqual(errors, []);
    } finally {
      await browser.close();
    }
  });

test('a pick low on the party step leaves the page where the player scrolled it, at 390x844',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await launch();
    try {
      const { page, errors } = await openHome(browser, { width: 390, height: 844 }, { [CART]: partyOptions(CART) }, [ROADS]);
      await page.locator('#home-new-campaign-btn').click();
      await page.locator('#construction-panel:not([hidden])').waitFor();
      await page.waitForFunction(() => document.getElementById('construction-package').value !== '');
      await next(page);
      await page.locator(`[data-plan-choice="${CART}"]`).click();
      await next(page);
      await page.waitForFunction(() => document.getElementById('rift-archetype').options.length > 1);
      await page.locator('#rift-archetype').selectOption('starter-ranger');
      const place = (row) => row.evaluate((element) => ({ row: Math.round(element.getBoundingClientRect().top),
        story: Math.round(document.getElementById('chronology').scrollTop) }));
      // Brought into the middle of the window first, so the click itself has nothing to scroll.
      const pick = async (row) => {
        await row.evaluate((element) => element.scrollIntoView({ block: 'center' }));
        const before = await place(row);
        assert.ok(before.story > 100, `the page is scrolled: ${JSON.stringify(before)}`);
        await row.click();
        await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
        assert.equal(await row.locator('input').isChecked(), true);
        assert.deepEqual(await place(row), before);
      };
      // By their own names: a full party disables the rest of the list.
      const offered = await page.locator('#rift-companions input:not([disabled])').evaluateAll(
        (inputs) => inputs.map((input) => input.id));
      for (const id of [offered[3], offered[6]]) await pick(page.locator(`#rift-companions label[for="${id}"]`));
      await pick(page.locator('#campaign-lorebook-choices label').first());
      await shot(page, 'party-picks-stay-390x844');
      assert.deepEqual(errors, []);
    } finally {
      await browser.close();
    }
  });

for (const viewport of [{ width: 960, height: 640 }, { width: 420, height: 800 }])
  test(`every page of the form opens at its top in a short window, at ${viewport.width}x${viewport.height}`,
    { timeout: TEST_TIMEOUT_MS }, async () => {
      const browser = await launch();
      try {
        const { page, errors } = await openHome(browser, viewport);
        const tall = [];
        const atTop = async (number) => {
          await page.waitForFunction((text) => document.getElementById('construction-progress').textContent === text,
            `Step ${number} of 5`);
          const seen = await page.evaluate(() => {
            const story = document.getElementById('chronology');
            const box = story.getBoundingClientRect();
            const progress = document.getElementById('construction-progress').getBoundingClientRect();
            return { scrolled: story.scrollTop, room: story.scrollHeight - story.clientHeight,
              progress: progress.top >= box.top && progress.bottom <= box.bottom };
          });
          assert.ok(seen.scrolled <= 1 && seen.progress, `page ${number} opens at its top: ${JSON.stringify(seen)}`);
          // A page that fits the window would open at its top whatever the page before it left behind.
          tall.push(seen.room > 1);
          assert.equal(await page.locator('#story-jump-btn').isVisible(), false);
        };
        await page.locator('#home-new-campaign-btn').click();
        await page.locator('#construction-panel:not([hidden])').waitFor();
        await page.waitForFunction(() => document.getElementById('construction-package').value !== '');
        await atTop(1);
        await next(page);
        await atTop(2);
        await page.locator(`[data-plan-choice="${CART}"]`).click();
        await next(page);
        await page.waitForFunction(() => document.getElementById('rift-archetype').options.length > 1);
        await atTop(3);
        await page.locator('#rift-archetype').selectOption('starter-ranger');
        await next(page);
        await atTop(4);
        await next(page);
        await atTop(5);
        assert.ok(tall.slice(0, -1).some(Boolean), 'a page the next one follows is taller than the window');
        assert.deepEqual(errors, []);
      } finally {
        await browser.close();
      }
    });

// Story takes its place back however the form is left: scrolled away from, it offers its newest reply.
for (const viewport of [{ width: 1920, height: 1080 }, { width: 1366, height: 768 }, { width: 390, height: 844 }])
  test(`a Story opened after the form follows and jumps to its newest reply, at ${viewport.width}x${viewport.height}`,
    { timeout: TEST_TIMEOUT_MS }, async () => {
      const browser = await launch();
      try {
        const { page, errors } = await openHome(browser, viewport);
        const size = `${viewport.width}x${viewport.height}`;
        await page.evaluate(() => { window.opensStory = true; window.addPlayedCampaign(); window.newCampaignTest.showHome(); });
        const jump = page.locator('#story-jump-btn');
        const atLatest = () => page.waitForFunction(() => {
          const story = document.getElementById('chronology');
          return story.scrollHeight - story.scrollTop - story.clientHeight < 2;
        });
        const readsBack = async (name) => {
          await page.waitForFunction((name) => document.getElementById('chronology').textContent
            .includes(`${name}, part 12.`), name);
          assert.equal(await page.locator('#construction-panel').isVisible(), false);
          await atLatest();
          assert.equal(await jump.isVisible(), false, `${name}: nothing to jump to at the newest reply`);
          await page.locator('#chronology').hover();
          await page.mouse.wheel(0, -900);
          await jump.waitFor({ state: 'visible' });
          await shot(page, `story-after-form-${name.toLowerCase()}-${size}`);
          await jump.click();
          await atLatest();
          await jump.waitFor({ state: 'hidden' });
        };
        const form = async () => {
          await page.locator('#home-new-campaign-btn').click();
          await page.locator('#construction-panel:not([hidden])').waitFor();
          await page.waitForFunction(() => document.getElementById('construction-package').value !== '');
        };
        // Kept for later, then a played campaign from Home.
        await form();
        await page.getByRole('button', { name: 'Keep for later', exact: true }).click();
        await page.locator('#campaign-shelves [data-home-campaign-id="played"]').click();
        await readsBack('Played');
        // Straight from the form's last step into the Story it begins.
        await page.evaluate(() => window.secondDraft());
        await form();
        await next(page);
        await page.locator(`[data-plan-choice="${CART}"]`).click();
        await next(page);
        await page.waitForFunction(() => document.getElementById('rift-archetype').options.length > 1);
        await page.locator('#rift-archetype').selectOption('starter-ranger');
        await next(page);
        await next(page);
        await page.locator('#begin-construction-btn').click();
        await page.locator('#chat-start-confirm').click();
        await readsBack('Opening');
        // A form left hidden in Story's place would not count as one either.
        await page.evaluate(() => {
          const left = document.createElement('div');
          left.dataset.storyForm = '';
          left.hidden = true;
          document.getElementById('chronology').append(left);
        });
        await page.locator('#chronology').hover();
        await page.mouse.wheel(0, -900);
        await jump.waitFor({ state: 'visible' });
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
    await page.locator(`[data-plan-choice="${CART}"]`).click();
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

test('a character made in Builder from the party step comes back chosen and previewed, and Begin asks for no second model',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await launch();
    try {
      const { page, errors } = await openHome(browser);
      await page.locator('#home-new-campaign-btn').click();
      await page.locator('#construction-panel:not([hidden])').waitFor();
      await page.waitForFunction(() => document.getElementById('construction-package').value !== '');
      await next(page);
      await page.locator(`[data-plan-choice="${CART}"]`).click();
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
      assert.equal(await page.locator('#starter-character-stats').innerText(), 'HP 11 (10 + Con 1) · AC 14 · Speed 35 ft');
      assert.equal(await visible(page, '#starter-edit-copy'), false, 'only the built-ins offer Edit a copy');
      assert.match(await page.locator('#construction-status').innerText(), /Wren is in your party/);
      // Kest Wren's companion form stays available; choose two companions.
      const companions = page.locator('#rift-companions input[type="checkbox"]:not([disabled])');
      await companions.nth(0).check();
      await companions.nth(1).check();
      const chosen = await page.locator('#rift-companions label:has(input:checked) > strong').allInnerTexts();
      await shot(page, 'b5-party-after-builder');
      await next(page);
      await next(page);
      assert.equal(await progress(page), 'Step 5 of 5');
      // At every size the last step names who comes along, whole in its box.
      assert.equal(chosen.length, 2);
      for (const viewport of [{ width: 1366, height: 768 }, { width: 390, height: 844 }, { width: 1920, height: 1080 }]) {
        await page.setViewportSize(viewport);
        const review = page.locator('#construction-review');
        assert.ok((await review.innerText()).includes(`Player Character: Wren\nCompanions: ${chosen.join(', ')}\n`),
          await review.innerText());
        assert.equal(await review.evaluate((box) => box.scrollWidth <= box.clientWidth), true);
        await review.scrollIntoViewIfNeeded();
        await shot(page, `b6-review-${viewport.width}x${viewport.height}`);
      }

      // Ready to Begin uses the choice made for Builder: no second dialog.
      await page.locator('#begin-construction-btn').click();
      await page.waitForFunction(() => window.calls.some((call) => call[0] === 'handoff'));
      assert.equal(await page.locator('#chat-start-dialog[open]').count(), 0);
      const calls = await page.evaluate(() => window.calls.filter((call) => ['start', 'handoff'].includes(call[0])));
      assert.equal(calls[0][1], 'builder-participant-wren');
      assert.equal(calls[0][2].length, 2);
      assert.deepEqual(calls[1], ['handoff', 'synthetic', 'synthetic-model', 'mode_default']);

      // The campaign is made but its Game Master didn't start: there is no draft to discard, now or reopened.
      const [keep, discard] = [page.locator('#cancel-construction-btn'), page.locator('#discard-construction-btn')];
      await page.waitForFunction(() => /Game Master could not start/.test(
        document.getElementById('construction-status').textContent));
      assert.deepEqual([await keep.isVisible(), await discard.isVisible()], [true, false]);
      await shot(page, 'b7-made-not-begun');
      await keep.click();
      await page.locator('#campaign-shelves [data-home-campaign-id="draft-1"]').click();
      await page.locator('#construction-panel:not([hidden])').waitFor();
      assert.deepEqual([await keep.isVisible(), await discard.isVisible()], [true, false]);
      // Negative: the next campaign is a draft again.
      await page.evaluate(() => window.secondDraft());
      await page.locator('#home-new-campaign-btn').click();
      await page.locator('#construction-panel:not([hidden])').waitFor();
      assert.equal(await discard.isVisible(), true);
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
/** Home with these Plans beside the ready campaigns, each with its party's choices. */
const openWith = (browser, plans, viewport) => openHome(browser, viewport,
  Object.fromEntries([...catalog(), ...plans].map(({ id }) => [id, partyOptions(id)])), plans);
const offered = (page) => page.locator('#home-starters h3').allInnerTexts();

test('a new player starts the adventure Home offers without writing anything', { timeout: TEST_TIMEOUT_MS }, async () => {
  const browser = await launch();
  try {
    const { page, errors } = await openWith(browser, [LANTERN]);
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

test('a new player who discards the first draft is offered the adventure again, and one who keeps it is not',
  { timeout: TEST_TIMEOUT_MS }, async () => {
    const browser = await launch();
    try {
      const { page, errors } = await openWith(browser, [LANTERN]);
      const start = async () => {
        await page.locator('#home-starters button').click();
        await page.locator('#construction-panel:not([hidden])').waitFor();
        await page.waitForFunction(() => document.getElementById('construction-template').value === 'lantern-errand');
      };
      await start();
      await page.getByRole('button', { name: 'Discard draft', exact: true }).click();
      await page.locator('#home-starters:not([hidden])').waitFor();
      assert.deepEqual(await offered(page), ['The Lantern Errand']);
      await shot(page, 'starter-after-discard');

      // Kept, the draft is the player's campaign: Home shows that, and it opens on the same adventure.
      await page.evaluate(() => window.secondDraft());
      await page.locator('#home-starters:not([hidden])').waitFor();
      await start();
      await page.getByRole('button', { name: 'Keep for later', exact: true }).click();
      await page.waitForFunction(() => document.getElementById('home-starters').hidden);
      await page.locator('#campaign-shelves [data-home-campaign-id="draft-2"]').click();
      await page.locator('#construction-panel:not([hidden])').waitFor();
      await page.waitForFunction(() => document.getElementById('construction-template').value === 'lantern-errand');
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
    const { page, errors } = await openWith(browser, [own('one'), own('two'), own('three'), LANTERN]);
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
    const { page, errors } = await openWith(browser, [
      starterPlan('imported', '<i>Imported</i>', markup, { reusable: true }),
      starterPlan('long', 'L'.repeat(160), longest, { reusable: true })], { width: 360, height: 740 });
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
    const { page, errors } = await openWith(browser, [
      starterPlan('tale', 'A Quiet Tale', 'Talk to one old friend.', { reusable: true, ruleset: null,
        campaign_setting: null })]);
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
    const { page, errors } = await openWith(browser, [LANTERN]);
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
