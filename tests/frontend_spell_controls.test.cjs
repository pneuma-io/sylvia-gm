// @ts-check
// Casting from the panels on an SRD Lite fight: the Combat map's acting character starts on the
// player's creature whose turn it is, a Character panel spell card readies its spell for its own
// character (and says why when it can't), choosing an actor keeps the target, the Queue button
// follows Sylvia's rules check, and a panel read begun earlier never replaces a newer one.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { runFrontend } = require('./frontend_sources.cjs');

const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));

function setup({ queueing = false } = {}) {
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
  runFrontend(context, {
    expose: {
      spellQA: [
        'state',
        'panelMarkup',
        'tacticalSelection',
        'tacticalActorChoice',
        'tacticalTargetSelection',
        'panelActionBlockedReason',
        'spellCardBlockedReason',
        'selectionCheckKey',
        'spellCardSelection',
        'panelActionCheckKey',
      ],
    },
    // The real renderRulesetPanels is kept for the read-order test; drawing only records.
    inject: [
      [
        'renderRulesetPanels',
        'window.spellQA = { renderRulesetPanels, readRulesetPanels }; ' +
          'renderRulesetPanelProjection = (projection) => { (globalThis.drawn ||= []).push(projection); };',
      ],
    ],
  });
  const api = context.window.spellQA;
  const projection = JSON.parse(JSON.stringify(fixture));
  const map = projection.surfaces.find((/** @type {any} */ surface) => surface.renderer === 'coordinate_map');
  map.actions = map.actions.filter((/** @type {any} */ action) => action.intent !== 'cast_spell');
  map.actions.push({
    id: 'cast',
    intent: 'cast_spell',
    label: 'Cast a spell',
    available: true,
    checks_required: true,
    actor_reference: 'participant_ref',
    target_reference: 'participant_ref',
    bindings: { caster: 'actor', caster_state: 'actor', target: 'target', spell: 'spell', slot_resource: 'slot' },
    params: { verbal_component_available: true },
    spatial_preview: 'segment',
  });
  const hero = map.data.entities.find((/** @type {any} */ entity) => entity.id === 'hero');
  hero.castable_spells = [
    { spell: 'vicious_mockery', label: 'Vicious Mockery', slots: ['cantrip'] },
    { spell: 'healing_word', label: 'Healing Word', slots: ['spell_slot_1', 'spell_slot_2'] },
  ];
  const sheet = projection.surfaces.find((/** @type {any} */ surface) => surface.renderer === 'unit_list');
  sheet.data.entities.hero.resources = { ...(sheet.data.entities.hero.resources || {}), spell_slot_1: 2 };
  const combat = projection.surfaces.find((/** @type {any} */ surface) => surface.renderer === 'encounter').data.combat;
  Object.assign(api.state, {
    activeCampaignId: projection.campaign_id,
    activeSessionId: 'gm',
    activeSessionRole: 'dm',
    panelProjection: projection,
  });
  if (queueing) api.state.bridge = { compose_action_sequence() {}, action_sequence() {} };
  return {
    api,
    context,
    projection,
    map,
    sheet,
    combat,
    cast: map.actions.find((/** @type {any} */ a) => a.id === 'cast'),
  };
}

test('the acting character starts on the player’s creature whose turn it is, with no token click', () => {
  const { api, map } = setup();
  assert.equal(api.state.tacticalSelections[map.id], undefined);
  assert.equal(api.tacticalSelection(map).actor, 'hero');
  assert.doesNotMatch(api.panelMarkup(map), /Choose an acting character on the map/);
});

test('on an enemy’s turn the map keeps no other default, and the next player turn takes the actor again', () => {
  const { api, map, combat } = setup();
  Object.assign(combat, { current_actor: 'guard', active_actor: 'guard' });
  assert.equal(api.tacticalSelection(map).actor ?? null, null);
  Object.assign(combat, { current_actor: 'hero', active_actor: 'hero', round: 2 });
  assert.equal(api.tacticalSelection(map).actor, 'hero');
});

test('a choice of actor lasts for its turn, then the turn’s creature acts again', () => {
  const { api, map, combat } = setup();
  map.data.entities.push({
    ...map.data.entities.find((/** @type {any} */ e) => e.id === 'hero'),
    id: 'ally',
    actor_ref: 'ally',
  });
  api.state.panelProjection.player_control.actors.push({ id: 'ally', name: 'Ally' });
  Object.assign(api.tacticalSelection(map), api.tacticalActorChoice(map, 'ally'));
  assert.equal(api.tacticalSelection(map).actor, 'ally');
  Object.assign(combat, { round: 2 });
  assert.equal(api.tacticalSelection(map).actor, 'hero');
});

test('choosing the actor keeps a valid target', () => {
  const { api, map } = setup();
  Object.assign(api.tacticalSelection(map), api.tacticalTargetSelection(map, 'guard'));
  Object.assign(api.tacticalSelection(map), api.tacticalActorChoice(map, 'hero'));
  assert.equal(api.tacticalSelection(map).target, 'guard');
  // A target that leaves the map is dropped; the actor stays.
  map.data.map_revision += 1;
  map.data.entities = map.data.entities.filter((/** @type {any} */ e) => e.id !== 'guard');
  assert.equal(api.tacticalSelection(map).target, null);
  assert.equal(api.tacticalSelection(map).actor, 'hero');
});

