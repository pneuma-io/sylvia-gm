// The card that says what the player can do once a reply has left them no turn of their own.
const test = require('node:test');
const assert = require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');
const sandbox = { window: {}, document: { addEventListener() {} } };
runFrontend(sandbox);
const { whatsNextMarkup } = sandbox.window.SylviaSessionRender;
const words = (html) =>
  html
    .replace(/<button[^>]*>/g, '[')
    .replace(/<\/button>/g, ']')
    .replace(/<[^>]*>/g, '');

test('the next turn waits, with one button that lets it begin', () => {
  const html = whatsNextMarkup({ kind: 'next_turn' });
  assert.equal(words(html), 'The next turn waits for you. Say something, or let it begin.[Go on]');
});

test('a player with nobody left in play is told so by name, with two ways on and no way back', () => {
  const html = whatsNextMarkup({ kind: 'out_of_play', names: ['Ann <b>Reed</b>'], says: 'is <i>ashore</i>' });
  assert.equal(
    words(html),
    'Ann &lt;b&gt;Reed&lt;/b&gt; is &lt;i&gt;ashore&lt;/i&gt;. The story can still go on: tell the Game Master what happens next. ' +
      'Your campaign is saved, and you can start another from Home.[Write to the Game Master][Go to Home]',
  );
  assert.doesNotMatch(html, /<[bi]>/);
  const several = (names) => words(whatsNextMarkup({ kind: 'out_of_play', names, says: 'are ashore' }));
  assert.match(several(['Ann', 'Bo']), /^Ann and Bo are ashore\. The/);
  assert.match(several(['Ann', 'Bo', 'Cy, the cook']), /^Ann, Bo and Cy, the cook are ashore\. The/);
});

test('with no Game Master to write to, only the next turn can begin', () => {
  const { state } = sandbox.window.SylviaState;
  state.applicationInfo = { no_game_master_note: 'Nobody reads a message here.' };
  try {
    assert.equal(words(whatsNextMarkup({ kind: 'next_turn' })), 'The next turn waits for you.[Go on]');
    assert.equal(whatsNextMarkup({ kind: 'out_of_play', names: ['Ann'], says: 'is ashore' }), '');
  } finally {
    state.applicationInfo = null;
  }
});

test('there is no card when the player has nothing to be told', () => {
  for (const nothing of [undefined, null, {}, { kind: 'something_new' }]) assert.equal(whatsNextMarkup(nothing), '');
});
