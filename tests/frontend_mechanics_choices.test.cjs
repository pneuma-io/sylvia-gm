// Exercise the shipped choice handler across an intermediate and final answer.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const { runFrontend, section } = require('./frontend_sources.cjs');

test('successive choices carry their sequence and narrate only after commit', async () => {
  const code = section('  function wireMechanicsChoiceControls(', '  function renderProjection(');
  const commands = [], renders = [], responses = [];
  const button = { dataset: { actionId: 'action', basisRevision: '7',
    choiceId: 'save', optionId: 'reroll', choiceSequence: '0' }, disabled: false };
  const container = { querySelectorAll: () => [button] };
  let status = 'awaiting_choice';
  const context = {
    state: { activeCampaignId: 'campaign', activeSessionId: 'session', bridge: {
      resolve_mechanics_choice: async (command) => { commands.push(command); return { status }; },
    } },
    replaceClickHandler: (node, callback) => { node.click = callback; },
    renderPlayerProjection: async (...args) => renders.push(args),
    respondToPlayerAction: async (...args) => responses.push(args),
  };
  vm.runInNewContext(code, context);
  context.wireMechanicsChoiceControls(container);
  await button.click();
  assert.equal(commands[0].choiceSequence, 0);
  assert.equal(commands[0].expectedRevision, 7);
  assert.equal(responses.length, 0);
  assert.equal(renders.length, 1);
  // The next projection can reuse the same public request and option IDs.
  button.dataset.choiceSequence = '1';
  button.disabled = false;
  status = 'committed';
  await button.click();
  assert.equal(commands[1].choiceSequence, 1);
  assert.notEqual(commands[0].resolutionId, commands[1].resolutionId);
  assert.equal(renders.length, 2);
  assert.deepEqual(responses, [['campaign', 'session', 'action']]);
});

test('a refused choice says it was not applied while the saved result repaints', async () => {
  const code = section('  function wireMechanicsChoiceControls(', '  function renderProjection(');
  const statuses = [], renders = [], responses = [];
  const button = { dataset: { actionId: 'move', basisRevision: '3', choiceId: 'movement-trigger-order',
    optionId: 'OVERWATCH', choiceSequence: '0' }, disabled: false };
  const context = {
    state: { activeCampaignId: 'campaign', activeSessionId: 'session', bridge: {
      // The owner's exact refusal when another window already resolved this saved choice.
      resolve_mechanics_choice: async () => { throw new Error('Mechanics choice reservation is unavailable'); },
    } },
    replaceClickHandler: (node, callback) => { node.click = callback; },
    renderPlayerProjection: async (...args) => renders.push(args),
    respondToPlayerAction: async (...args) => responses.push(args),
    setInlineStatus: (message) => statuses.push(message),
    friendlyCommandError: (fallback, error) => fallback + ': ' + error.message,
  };
  vm.runInNewContext(code, context);
  context.wireMechanicsChoiceControls({ querySelectorAll: () => [button] });
  await button.click();
  assert.equal(renders.length, 1);
  assert.equal(responses.length, 0, 'a refused choice requests no narration');
  assert.deepEqual(statuses, ['Your choice was not applied: Mechanics choice reservation is unavailable. The saved result is shown.']);
});

// Run the shipped choice handler once against a scripted owner reply and repaint.
async function chooseWith({ reply, repaint = async () => {}, queueRead = null }) {
  const code = section('  function wireMechanicsChoiceControls(', '  function renderProjection(');
  const calls = [], statuses = [], renders = [], responses = [], events = [];
  const button = { dataset: { actionId: 'move', basisRevision: '3', choiceId: 'movement-trigger-order',
    optionId: 'SUPPRESSION', choiceSequence: '0' }, disabled: false };
  const context = {
    state: { activeCampaignId: 'campaign', activeSessionId: 'session', bridge: {
      resolve_mechanics_choice: async (command) => { calls.push(command); events.push('resolve'); return reply(); },
      ...(queueRead ? { action_sequence: async (command) => {
        events.push(`read:${command.session_id}`); return queueRead(context.state); } } : {}),
    } },
    replaceClickHandler: (node, callback) => { node.click = callback; },
    renderPlayerProjection: async (...args) => { renders.push(args); events.push('render'); await repaint(context.state); },
    respondToPlayerAction: async (...args) => { responses.push(args); events.push('narrate'); },
    setInlineStatus: (message) => statuses.push(message),
    friendlyCommandError: (fallback, error) => fallback + ': ' + error.message,
  };
  vm.runInNewContext(code, context);
  context.wireMechanicsChoiceControls({ querySelectorAll: () => [button] });
  await button.click();
  return { calls, statuses, renders, responses, events, button };
}

