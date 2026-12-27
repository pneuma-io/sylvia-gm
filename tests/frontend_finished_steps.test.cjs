// When a turn ends, the rules finish what still waits: an attack nobody completed, a fall the end of the
// turn began. Each step shows its own card in the Story, in the order it happened, and a step left open
// says so. The results drawn here are real plays, saved by crates/sylvia-owner/tests/srd_lite_scenarios.rs.
const test = require('node:test');
const assert = require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');
const plays = require('./fixtures/finished-steps.json');

function app() {
  const sandbox = { window: {}, document: { addEventListener() {} } };
  runFrontend(sandbox, { expose: { stepsQA: ['renderProjection', 'resultCardGroupMember'] } });
  return { ...sandbox.window.SylviaGMFrontend, ...sandbox.window.stepsQA };
}
/** The Story after `result`, as it is drawn when it happens; a fresh page draws the saved one the same. */
function story(content) {
  const before = JSON.stringify(content);
  const draw = () =>
    app().renderProjection({ kind: 'tool_card', sequence: 9, action_id: 'turn-end', safe_payload: JSON.parse(before) });
  const html = draw();
  assert.equal(draw(), html, 'a reload draws the same');
  assert.equal(app().toolResultMarkup(content, ''), html.replaceAll(/ data-chronology-key="[^"]*"/g, ''));
  assert.equal(JSON.stringify(content), before, 'the saved result is left as it is');
  return html;
}
const cards = (html) => (html.match(/class="story-card result-card/g) || []).length;
const at = (html, words) => {
  assert.equal(html.split(words).length, 2, `${words} once in ${html}`);
  return html.indexOf(words);
};
const card = (title, extra = {}) => ({ version: 1, footprint: 'compact', title, summary: [], details: [], actions: [],
  ...extra });
const result = (extra) => ({ tool_name: 'end_combat_turn', status: 'committed',
  result: { status: 'committed', result_card: null, ...extra } });

test('an attack the end of the turn finishes shows its card before the turn\'s own', () => {
  const play = plays["before the turn's end"];
  const [step] = play.result.resolved_first;
  const html = story(play);
  assert.equal(cards(html), 1 + (play.result.result_card ? 1 : 0));
  at(html, `>${step.result_card.title}<`);
  assert.match(html, /Hit/);
  if (play.result.result_card)
    assert.ok(at(html, `>${step.result_card.title}<`) < at(html, `>${play.result.result_card.title}<`));
});

test('a spell finished in several steps shows one card, with each of its rays once', () => {
  const play = plays.rays;
  const steps = play.result.resolved_first;
  assert.ok(steps.length > 1);
  const html = story(play);
  assert.equal(cards(html), 1 + (play.result.result_card ? 1 : 0));
  const rays = steps.at(-1).result_card.summary.filter((row) => row.label === 'Wolf');
  assert.deepEqual(rays.map((row) => row.value.split(';')[0]), ['Hit against AC 12', 'Miss', 'Hit against AC 12']);
  for (const damage of [6, 4]) at(html, `Hit against AC 12; damage ${damage}<`);
});

test('a fall the end of the turn begins shows its card after the turn\'s own', () => {
  const play = plays["after the turn's end"];
  const html = story(play);
  assert.equal(cards(html), 1 + (play.result.result_card ? 1 : 0));
  assert.match(html, /landed; damage 4/);
  if (play.result.result_card) assert.ok(at(html, play.result.result_card.title) < at(html, 'Falling creatures'));
});

test('a step the end of the turn cannot finish is said to be open, and not what it is', () => {
  const play = plays['left open'];
  const html = story(play);
  at(html, 'Something that began here is still to be finished.');
  for (const [key, value] of Object.entries(play.result.left_open[0]))
    assert.ok(!html.includes(String(value)), `${key} is the Game Master's`);
});

test('a step of a creature the player cannot see shows nothing', () => {
  const play = plays['of an unseen creature'];
  assert.equal(play.result.resolved_after[0].result_card, null);
  assert.match(play.result.resolved_after[0].narrative_directives[0].text, /Wolf/);
  assert.equal(cards(story(play)), play.result.result_card ? 1 : 0);
  assert.doesNotMatch(story(play), /wolf|fall|finished/i);
});

test('several steps keep their order around the action, and none of their buttons can be pressed', () => {
  const button = { label: 'Again', tool: 'again', parameters: {} };
  const content = result({
    result_card: card('Turn ended'),
    resolved_first: [{ tool: 'a', result_card: card('First', { actions: [button] }) }, { tool: 'b', result_card: card('Second') }],
    resolved_after: [{ tool: 'c', result_card: card('Third') }, { tool: 'd', result_card: { version: 999 } }],
    left_open: [{ kind: 'x', id: '1' }, { kind: 'y', id: '2' }],
  });
  const html = story(content);
  const order = ['First', 'Second', 'Turn ended', 'Third', 'The saved Ruleset result cannot be displayed.',
    '2 things that began here are still to be finished.'].map((words) => at(html, words));
  assert.deepEqual(order, [...order].sort((a, b) => a - b));
  assert.doesNotMatch(html, /<button/);
});

test('a card with a finished step beside it is not folded into its neighbours\' card', () => {
  const rest = (name) => card('Long rest', { summary: [{ label: 'Character', value: name, emphasis: false }] });
  const { resultCardGroupMember } = app();
  assert.ok(resultCardGroupMember(result({ result_card: rest('Bram') })));
  assert.equal(resultCardGroupMember(result({ result_card: rest('Bram'),
    resolved_first: [{ tool: 'a', result_card: card('Bite') }] })), null);
  assert.ok(resultCardGroupMember(result({ result_card: rest('Bram'), resolved_first: [{ tool: 'a', result_card: null }] })));
});
