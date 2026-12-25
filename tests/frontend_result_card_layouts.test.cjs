// A saved result card's look comes from its structure, never its title, so every Ruleset's
// cards share it: a roll, a record, a creature's quick action, a band for the scene, a turn order.
const test = require('node:test');
const assert = require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');

const sandbox = { window: {}, document: { addEventListener() {} } };
runFrontend(sandbox);
const { toolResultMarkup } = sandbox.window.SylviaGMFrontend;
const row = (label, value, emphasis = false) => ({ label, value, emphasis });
const show = (card) => toolResultMarkup({ result: { status: 'committed', result_card: { version: 1, details: [],
  actions: [], ...card } } }, '');
const layout = (html) => /data-card-layout="([a-z]+)"/.exec(html)?.[1];
const tone = (html) => /data-card-tone="([a-z]+)"/.exec(html)?.[1];
const attack = (outcome, extra = []) => ({ footprint: 'compact', title: 'Attack', subtitle: 'Attack roll',
  equation: { die_sides: 20, roll: 14, modifier: 5, total: 19 },
  summary: [row('Outcome', outcome, true), row('Actor', 'Journey Hero'), row('Target', 'Training Guard'),
    ...extra, row('Weapon', 'Practice sword'), row('Damage', outcome === 'Miss' ? 0 : 6, true)] });

