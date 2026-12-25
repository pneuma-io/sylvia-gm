// One-prompt No Ruleset campaigns: the prompt box on a new No Ruleset Interview, the build
// screen while Builder works, the setup Builder proposes, and Begin answering the rest of the
// Interview through its ordinary steps. The owner is a scripted bridge.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright');
const { APP_PARTS, frontendFile } = require('./frontend_sources.cjs');

const ORIGIN = 'https://sylvia-one-prompt.test';

async function openPage(browser) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
  await page.route(`${ORIGIN}/**`, async (route) => {
    const name = new URL(route.request().url()).pathname.slice(1) || 'app.html';
    if (!['app.html', ...APP_PARTS, 'app.css', 'panel-workspace.js', 'shot-playback.js', 'panel-host.js',
      'assets/sylvia-portrait.png'].includes(name)) return route.abort();
    const body = frontendFile(name, {
      init: false,
      expose: { onePromptTest: ['state', 'wireControls', 'showConstructionStepId'] },
      // The chat-start dialogs are their own tests; here each start is answered by the test.
      patches: [
        ["await chooseChatStart({\n      role: 'builder', title: 'Start Builder', action: 'Build my campaign'",
          "await window.testChatStart({\n      role: 'builder', title: 'Start Builder', action: 'Build my campaign'"],
        ['const gameMasterStart = newCampaignChatStart(state.constructionDraftId) || (await chooseChatStart({',
          'const gameMasterStart = newCampaignChatStart(state.constructionDraftId) || (await window.testChatStart({'],
      ],
    });
    await route.fulfill({ body, contentType: name.endsWith('.js') ? 'text/javascript'
      : name.endsWith('.css') ? 'text/css' : name.endsWith('.png') ? 'image/png' : 'text/html' });
  });
  await page.goto(`${ORIGIN}/`);
  return page;
}

const card = (name, summary) => ({ format_id: 'sylvia-gm-character-profile', format_version: 2, name, summary,
  identity: { pronouns: 'they/them' }, biography: { history: `${name} arrived last spring.` } });
const PROPOSAL = {
  format: 'sylvia-gm-one-prompt-proposal', version: 1, name: 'Harbour Lights',
  pitch: 'The lighthouse at Gull Point has gone dark and a boat is missing.',
  content_notes: ['drowning', 'missing people'],
  player_character: card('Mara Venn', "A lighthouse keeper's apprentice."),
  alternatives: [card('Ren Calloway', 'A travelling net-mender.')],
  companions: [card('Pell Arden', 'A ferry pilot.')],
};

