// The No Ruleset Party and World panels draw the owner's player-known records and notes:
// the Party unfiltered with the Player Character marked, the World in sections with a filter that
// survives the panel being drawn again, and every value escaped.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const escapeHtml = (text) => String(text ?? '').replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const listeners = {};
const context = {
  SylviaDom: { escapeHtml },
  document: { addEventListener: (type, handler) => { listeners[type] = handler; } },
};
context.window = context;
vm.runInNewContext(fs.readFileSync(path.join(__dirname, '../src-tauri/frontend/campaign-records.js'), 'utf8'), context);
const { renderCampaignRecordsPanel } = context.SylviaCampaignRecords;

const mara = { id: 'pc-mara', name: 'Mara', kind: 'player_character',
  attributes: { summary: 'A courier.', carrying: ['lantern', 'letters'] }, notes: [] };
const steve = { id: 'companion-steve', name: 'Steve <the smith>', kind: 'companion', attributes: {},
  notes: [{ id: 'grudge', category: 'relationship', text: 'Steve resented Carmine.' }] };
const carmine = { id: 'carmine', name: 'Carmine', kind: 'person', attributes: { location: 'the bridge' },
  notes: [{ id: 'grudge', category: 'relationship', text: 'Steve resented Carmine.' }] };
const bridge = { id: 'bridge', name: 'Old Bridge', kind: 'place', attributes: { description: 'Cracked stone.' }, notes: [] };
const world = { data: { view: 'world', empty: 'Nothing yet.', sections: [
  { id: 'people', title: 'People', records: [carmine] },
  { id: 'places', title: 'Places', records: [bridge] },
  { id: 'items', title: 'Items', records: [] },
  { id: 'notes', title: 'Notes', notes: [{ id: 'rumour', category: 'continuity', text: 'Storms are coming.' }] },
] } };

test('the Party lists the Player Character first, marked, with attributes and escaped names', () => {
  const html = renderCampaignRecordsPanel({ data: { view: 'party', records: [mara, steve] } });
  // Each party member has a slot for a picture; people in the World have none.
  assert.equal(html.match(/class="character-face" data-portrait-actor=/g).length, 2);
  assert.doesNotMatch(renderCampaignRecordsPanel(world), /character-face/);
  assert.ok(html.indexOf('pc-mara') < html.indexOf('companion-steve'));
  assert.match(html, /<strong>Mara<\/strong><span>You<\/span>/);
  assert.match(html, /Carrying<\/span><span>lantern, letters/);
  assert.match(html, /Steve &#60;the smith&#62;/);
  assert.doesNotMatch(html, /<the smith>/);
  assert.match(html, /Relationship<\/span> Steve resented Carmine\./);
});

test('an empty Party or World says so', () => {
  assert.match(renderCampaignRecordsPanel({ data: { view: 'party', records: [], empty: 'Your party will appear here.' } }),
    /panel-empty">Your party will appear here\./);
  assert.match(renderCampaignRecordsPanel({ data: { view: 'world', sections: [], empty: 'Nothing yet.' } }),
    /panel-empty">Nothing yet\./);
});

test('the World shows its sections, skips empty ones, and lists unattached notes', () => {
  const html = renderCampaignRecordsPanel(world);
  assert.match(html, /data-records-section="people"/);
  assert.match(html, /data-records-section="places"/);
  assert.doesNotMatch(html, /data-records-section="items"/);
  assert.match(html, /Storms are coming\./);
  assert.match(html, /data-records-filter/);
});

test('the World filter hides records that do not match, and still applies after a redraw', () => {
  const input = { value: 'bridge', matches: (selector) => selector === '[data-records-filter]', parentElement: null };
  const hidden = [];
  const document = { querySelectorAll: (selector) => selector === '[data-record-search]'
    ? [{ getAttribute: () => 'carmine the bridge', set hidden(value) { hidden.push(['carmine', value]); } },
      { getAttribute: () => 'old bridge cracked stone.', set hidden(value) { hidden.push(['bridge', value]); } },
      { getAttribute: () => 'someone else', set hidden(value) { hidden.push(['else', value]); } }] : [] };
  input.parentElement = document;
  listeners.input({ target: input });
  assert.deepEqual(hidden, [['carmine', false], ['bridge', false], ['else', true]]);
  const redrawn = renderCampaignRecordsPanel({ data: { view: 'world', sections: [
    { id: 'people', title: 'People', records: [{ id: 'x', name: 'Someone', kind: 'person', attributes: {}, notes: [] }] },
    { id: 'places', title: 'Places', records: [bridge] },
  ] } });
  assert.match(redrawn, /data-record-id="x"[^>]* hidden>/);
  assert.match(redrawn, /data-records-section="people" hidden>/);
  assert.doesNotMatch(redrawn, /data-record-id="bridge"[^>]* hidden>/);
  assert.match(redrawn, /value="bridge"/);
  // The Party is never filtered.
  assert.doesNotMatch(renderCampaignRecordsPanel({ data: { view: 'party', records: [steve] } }), / hidden>/);
  listeners.input({ target: { ...input, value: '' } });
});

test('an opened record stays open when the panel is drawn again', () => {
  listeners.toggle({ target: { getAttribute: () => 'bridge', open: true } });
  assert.match(renderCampaignRecordsPanel(world), /data-record-id="bridge"[^>]* open/);
  listeners.toggle({ target: { getAttribute: () => 'bridge', open: false } });
  assert.doesNotMatch(renderCampaignRecordsPanel(world), /data-record-id="bridge"[^>]* open/);
});

test('a capped World says how many known records it leaves out, even while filtering (#722)', () => {
  const plain = renderCampaignRecordsPanel(world);
  assert.doesNotMatch(plain, /data-records-omitted/);
  const capped = renderCampaignRecordsPanel({ data: { ...world.data, omitted: 12 } });
  assert.match(capped, /<p class="records-omitted" data-records-omitted>12 more people, places and things your character knows about/);
  assert.ok(capped.indexOf('data-records-filter') < capped.indexOf('data-records-omitted'));
  assert.ok(capped.indexOf('data-records-omitted') < capped.indexOf('data-records-section'));
  assert.match(renderCampaignRecordsPanel({ data: { ...world.data, omitted: 1 } }), /1 more person, place or thing/);
  assert.doesNotMatch(renderCampaignRecordsPanel({ data: { ...world.data, omitted: '<b>' } }), /data-records-omitted/);
  listeners.input({ target: { matches: () => true, value: 'carmine', parentElement: { querySelectorAll: () => [] } } });
  assert.match(renderCampaignRecordsPanel({ data: { ...world.data, omitted: 3 } }), /data-records-omitted>3 more/);
  listeners.input({ target: { matches: () => true, value: '', parentElement: { querySelectorAll: () => [] } } });
});