test('an attack shows who struck whom, the outcome, the roll against AC and the damage', () => {
  const html = show(attack('Hit', [row('Target AC', 15)]));
  assert.equal(layout(html), 'roll');
  assert.equal(tone(html), 'up');
  assert.match(html, /result-card-outcome"><span class="result-card-label visually-hidden">Outcome<\/span>/);
  assert.match(html, /result-card-name">Journey Hero<\/span><span class="result-card-arrow" aria-hidden="true">→<\/span>/);
  assert.match(html, /result-card-name">Training Guard</);
  assert.match(html, /<div class="result-versus">vs AC <span class="result-card-value">15<\/span><\/div>/);
  assert.match(html, /result-card-stat"><span class="result-card-label">Damage<\/span><span class="result-card-value">6</);
  assert.match(html, /result-card-facts"><div class="result-card-row"><span class="result-card-label">Weapon</);
  assert.doesNotMatch(html, /Target AC/, 'the AC reads in the roll, not again as a fact');
  const miss = show(attack('Miss'));
  assert.equal(tone(miss), 'down');
  assert.match(miss, /result-card-stat result-card-stat-zero"/, 'no damage reads dimmed');
  assert.doesNotMatch(miss, /result-versus/, 'no AC row, no comparison');
  assert.equal(tone(show(attack('Critical hit'))), 'critical');
  assert.equal(tone(show(attack('Awaiting Reaction choice'))), 'neutral');
});

test('an attack completed later shows its row roll against AC as the card roll', () => {
  const roll = { die_sides: 20, roll: 11, modifier: 4, total: 15 };
  const card = (extra) => ({ footprint: 'compact', title: 'Attack', summary: [row('Outcome', 'Hit', true),
    row('Damage', 7, true), { ...row('Attack roll', 15), equation: roll }, ...extra],
    details: [{ ...row('Attack roll', 15), equation: roll }] });
  const html = show(card([row('Target AC', 13)]));
  assert.equal(layout(html), 'roll');
  assert.match(html, /<div class="result-card-numbers"><div class="result-equation">[\s\S]*vs AC <span class="result-card-value">13</);
  assert.equal((html.match(/class="result-die"/g) || []).length, 1, 'the roll shows once, not again in details');
  assert.doesNotMatch(html, /result-card-roll-row|Target AC/);
  // Without what it was rolled against, the roll stays on its row.
  const plain = show(card([]));
  assert.equal(layout(plain), 'record');
  assert.match(plain, /result-card-roll-row/);
});

test('a check rolled against a DC reads "vs DC"', () => {
  const html = show({ footprint: 'compact', title: 'Investigation', equation: { die_sides: 20, roll: 10, modifier: 0,
    total: 10 }, summary: [row('Outcome', 'Success', true), row('DC', 12), row('Actor', 'Tavin Bell')] });
  assert.match(html, /vs DC <span class="result-card-value">12</);
});

test('a turn order ranks each creature with its roll', () => {
  const equation = (roll, modifier) => ({ die_sides: 20, roll, modifier, total: roll + modifier });
  const html = show({ footprint: 'compact', title: 'Initiative', subtitle: 'Turn order',
    summary: [row('Journey Hero', 15), row('Training Guard', 8)],
    equations: [{ ...row('Journey Hero', 'Initiative'), equation: equation(13, 2) },
      { ...row('Training Guard', 'Initiative'), equation: equation(7, 1) }] });
  assert.equal(layout(html), 'order');
  assert.match(html, /<ol class="result-card-ranks"><li><span class="result-card-rank">1<\/span>/);
  assert.ok(html.indexOf('Journey Hero') < html.indexOf('Training Guard'));
  assert.equal((html.match(/class="result-die"/g) || []).length, 2);
  // Independent rolls under named rows are not a ranking.
  const spell = show({ footprint: 'compact', title: 'Spell', summary: [],
    equations: [{ ...row('guard', 'Attack roll'), equation: equation(4, 10) },
      { ...row('guard', 'Force damage'), equation: equation(4, 0) }] });
  assert.equal(layout(spell), 'record');
});

test('an inline card about no one is a band across Story; about a creature, one line', () => {
  const ended = show({ footprint: 'inline', title: 'Combat ended', summary: [row('Reason', 'Fighting stopped')] });
  assert.equal(layout(ended), 'scene');
  assert.match(ended, /role="note"/);
  assert.match(ended, /Combat ended[\s\S]*Fighting stopped/);
  const disengage = show({ footprint: 'inline', title: 'Disengage', summary: [row('Actor', 'Journey Hero'),
    row('Effect', 'Movement does not provoke Opportunity Attacks this turn')] });
  assert.equal(layout(disengage), 'event');
  assert.match(disengage, /<div class="result-card-line">.*Journey Hero.*<\/div><div class="result-card-row">/);
  const moved = show({ footprint: 'inline', title: 'Movement', summary: [row('Actor', 'Journey Hero'),
    row('Moved (feet)', 24.48), row('Movement remaining (feet)', 7.9710678)] });
  assert.match(moved, /Moved<\/span><span class="result-card-value">24 ft</, 'a distance reads in whole feet');
  assert.match(moved, /Movement remaining<\/span><span class="result-card-value">7 ft</,
    'what is left never reads as more than there is');
});

test('a bare engine identifier on a card reads as words', () => {
  const html = show({ footprint: 'compact', title: 'Rest started', summary: [row('Creature', 'Neri Vale'),
    row('Rest', 'long'), row('Activity', 'sleep'), row('Reason', 'all_enemies_fled'), row('Weapon', 'Practice sword'),
    row('Conditions after', ['prone', 'grappled'])] });
  assert.match(html, /Rest<\/span><span class="result-card-value">Long</);
  assert.match(html, /Activity<\/span><span class="result-card-value">Sleep</);
  assert.match(html, /Reason<\/span><span class="result-card-value">All enemies fled</);
  assert.match(html, /Practice sword/, 'written text is kept as written');
  assert.match(html, /Prone, Grappled/);
  assert.doesNotMatch(html, />long<|>sleep<|all_enemies_fled/);
});

const { mergeResultCardRuns } = sandbox.window.SylviaSessionRender;
const saved = (card) => ({ result: { status: 'committed', result_card: { version: 1, details: [], actions: [],
  footprint: 'compact', ...card } } });
const rest = (name, restored, details = []) => saved({ title: 'Rest completed', details_label: 'Resources recovered',
  summary: [row('Creature', name), row('Rest', 'long'), row('HP restored', restored)], details });
const merge = (contents, rendered = contents.map((item) => (item ? '<card>' : ''))) =>
  Array.from(mergeResultCardRuns(contents, rendered, (index) => ` data-chronology-key="k${index}"`));

test("a party's rest is one card: what they share once, a line for each with what differs", () => {
  const out = merge([rest('Neri Vale', 6, [row('Spell slot 1', 3)]), null, rest('Oren Reed', 0),
    rest('Bram Alder', 0)], ['<card>', '', '<card>', '<card>']);
  assert.deepEqual(out.slice(1), ['', '', ''], 'the other cards fold into the first');
  const html = out[0];
  assert.equal(layout(html), 'group');
  assert.match(html, /data-chronology-key="k0"/);
  assert.equal((html.match(/Rest completed/g) || []).length, 1);
  assert.equal((html.match(/>Long</g) || []).length, 1, 'the shared rest kind shows once');
  assert.match(html, /<ul class="result-card-members"><li>.*Neri Vale.*HP restored.*>6<.*<\/li><li>.*Oren Reed/);
  assert.match(html, /Bram Alder/);
  assert.match(html, /<summary>Resources recovered<\/summary><div class="result-card-member-details">.*Neri Vale.*Spell slot 1/);
});

test('a member whose card leaves out a zero row still joins, and that row stays its own', () => {
  const restored = rest('Neri Vale', 6);
  const omitted = rest('Oren Reed', 0);
  omitted.result.result_card.summary = omitted.result.result_card.summary.filter((item) => item.label !== 'HP restored');
  const out = merge([restored, omitted]);
  assert.deepEqual(out.slice(1), ['']);
  assert.equal(layout(out[0]), 'group');
  assert.match(out[0], /<li>.*Neri Vale.*HP restored.*>6<.*<\/li><li>.*Oren Reed.*<\/li>/);
  assert.doesNotMatch(out[0].split('Oren Reed')[1].split('</li>')[0], /HP restored/);
});

test('only same-kind records about different creatures, with nothing shown between, merge', () => {
  const attack = saved({ title: 'Attack', equation: { die_sides: 20, roll: 9, modifier: 3, total: 12 },
    summary: [row('Outcome', 'Hit', true), row('Actor', 'Gray wolf'), row('Damage', 4, true)] });
  const other = saved({ title: 'Rest started', summary: [row('Creature', 'Oren Reed'), row('Rest', 'long')] });
  // A story paragraph between two rests keeps them apart.
  assert.deepEqual(merge([rest('Neri Vale', 6), null, rest('Oren Reed', 0)], ['<card>', '<p>', '<card>']),
    ['<card>', '<p>', '<card>']);
  // Another kind of card, the same creature twice, and rolls never merge.
  assert.deepEqual(merge([rest('Neri Vale', 6), other]), ['<card>', '<card>']);
  assert.deepEqual(merge([rest('Neri Vale', 6), rest('Neri Vale', 2)]), ['<card>', '<card>']);
  assert.deepEqual(merge([attack, attack]), ['<card>', '<card>']);
  // A refused record stays on its own.
  const refused = { ...rest('Oren Reed', 0), status: 'rejected' };
  assert.deepEqual(merge([rest('Neri Vale', 6), refused]), ['<card>', '<card>']);
});

test('a turn end shows the card of each roll it finished, in the order they happened', () => {
  const step = (card) => ({ tool: 'finish', result_card: card && { version: 1, details: [], actions: [], ...card } });
  const landed = { title: 'Fall', footprint: 'compact', summary: [row('Outcome', 'Landed')] };
  const markup = (result) => toolResultMarkup({ action_id: 'turn-end', result: { status: 'committed', ...result } },
    ' data-chronology-key="turn-end"');
  const html = markup({ activity_label: 'End turn', resolved_first: [step(attack('Miss')), step(null)], resolved_after: [step(landed)] });
  assert.deepEqual(html.match(/data-chronology-key="[^"]*"/g), ['data-chronology-key="turn-end-step-0"', 'data-chronology-key="turn-end-step-1"']);
  assert.ok(html.indexOf('Training Guard') < html.indexOf('Landed'));
  assert.match(html, /class="result-die"/, 'the roll shows');
  // The turn end's own card stands between them, and only it can have buttons.
  const button = { label: 'Again', tool: 'attack', parameters: {} };
  const own = markup({ result_card: { version: 1, details: [], actions: [], title: 'Turn over', summary: [row('Next', 'Wolf')] },
    resolved_first: [step({ ...attack('Hit'), actions: [button] })], resolved_after: [step(landed)] });
  assert.ok(own.indexOf('Training Guard') < own.indexOf('Turn over') && own.indexOf('Turn over') < own.indexOf('Landed'));
  assert.doesNotMatch(own, /Again/, "a finished step's card has no buttons");
  assert.equal(markup({ activity_label: 'End turn' }), '', 'a turn end that finished nothing shows nothing');
});

test('an action whose rule was partly left out says so, on its card or on a line of its own', () => {
  const sentence = 'Part of this rule couldn’t be worked out. The action went ahead.';
  const told = (card) => ({ status: 'committed', result: { status: 'committed',
    part_not_worked_out: 'For the Game Master.', ...(card ? { result_card: { version: 1, details: [], actions: [],
      footprint: 'compact', ...card } } : {}) } });
  const attack = toolResultMarkup(told({ title: 'Attack', summary: [row('Outcome', 'Hit', true)] }), '');
  assert.match(attack, /<p class="result-card-note">/);
  assert.equal(attack.split(sentence).length, 2, 'once');
  assert.match(attack, />Hit</);
  assert.ok(toolResultMarkup(told(), '').includes(sentence), 'an action with no card still says it');
  for (const html of [attack, toolResultMarkup(told(), '')])
    assert.doesNotMatch(html, /For the Game Master/);
  // It keeps its own card: merged, the sentence would seem to be about every creature.
  const quiet = rest('Neri Vale', 6);
  const partly = rest('Oren Reed', 0);
  partly.result.part_not_worked_out = 'For the Game Master.';
  assert.deepEqual(merge([quiet, partly]), ['<card>', '<card>']);
});