// The scripted owner: the Interview's step order, the Plan chat's launch and start, the build
// status (researching until the test proposes), card adoption, and a Start the test declines.
function installBridge(page, proposal) {
  return page.evaluate((proposal) => {
    const { state, wireControls } = window.onePromptTest;
    wireControls();
    document.getElementById('connecting-overlay').style.display = 'none';
    document.getElementById('session-frame').style.display = 'flex';
    const order = ['ruleset', 'plan', 'name', 'participants', 'boundaries_preferences', 'specific_requests', 'review'];
    window.calls = [];
    window.build = { proposal: null, turn: null };
    let finishTurn;
    window.testChatStart = async (options) => {
      window.calls.push(['chat_start', options.role]);
      // The Game Master's start is declined: Begin stops before the handoff, as a player can.
      return options.role === 'builder' ? { provider_id: 'standin', model_id: 'standin-narrator' } : null;
    };
    let revision = 0;
    state.bridge = {
      campaign_creation_catalog: async () => [
        { kind: 'character_profile', id: 'card-ada', name: 'Ada Stone', summary: 'An old friend.' },
        ...Object.values(window.adopted || {}).map((id) => ({ kind: 'character_profile', id, name: id })),
      ],
      campaign_index: async () => [], builder_chat_index: async () => [],
      advance_guided_campaign_draft: async (command) => {
        window.calls.push(['advance', command.current_step, command.answer]);
        revision += 1;
        return { construction_revision: revision, current_step: order[order.indexOf(command.current_step) + 1],
          answer_message_id: `answer-${revision}` };
      },
      start_guided_creation_subflow: async (command) => {
        window.calls.push(['launch', command.purpose, command.expected_construction_revision, command.one_prompt]);
        return { status: 'independent', campaign_id: command.campaign_id, child_session_id: 'chat-1',
          construction_revision: revision };
      },
      submit_session_input: (command) => {
        window.calls.push(['submit', command.session_id, command.builder_start]);
        window.build.turn = { attempt_id: command.attempt_id, status: 'running' };
        return new Promise((resolve) => { finishTurn = () => resolve({ status: 'completed' }); });
      },
      one_prompt_build_status: async () => ({
        campaign_id: 'draft-1', session_id: 'chat-1', one_prompt: true,
        stage: window.build.proposal ? 'proposed' : 'researching', sources: 4, world_entities: 12, world_notes: 3,
        acts: 0, proposal: window.build.proposal, turn: window.build.turn,
      }),
      adopt_proposed_characters: async (command) => {
        window.calls.push(['adopt', command.choices]);
        window.adopted = Object.fromEntries(command.choices.map((choice) => [choice, `card-${choice.replace('/', '-')}`]));
        return { adopted: command.choices.map((choice) => ({ choice, artifact_id: window.adopted[choice] })) };
      },
      start_guided_campaign: async () => { throw new Error('Begin must stop at the declined Game Master start'); },
    };
    window.finishBuild = () => {
      window.build.proposal = proposal;
      window.build.turn = { ...window.build.turn, status: 'completed' };
      finishTurn();
    };
    state.view = 'session';
    state.activeCampaignId = 'draft-1';
    state.constructionDraftId = 'draft-1';
    state.activeSessionId = 'interview-1';
    state.activeSessionRole = 'builder';
    state.constructionRevision = 0;
    state.constructionAnswers = {};
    // The Interview has loaded the library: one character card of the player's own.
    state.campaignCreationCatalog = [
      { kind: 'character_profile', id: 'card-ada', name: 'Ada Stone', summary: 'An old friend.' }];
    state.modelChoices = [{ provider_id: 'standin', model_id: 'standin-narrator', display_name: 'Stand-in' }];
    const model = document.getElementById('chat-model-choice');
    model.innerHTML = '<option value="0">Stand-in</option>';
    model.value = '0';
    // An Interview shows its panel in the conversation area, as showConstructionPanel puts it.
    const panel = document.getElementById('construction-panel');
    document.getElementById('chronology').appendChild(panel);
    panel.classList.add('guided-construction');
    panel.hidden = false;
    window.onePromptTest.showConstructionStepId('ruleset');
  }, proposal);
}

async function shoot(page, name) {
  const output = process.env.SYLVIA_QA_SCREENSHOTS;
  if (!output) return;
  fs.mkdirSync(output, { recursive: true });
  // Tall enough that the whole panel is above the composer.
  await page.setViewportSize({ width: 1280, height: 1800 });
  for (const theme of ['slate', 'sylvia', 'sylvia-dark']) {
    await page.evaluate((theme) => { document.body.setAttribute('data-theme', theme); }, theme);
    await page.locator('#construction-panel').screenshot({ path: path.join(output, `one-prompt-${name}-${theme}.png`) });
  }
  await page.evaluate(() => { document.body.removeAttribute('data-theme'); });
  await page.setViewportSize({ width: 1280, height: 900 });
}