test('a lost reply after a committed choice is unconfirmed, never "not applied", and is not resent', async () => {
  // The owner committed the choice, then the WebUI bridge lost the response (its outcome_unknown error).
  let saved = 'awaiting_choice';
  const result = await chooseWith({
    reply: () => { saved = 'committed'; throw Object.assign(new Error('The local connection was interrupted.'), { code: 'outcome_unknown' }); },
    repaint: async () => { assert.equal(saved, 'committed', 'the repaint reads back the committed choice'); },
  });
  assert.equal(result.calls.length, 1, 'the resolution is not sent again');
  assert.equal(result.renders.length, 1);
  assert.equal(result.responses.length, 0, 'an unconfirmed choice requests no narration');
  assert.equal(result.statuses.length, 1);
  assert.doesNotMatch(result.statuses[0], /not applied/);
  assert.match(result.statuses[0], /did not confirm your choice/);
  assert.match(result.statuses[0], /not sent again; the saved result is shown/);
});

test('an owner refusal still reports the choice as not applied, with the owner reason', async () => {
  const result = await chooseWith({ reply: () => { throw new Error('Mechanics choice reservation is unavailable'); } });
  assert.equal(result.calls.length, 1);
  assert.equal(result.responses.length, 0);
  assert.deepEqual(result.statuses,
    ['Your choice was not applied: Mechanics choice reservation is unavailable. The saved result is shown.']);
});

for (const [label, change] of [['session', { activeSessionId: 'other-session' }], ['campaign', { activeCampaignId: 'other-campaign' }]]) {
  test(`switching ${label} during the repaint leaves the new selection without the old choice notice`, async () => {
    const result = await chooseWith({
      reply: () => { throw new Error('Mechanics choice reservation is unavailable'); },
      repaint: async (state) => { Object.assign(state, change); },
    });
    assert.equal(result.renders.length, 1);
    assert.deepEqual(result.statuses, [], 'no notice is written into another selection');
    assert.equal(result.responses.length, 0);
  });
}

// The owner records a queued step's resolved choice in session history when its queue is read.
const savedQueue = () => ({ status: 'paused', steps: [{ step_id: 'move', status: 'committed' }] });

test('a committed choice reads the saved queue before Story repaints, without resending', async () => {
  const result = await chooseWith({ reply: () => ({ status: 'committed' }), queueRead: savedQueue });
  assert.deepEqual(result.events, ['resolve', 'read:session', 'render', 'narrate']);
  assert.equal(result.calls.length, 1, 'the resolution is sent once');
  assert.deepEqual(result.statuses, []);
});

test('an unconfirmed or refused choice also reads the saved queue before showing the saved result', async () => {
  for (const error of [Object.assign(new Error('The local connection was interrupted.'), { code: 'outcome_unknown' }),
    new Error('Mechanics choice reservation is unavailable')]) {
    const result = await chooseWith({ reply: () => { throw error; }, queueRead: savedQueue });
    assert.deepEqual(result.events, ['resolve', 'read:session', 'render']);
    assert.equal(result.calls.length, 1);
    assert.equal(result.statuses.length, 1);
    assert.match(result.statuses[0], error.code ? /did not confirm your choice/ : /not applied/);
  }
});

test('an awaiting follow-up choice still refreshes Story without narrating', async () => {
  const result = await chooseWith({ reply: () => ({ status: 'awaiting_choice' }), queueRead: savedQueue });
  assert.deepEqual(result.events, ['resolve', 'read:session', 'render']);
});

for (const [label, change] of [['session', { activeSessionId: 'other-session' }], ['campaign', { activeCampaignId: 'other-campaign' }]]) {
  test(`switching ${label} while the saved queue is read leaves the new selection unpainted`, async () => {
    for (const reply of [() => ({ status: 'committed' }), () => { throw new Error('Mechanics choice reservation is unavailable'); }]) {
      const result = await chooseWith({ reply, queueRead: (state) => { Object.assign(state, change); return savedQueue(); } });
      assert.deepEqual(result.renders, [], 'the old selection is not repainted over the new one');
      assert.deepEqual(result.statuses, []);
      assert.equal(result.calls.length, 1);
    }
  });
}

