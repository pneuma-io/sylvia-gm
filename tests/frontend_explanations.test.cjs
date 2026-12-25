// @ts-check
// What the panels say a control, a condition or an item does: the Ruleset's own text, from whichever
// panel declares it, with a button's reason first when it is off. The page has no text of its own, so
// a thing the Ruleset doesn't explain keeps the markup it had.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { runFrontend } = require('./frontend_sources.cjs');

const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));

/** @param {Record<string, Record<string, string>> | null} explanations */
function setup(explanations) {
  /** @type {any} */
  const context = {
    window: {
      SylviaPanelHost: {
        create: () => ({
          snapshot: () => null,
          choose() {},
          effectRevision: () => null,
          effects: { preferences: () => ({ visual: 'off', volume: 0, muted: true }) },
        }),
      },
    },
    document: { addEventListener() {} },
    localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  };
  const names = ['state', 'conditionPanelMarkup', 'controlState', 'panelMarkup', 'markSpellCard'];
  runFrontend(context, { expose: { aboutQA: names } });
  const api = context.window.aboutQA;
  const projection = JSON.parse(JSON.stringify(fixture));
  const find = (/** @type {string} */ renderer) =>
    projection.surfaces.find((/** @type {any} */ surface) => surface.renderer === renderer);
  if (explanations) find('unit_list').data.explanations = explanations;
  Object.assign(api.state, {
    activeCampaignId: projection.campaign_id,
    activeSessionId: 'gm',
    activeSessionRole: 'dm',
    panelProjection: projection,
  });
  return { api, map: find('coordinate_map'), sheet: find('unit_list') };
}

test('a text declared on one panel is shown on every panel, and a panel’s own text comes first', () => {
  const { api, map, sheet } = setup({ controls: { dash: 'Move once more.' }, conditions: { prone: 'On the ground.' } });
  const dash = map.actions.find((/** @type {any} */ action) => action.id === 'dash');
  assert.match(api.controlState(map, dash, ''), /data-explain="Move once more\." data-explain-name="Dash"/);
  assert.match(api.controlState({ ...sheet, data: { explanations: { controls: { dash: 'Run.' } } } }, dash, ''), /"Run\."/);
  const markup = api.conditionPanelMarkup({ conditions: ['prone', 'stunned'] });
  assert.match(markup, /<button type="button" class="panel-condition" data-explain-press[^>]*data-explain="On the ground\."[^>]*>prone</);
  assert.match(markup, /<span class="panel-condition">stunned<\/span>/, 'no text: the name alone');
});

test('a button that is off says why before what it does, and only one of its texts is a tooltip', () => {
  const { api, map } = setup({ controls: { dash: 'Move once more.' } });
  const dash = map.actions.find((/** @type {any} */ action) => action.id === 'dash');
  const off = api.controlState(map, dash, 'No action left.');
  assert.match(off, /^disabled title="No action left\.\nMove once more\." aria-description="No action left\. Move once more\."$/);
  assert.doesNotMatch(api.controlState(map, dash, ''), /title=/);
});

test('a text is a Ruleset’s own words: escaped, and never a name the page’s objects happen to have', () => {
  const { api, map } = setup({ controls: { dash: '<b>Run</b> "fast"' }, conditions: {} });
  const dash = map.actions.find((/** @type {any} */ action) => action.id === 'dash');
  assert.match(api.controlState(map, dash, ''), /data-explain="&lt;b&gt;Run&lt;\/b&gt; &quot;fast&quot;"/);
  assert.equal(
    api.conditionPanelMarkup({ conditions: ['constructor'] }),
    '<div class="panel-condition-list"><span class="panel-condition">constructor</span></div>',
  );
});

test('a Ruleset that explains nothing draws the same map as before', () => {
  const { api, map } = setup(null);
  const markup = api.panelMarkup(map);
  assert.match(markup, /data-tactical-action="dash"[^>]*title="Dash"/);
  assert.doesNotMatch(markup, /data-explain/);
});

test('a spell card whose check answers later keeps what the spell does beside the new reason', () => {
  const { api } = setup(null);
  /** @type {any} */
  const card = {
    dataset: { about: 'A bolt of fire.', aboutName: 'Fire Bolt', explain: 'A bolt of fire.' },
    attributes: {},
    classList: { toggle() {} },
    querySelector: () => null,
    setAttribute(/** @type {string} */ name, /** @type {string} */ value) {
      this.attributes[name] = value;
    },
    removeAttribute() {},
  };
  api.markSpellCard(card, 'No action left.');
  assert.equal(card.dataset.explainReason, 'No action left.');
  assert.equal(card.title, '');
  assert.equal(card.attributes['aria-description'], 'No action left. A bolt of fire.');
  api.markSpellCard(card, '');
  assert.equal(card.dataset.explainReason, '');
  assert.equal(card.attributes['aria-description'], 'A bolt of fire.');
});