test('one prompt builds the campaign, then Begin answers the Interview from the proposed setup', async () => {
  const browser = await chromium.launch({ headless: true, args: ['--disable-gpu'],
    channel: process.env.SYLVIA_TEST_BROWSER_CHANNEL || (process.platform === 'win32' ? 'msedge' : undefined) });
  try {
    const page = await openPage(browser);
    await installBridge(page, PROPOSAL);
    // Screen 1: the prompt box on a new No Ruleset Interview.
    assert.equal(await page.locator('#one-prompt-start').isVisible(), true);
    await page.locator('#one-prompt-text').fill('Make me a harbour mystery where the lighthouse has gone dark.');
    await shoot(page, 'prompt');
    await page.locator('#one-prompt-build-btn').click();
    // Screen 2: the Ruleset step is answered, the Plan chat launched with the prompt and started.
    await page.waitForFunction(() => window.calls.some(([kind]) => kind === 'submit'));
    const calls = await page.evaluate(() => window.calls);
    assert.deepEqual(calls.slice(0, 4), [
      ['chat_start', 'builder'],
      ['advance', 'ruleset', { candidate_id: null, setup: 'structured' }],
      ['launch', 'plan', 1, { text: 'Make me a harbour mystery where the lighthouse has gone dark.', research: true }],
      ['submit', 'chat-1', true],
    ]);
    await page.waitForFunction(() => document.getElementById('one-prompt-stage').textContent === 'Researching the source');
    assert.equal(await page.locator('#one-prompt-counts').innerText(), '4 sources · 15 world records');
    assert.equal(await page.locator('#one-prompt-stop').isVisible(), true);
    assert.equal(await page.locator('#one-prompt-continue').isVisible(), false);
    assert.equal(await page.locator('#construction-next-btn').isVisible(), false, 'the Interview waits behind the build');
    await shoot(page, 'building');
    // Screen 3: Builder proposes; the setup shows its cards, the player's own and the source's notes.
    await page.evaluate(() => window.finishBuild());
    await page.waitForFunction(() => !document.getElementById('one-prompt-review').hidden, null, { timeout: 10000 });
    assert.equal(await page.locator('#one-prompt-name').inputValue(), 'Harbour Lights');
    assert.match(await page.locator('#one-prompt-pitch').innerText(), /lighthouse at Gull Point/);
    assert.deepEqual(await page.locator('#one-prompt-player input').evaluateAll((inputs) =>
      inputs.map((input) => [input.value, input.checked])), [
      ['proposal:player_character', true], ['proposal:alternatives/0', false], ['card:card-ada', false], ['typed', false],
    ]);
    assert.deepEqual(await page.locator('#one-prompt-companions input').evaluateAll((inputs) =>
      inputs.map((input) => [input.value, input.checked])), [['proposal:companions/0', true], ['card:card-ada', false]]);
    assert.equal(await page.locator('#one-prompt-notes').innerText(), 'drowning\nmissing people');
    assert.match(await page.locator('#one-prompt-notes-block').innerText(), /^Content notes\n+Heads-up: this story includes/);
    assert.match(await page.locator('.one-prompt-intro').innerText(), /Change anything you like, then Begin/);
    // A card chosen as the Player Character is not also offered as a companion.
    const adaCompanion = page.locator('#one-prompt-companions input[value="card:card-ada"]');
    await page.locator('#one-prompt-player input[value="card:card-ada"]').check();
    assert.equal(await adaCompanion.isVisible(), false);
    await page.locator('#one-prompt-player input[value="proposal:player_character"]').check();
    assert.equal(await adaCompanion.isVisible(), true);
    await shoot(page, 'review');
    // The player swaps in the alternative, adds their own card and a boundary, then Begins.
    await page.locator('#one-prompt-player input[value="proposal:alternatives/0"]').check();
    await page.locator('#one-prompt-companions input[value="card:card-ada"]').check();
    await page.locator('#one-prompt-boundaries').fill('No spiders');
    await page.locator('#one-prompt-begin').click();
    await page.waitForFunction(() => window.calls.some(([kind, role]) => kind === 'chat_start' && role === 'dm'),
      null, { timeout: 10000 });
    const begun = await page.evaluate(() => window.calls.filter(([kind]) => ['adopt', 'advance'].includes(kind)).slice(1));
    assert.deepEqual(begun, [
      ['adopt', ['alternatives/0', 'companions/0']],
      ['advance', 'plan', { plan_id: null, plan_mode: 'builder' }],
      ['advance', 'name', { display_name: 'Harbour Lights' }],
      ['advance', 'participants', { player_character_id: 'card-alternatives-0', player_character: null,
        companion_ids: ['card-ada', 'card-companions-0'] }],
      ['advance', 'boundaries_preferences', { boundaries: 'No spiders', preferences: '' }],
      ['advance', 'specific_requests', { no_additional_requests: true, requests: '' }],
    ]);
    // Declining the Game Master's start leaves the Interview ready to Begin, with nothing sent.
    assert.match(await page.locator('#construction-status').innerText(), /Nothing was sent to the model/);
    assert.equal(await page.locator('#begin-construction-btn').isVisible(), true);
  } finally {
    await browser.close();
  }
});