test('a failed queue read still repaints the saved Story', async () => {
  const result = await chooseWith({ reply: () => ({ status: 'committed' }),
    queueRead: () => { throw new Error('Queue unavailable'); } });
  assert.deepEqual(result.events, ['resolve', 'read:session', 'render', 'narrate']);
});

// Story draws a choice card again only when its saved choice changes, so a card still on screen
// after the click keeps these very buttons: the click gives them back on every way out.
test('every way out of a choice gives its buttons back', async () => {
  const lost = () => { throw Object.assign(new Error('The local connection was interrupted.'), { code: 'outcome_unknown' }); };
  const refused = () => { throw new Error('Mechanics choice reservation is unavailable'); };
  for (const [label, run] of [
    ['committed', () => chooseWith({ reply: () => ({ status: 'committed' }) })],
    ['another choice follows', () => chooseWith({ reply: () => ({ status: 'awaiting_choice' }) })],
    ['refused by the owner', () => chooseWith({ reply: refused })],
    ['connection lost', () => chooseWith({ reply: lost })],
    ['campaign left while it repaints', () =>
      chooseWith({ reply: refused, repaint: async (state) => { state.activeCampaignId = 'other-campaign'; } })],
  ]) {
    const result = await run();
    assert.equal(result.button.disabled, false, label);
  }
});

test('a choice whose repaint throws still gives its buttons back', async () => {
  const code = section('  function wireMechanicsChoiceControls(', '  function renderProjection(');
  const buttons = ['SUPPRESSION', 'OVERWATCH'].map((optionId) => ({ dataset: { actionId: 'move', basisRevision: '3',
    choiceId: 'movement-trigger-order', optionId, choiceSequence: '0' }, disabled: false }));
  const context = {
    state: { activeCampaignId: 'campaign', activeSessionId: 'session', bridge: {
      resolve_mechanics_choice: async () => { throw new Error('Mechanics choice reservation is unavailable'); },
    } },
    replaceClickHandler: (node, callback) => { node.click = callback; },
    renderPlayerProjection: async () => { throw new TypeError('Story could not be drawn'); },
    respondToPlayerAction: async () => {},
    setInlineStatus: () => {},
    friendlyCommandError: (fallback) => fallback,
  };
  vm.runInNewContext(code, context);
  context.wireMechanicsChoiceControls({ querySelectorAll: () => buttons });
  const pending = buttons[0].click();
  assert.deepEqual(buttons.map((button) => button.disabled), [true, true], 'held while the choice is sent');
  await assert.rejects(pending, /Story could not be drawn/);
  assert.deepEqual(buttons.map((button) => button.disabled), [false, false]);
});

// Setting a question aside: the card's own button beside its answers.
async function setAsideWith(reply) {
  const code = section('  function wireMechanicsChoiceControls(', '  function renderProjection(');
  const sent = [], statuses = [], responses = [], events = [];
  const dataset = { actionId: 'cast', basisRevision: '3', choiceId: 'keep-or-take', choiceSequence: '1' };
  const answer = { dataset: { ...dataset, action: 'resolve-mechanics-choice', optionId: 'keep' }, disabled: false };
  const aside = { dataset: { ...dataset, action: 'set-mechanics-choice-aside' }, disabled: false };
  const context = {
    state: { activeCampaignId: 'campaign', activeSessionId: 'session', bridge: {
      resolve_mechanics_choice: async () => assert.fail('setting aside is never sent as an answer'),
      set_mechanics_choice_aside: async (command) => {
        assert.deepEqual([answer.disabled, aside.disabled], [true, true], 'held while it is sent');
        sent.push(command);
        return reply();
      },
    } },
    replaceClickHandler: (node, callback) => { node.click = callback; },
    readSavedQueue: async () => {},
    renderPlayerProjection: async () => { events.push('render'); },
    respondToPlayerAction: async (...args) => { responses.push(args); events.push('narrate'); },
    setInlineStatus: (message) => statuses.push(message),
    friendlyCommandError: (fallback, error) => fallback + ': ' + error.message,
  };
  vm.runInNewContext(code, context);
  context.wireMechanicsChoiceControls({ querySelectorAll: () => [answer, aside] });
  await aside.click();
  assert.deepEqual([answer.disabled, aside.disabled], [false, false], 'given back');
  return { sent, statuses, responses, events };
}