test('Character panel spell cards are ready on the caster’s turn, without the map’s acting selection', () => {
  const { api, sheet, map } = setup();
  api.state.tacticalSelections[map.id] = { map_revision: map.data.map_revision, actor: null, actor_turn: '"chosen"' };
  const html = api.panelMarkup(sheet);
  const cards = [
    ...html.matchAll(/<button type="button" class="grim-spell([^"]*)"[^>]*data-grimoire-spell="([^"]+)"[^>]*>/g),
  ];
  assert.deepEqual(
    cards.map((match) => [match[2], match[1].includes('is-off'), /aria-disabled/.test(match[0])]),
    [
      ['vicious_mockery', false, false],
      ['healing_word', false, false],
    ],
  );
  assert.match(html, /data-grimoire-actor="hero"/);
});

test('a spell card that can’t be cast says why: another creature’s turn, Sylvia responding, no slot left', () => {
  const { api, map, cast, combat, sheet } = setup();
  const entity = sheet.data.entities.hero;
  const why = (/** @type {any} */ choice) => api.spellCardBlockedReason(map, cast, 'hero', choice, entity);
  assert.equal(why({ spell: 'vicious_mockery', slot: 'cantrip' }), '');
  entity.resources.spell_slot_1 = 0;
  assert.equal(why({ spell: 'healing_word', slot: 'spell_slot_1' }), 'No spell slot 1 left.');
  Object.assign(combat, { current_actor: 'guard', active_actor: 'guard' });
  assert.match(why({ spell: 'vicious_mockery', slot: 'cantrip' }), /^Waiting for .+’s turn\.$/);
  const html = api.panelMarkup(sheet);
  assert.match(html, /<p class="grim-book-why" role="note">Waiting for .+’s turn\.<\/p>/);
  assert.match(html, /aria-disabled="true" title="Waiting for/);
  Object.assign(combat, { current_actor: 'hero', active_actor: 'hero' });
  api.state.panelCommitPending = true;
  assert.equal(why({ spell: 'vicious_mockery', slot: 'cantrip' }), 'Sending your last action…');
});

test('with a target picked, a spell card takes the rules check’s refusal as its reason', () => {
  const { api, map, cast, sheet } = setup();
  Object.assign(api.tacticalSelection(map), api.tacticalTargetSelection(map, 'guard'));
  const choice = { spell: 'vicious_mockery', slot: 'cantrip' };
  const key = api.selectionCheckKey(map, cast, api.spellCardSelection(map, cast, 'hero', choice));
  api.state.panelActionChecks.set(key, {
    available: false,
    reason: 'Casting needs this creature’s available combat action.',
  });
  assert.equal(
    api.spellCardBlockedReason(map, cast, 'hero', choice, sheet.data.entities.hero),
    'Casting needs this creature’s available combat action.',
  );
});

test('Queue follows the rules check, with its reason, unless an earlier queued step changes what it checks', () => {
  const { api, map, cast } = setup({ queueing: true });
  Object.assign(api.tacticalSelection(map), api.tacticalTargetSelection(map, 'guard'));
  api.state.tacticalViews[map.id] = {
    previewActionId: 'cast',
    castChoice: { spell: 'vicious_mockery', slot: 'cantrip' },
  };
  const key = api.panelActionCheckKey(map, cast);
  assert.equal(api.panelActionBlockedReason(map, cast), '');
  api.state.panelActionChecks.set(key, {
    available: false,
    reason: 'Casting needs this creature’s available combat action.',
  });
  assert.equal(api.panelActionBlockedReason(map, cast), 'Casting needs this creature’s available combat action.');
  assert.match(
    api.panelMarkup(map),
    /data-panel-action-id="cast" disabled title="Casting needs this creature’s available combat action\." aria-description="Casting needs/,
  );
  api.state.actionSequence = {
    session_id: 'gm',
    status: 'pending',
    steps: [{ step_id: 'one', status: 'pending', actor: 'hero' }],
  };
  assert.equal(api.panelActionBlockedReason(map, cast), '');
});

test('the Queue button is off with a reason while Sylvia is responding, never silently', () => {
  const { api, map, cast } = setup({ queueing: true });
  api.state.panelIntentPending = { campaignId: api.state.activeCampaignId, sessionId: 'gm' };
  assert.equal(api.panelActionBlockedReason(map, cast), 'Sending your last action…');
  api.state.panelIntentPending = null;
  cast.available = false;
  assert.equal(api.panelActionBlockedReason(map, cast), 'Not available right now.');
});

test('a panel read begun before a newer one never replaces it, even when it answers last', async () => {
  const { api, context, projection } = setup();
  /** @type {((value: any) => void)[]} */
  const answers = [];
  api.state.bridge = {
    campaign_panels: () => new Promise((resolve) => answers.push(resolve)),
  };
  context.drawn = [];
  // The poll reads the panels while Sylvia is still responding (every action off) ...
  const early = api.readRulesetPanels(projection.campaign_id);
  // ... the response ends and the page reads them again, and that read answers first ...
  const settled = api.renderRulesetPanels(projection.campaign_id);
  const live = JSON.parse(JSON.stringify(projection));
  answers[1](live);
  await settled;
  // ... then the poll draws its earlier read.
  const busy = JSON.parse(JSON.stringify(projection));
  busy.surfaces.forEach((/** @type {any} */ surface) =>
    (surface.actions || []).forEach((/** @type {any} */ a) => (a.available = false)),
  );
  answers[0](busy);
  await api.renderRulesetPanels(projection.campaign_id, false, null, early);
  assert.equal(context.drawn.length, 1);
  assert.equal(context.drawn[0], live);
});
