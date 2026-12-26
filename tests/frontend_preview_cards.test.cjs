// The page draws a card only when it has every part the page asks for, and shows nothing of one it
// turns away. So every preview card the app can make is put to the page's own check here. The cards
// are the app's: the_page_test_reads_the_cards_the_app_makes in
// crates/sylvia-app/tests/tactical_surface_vectors.rs keeps the file in step with it.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { webcrypto } = require('node:crypto');
const { runFrontend } = require('./frontend_sources.cjs');

const cards = JSON.parse(
  fs.readFileSync(path.join(__dirname, '../crates/sylvia-app/tests/vectors/preview_cards.json'), 'utf8'),
);

function drawing() {
  const element = () => ({ innerHTML: '', dataset: {}, style: {}, classList: { add() {}, remove() {}, toggle() {} },
    addEventListener() {}, querySelectorAll: () => [], querySelector: () => null, setAttribute() {}, appendChild() {} });
  const context = { window: { innerWidth: 1400 }, crypto: webcrypto, console, URL, performance, setTimeout, clearTimeout,
    CSS: { escape: (value) => value },
    document: { body: element(), getElementById: element, addEventListener() {}, createElement: element },
    localStorage: { getItem: () => null, setItem() {} },
    sessionStorage: { getItem: () => null, setItem() {}, removeItem() {} } };
  runFrontend(context, { init: false, expose: { cardTest: ['resultCardValid', 'rulesetCardMarkup'] } });
  return context.window.cardTest;
}
const words = (html) => html.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ');

test('the page draws every preview card the app can make', () => {
  const { resultCardValid, rulesetCardMarkup } = drawing();
  for (const [kind, made] of Object.entries(cards)) {
    assert.ok(made.length > 0, `${kind} cards are in the file`);
    for (const card of made) {
      assert.equal(resultCardValid(card), true, `the page turns away a ${kind} card: ${JSON.stringify(card)}`);
      assert.ok(rulesetCardMarkup(card, 'preview'), `the page draws nothing of a ${kind} card: ${JSON.stringify(card)}`);
    }
  }
});

test("a map's preview card reads the distance in the map's own unit", () => {
  const { rulesetCardMarkup } = drawing();
  for (const card of cards.segment) {
    const [distance] = card.summary;
    assert.match(distance.value, /^\d+(\.\d+)? \S+$/, 'a number and its unit');
    assert.doesNotMatch(distance.value, /\.0 /, 'a whole distance is a whole number');
    assert.ok(words(rulesetCardMarkup(card, 'preview')).includes(`Distance ${distance.value}`), JSON.stringify(card));
  }
});

test('a card shows what it names as text, never markup', () => {
  const { rulesetCardMarkup } = drawing();
  const card = JSON.parse(JSON.stringify(cards.segment[0]));
  card.summary[0].value = '<b>Heron</b> & "Sons"';
  const html = rulesetCardMarkup(card, 'preview');
  assert.ok(html.includes('&lt;b&gt;Heron&lt;/b&gt; &amp; &quot;Sons&quot;'), html);
  assert.doesNotMatch(html, /<b>Heron/);
});