test('a question set aside is sent as one, naming the question the player saw', async () => {
  const { sent } = await setAsideWith(() => ({ status: 'failed' }));
  // The page's own objects come from another realm, so they are compared as JSON.
  assert.deepEqual(JSON.parse(JSON.stringify(sent)), [{ campaignId: 'campaign', actionId: 'cast',
    choiceId: 'keep-or-take', choiceSequence: 1, sessionId: 'session', requestId: 'aside-cast-1' }]);
});

test('an action that did not happen starts no reply, and one that went on does', async () => {
  const dropped = await setAsideWith(() => ({ status: 'failed' }));
  assert.deepEqual(dropped.events, ['render']);
  assert.deepEqual(dropped.statuses, []);
  const next = await setAsideWith(() => ({ status: 'awaiting_choice' }));
  assert.deepEqual(next.events, ['render']);
  const wentOn = await setAsideWith(() => ({ status: 'committed' }));
  assert.deepEqual(wentOn.events, ['render', 'narrate']);
  assert.deepEqual(wentOn.responses, [['campaign', 'session', 'cast']]);
});

test('a question that could not be set aside says so, and a lost reply is not called a refusal', async () => {
  const refused = await setAsideWith(() => { throw new Error('This question has already been settled'); });
  assert.deepEqual(refused.statuses,
    ['The question was not set aside: This question has already been settled. The saved result is shown.']);
  const lost = await setAsideWith(() => {
    throw Object.assign(new Error('The local connection was interrupted.'), { code: 'outcome_unknown' }); });
  assert.match(lost.statuses[0], /did not confirm that the question was set aside/);
  assert.doesNotMatch(lost.statuses[0], /was not set aside/);
  for (const result of [refused, lost]) assert.deepEqual(result.responses, []);
});

function story(session = null, lifecycle = 'active') {
  const sandbox = { window: {}, document: { addEventListener() {} } };
  runFrontend(sandbox, { expose: { projectionQA: ['renderProjection', 'state'] } });
  sandbox.window.SylviaCampaignActions = {
    ...sandbox.window.SylviaCampaignActions, selectedSessionEntry: () => session };
  sandbox.window.projectionQA.state.activeSnapshot = { lifecycle };
  return sandbox.window.projectionQA.renderProjection;
}
const question = { choice_id: 'keep-or-take', prompt: 'Keep the <b>old</b> ward?',
  options: [{ option_id: 'keep', label: 'Keep <i>it</i>' }, { option_id: 'take', label: 'Take the new one' }] };
const card = (result, status = 'committed', more = {}) => story()({ kind: 'tool_card', sequence: 4,
  action_id: 'cast', safe_payload: { status, result, ...more } });

test('a roll the player has seen stands: the card asks for an answer, until the rules refuse one', async () => {
  const page = { card: '' };
  const sandbox = { window: {}, document: { addEventListener() {},
    querySelector: (selector) => (page.card.includes(selector.slice(1, -1)) ? {} : null) } };
  runFrontend(sandbox, { expose: { projectionQA: ['renderProjection', 'state'] } });
  const { renderProjection, state } = sandbox.window.projectionQA;
  const payload = { ...question, action_id: 'cast', basis_revision: 3, choice_sequence: 1, roll_stands: true };
  const drawn = () =>
    (page.card = renderProjection({ kind: 'mechanics_choice', action_id: 'cast', safe_payload: payload }));
  const refused = () => sandbox.window.SylviaDom.friendlyCommandError('This adventure cannot be appended',
    'Error: mechanics_choice_pending: Answer the open question first.');
  assert.doesNotMatch(drawn(), /set-mechanics-choice-aside|nothing is spent/);
  assert.equal(refused(), 'This adventure cannot be appended: Answer the open question first.');
  assert.match(drawn(), /The dice are already rolled, so the roll stands\. Choose one of the answers to go on\./);
  assert.equal(drawn().match(/data-action="resolve-mechanics-choice"/g).length, 2, 'both answers are there');
  state.refusedQuestion = 'cast/0';
  assert.doesNotMatch(drawn(), /set-mechanics-choice-aside/, 'an earlier question of the action');
  state.refusedQuestion = 'cast/1';
  assert.match(drawn(), /data-action="set-mechanics-choice-aside"[^>]*>Set aside<\/button>/);
  assert.equal(refused(), 'This adventure cannot be appended: Answer or set aside the open question first.');
});

