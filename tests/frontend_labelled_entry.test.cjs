// An entry in the Story for something that happened to the campaign outside play, drawn from saved
// history by the page's own Story code.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');

/** The Story's markup for a Game Master session's saved messages. */
function story(messages) {
  const elements = new Map();
  const element = () => ({ dataset: {}, style: {}, children: [], hidden: false, textContent: '', innerHTML: '', value: '',
    classList: { add() {}, remove() {}, toggle() {}, contains: () => false }, setAttribute() {}, removeAttribute() {},
    addEventListener() {}, querySelector: () => null, querySelectorAll: () => [], appendChild() {}, replaceChildren() {} });
  const sandbox = { window: {}, document: { addEventListener() {}, createElement: element, querySelectorAll: () => [],
    querySelector: () => null, getElementById: (id) => {
      if (!elements.has(id)) elements.set(id, element());
      return elements.get(id);
    } } };
  runFrontend(sandbox, { expose: { storyQA: ['state', 'ensureSessionActivity', 'renderDMHistory', 'drawn'] },
    inject: [['updateChronology', 'let drawn = []; updateChronology = (_container, html) => { drawn.push(html); };']] });
  const api = sandbox.window.storyQA;
  Object.assign(api.state, { activeCampaignId: 'campaign', activeSessionId: 'gm', activeSessionRole: 'dm', view: 'session' });
  const activity = api.ensureSessionActivity({ sessionId: 'gm', sessionRole: 'dm', campaignId: 'campaign' });
  api.renderDMHistory(activity, { messages }, []);
  return api.drawn.at(-1);
}

const said = (message_id, text) => ({ message_id, kind: 'user', content: { text } });
const entry = (message_id, content) => ({ message_id, kind: 'evidence', content: { kind: 'labelled_entry', ...content } });

test('a repair and a restore stand in the Story where they happened, in plain words', () => {
  const html = story([
    said('one', 'I try the door.'),
    entry('repair', { label: 'builder_repair', summary: 'Unlocked the <b>vault</b>', backup_id: 'backup-1',
      changed_files: ['runtime/ruleset.yaml'] }),
    said('two', 'I try it again.'),
    entry('restore', { label: 'repair_restored', backup_id: 'backup-1', new_backup_id: 'backup-2' }),
  ]);
  assert.match(html, /Repaired with Builder<\/span>/);
  assert.match(html, /Unlocked the &lt;b&gt;vault&lt;\/b&gt;/, 'the words are text, never markup');
  assert.match(html, /Restored from the backup made before a Builder repair/);
  assert.equal(html.match(/story-card labelled-entry/g).length, 2);
  assert.doesNotMatch(html, /backup-1|backup-2|ruleset\.yaml/, 'bookkeeping is not shown');
  const order = ['I try the door.', 'Repaired with Builder', 'I try it again.', 'Restored from'];
  const places = order.map((text) => html.indexOf(text));
  assert.deepEqual(places, [...places].sort((a, b) => a - b));
});

test('an entry this version does not know draws nothing', () => {
  const html = story([said('one', 'I wait.'), entry('later', { label: 'toString', summary: 'unknown words' })]);
  assert.match(html, /I wait\./);
  assert.doesNotMatch(html, /labelled-entry|unknown words/);
});
