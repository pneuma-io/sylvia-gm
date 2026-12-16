// #1015: a saved result card's look comes from its structure, never its title, so every Ruleset's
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
    row('Moved (feet)', 25), row('Movement remaining (feet)', 7.0710678)] });
  assert.match(moved, /Moved<\/span><span class="result-card-value">25 ft</);
  assert.match(moved, /Movement remaining<\/span><span class="result-card-value">7.07 ft</);
});