test('every other open question can be set aside, and the card says what that does before the click', () => {
  const payload = { ...question, action_id: 'cast', basis_revision: 3, choice_sequence: 0 };
  const own = story()({ kind: 'mechanics_choice', action_id: 'cast', safe_payload: payload });
  assert.match(own, /data-action="set-mechanics-choice-aside"[^>]*>Set aside<\/button>/);
  assert.match(own, /The action that asked does not happen, and nothing is spent\./);
  const offer = story()({ kind: 'mechanics_choice', action_id: 'cast',
    safe_payload: { ...payload, goes_on_with: 'Take <u>the</u> blow' } });
  assert.match(offer, /Go on without this offer, as with “Take &lt;u&gt;the&lt;\/u&gt; blow”\./);
  assert.doesNotMatch(offer, /does not happen/);
});

test('a question waits while its session is stopped, and the card says how to go on', () => {
  const payload = { ...question, action_id: 'cast', basis_revision: 3, choice_sequence: 0 };
  const open = { kind: 'mechanics_choice', action_id: 'cast', safe_payload: payload };
  const buttons = (html) => html.match(/<button[^>]*>/g);
  const stopped = story({ status: 'stopped' })(open);
  assert.equal(buttons(stopped).length, 3, 'the question and all its answers are still shown');
  for (const button of buttons(stopped)) assert.match(button, / disabled /);
  assert.match(stopped, /The question is saved: press Resume Session to answer it\./);
  const rolled = { ...open, safe_payload: { ...open.safe_payload, roll_stands: true } };
  const held = story({ status: 'stopped' })(rolled);
  assert.match(held, /press Resume Session to answer it\./, 'also when the roll stands');
  assert.doesNotMatch(held, /set-mechanics-choice-aside|Choose one of the answers/);
  const archived = story({ status: 'stopped' }, 'archived')(open);
  for (const button of buttons(archived)) assert.match(button, / disabled /);
  assert.match(archived, /The question is saved: restore the campaign to answer it\./);
  const active = story({ status: 'active' })(open);
  for (const button of buttons(active)) assert.doesNotMatch(button, /disabled/);
  assert.doesNotMatch(active, /Resume Session/);
});

test('the entry of a question whose action did not happen shows the dice that no longer count', () => {
  const dropped = { status: 'failed', code: 'question_set_aside', reason: 'for the Game Master',
    set_aside: { request_id: 'r', action: 'dropped', question, dice: [{ sides: 4, value: 3 }, { sides: 20, value: 17 }] } };
  const html = card(dropped, 'failed');
  assert.match(html, /Question set aside/);
  assert.match(html, /Keep the &lt;b&gt;old&lt;\/b&gt; ward\?/, 'the question is text, never markup');
  assert.match(html, /did not happen, and nothing was spent/);
  assert.match(html, /Rolled, and no longer counts: d4: 3, d20: 17\./);
  assert.doesNotMatch(html, /for the Game Master|Keep &lt;i&gt;|Take the new one/, 'never told as an answer');
  // The player set it aside, so an action of their own isn't told as one the rules couldn't carry out.
  assert.equal(card(dropped, 'failed', { player_action: true, pressed_label: 'Cast it' }), html);
});

test('an offer declined is told beside what the action did, and each one of several is', () => {
  const offer = { ...question, decline: 'keep' };
  const result = { set_aside: { request_id: 'r2', action: 'declined', question: offer },
    mechanics_choice_answers: [
      { resolution_id: 'r1', request: { ...offer, prompt: 'Spend a guard?' }, option_id: 'keep', set_aside: true },
      { resolution_id: 'r0', request: { ...offer, prompt: 'Answered in the ordinary way?' }, option_id: 'take' }] };
  const html = card(result);
  assert.equal(html.match(/class="story-card labelled-entry question-set-aside"/g).length, 2);
  assert.match(html, /Spend a guard\?/);
  assert.match(html, /The action went on without this offer, as with “Keep &lt;i&gt;it&lt;\/i&gt;”\./);
  assert.doesNotMatch(html, /Answered in the ordinary way/);
});
