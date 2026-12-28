// @ts-check
// Casting from the panels on an SRD Lite fight: the Combat map's acting character starts on the
// player's creature whose turn it is, a Character panel spell card readies its spell for its own
// character (and says why when it can't), choosing an actor keeps the target, the Queue button
// follows Sylvia's rules check and what the steps already queued will spend, the Character panel
// opens on the creature whose turn begins, and a panel read begun earlier never replaces a newer one.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { runFrontend } = require('./frontend_sources.cjs');

const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));

/**
 * The owner's answer for the controls of the hero: each entry is one option of the Combat map
 * unless it names another surface.
 * @param {any} api @param {any[]} options @param {any} [extra]
 */
function ownerAnswers(api, options, extra = {}) {
  const { campaign_id, revision, surfaces } = api.state.panelProjection;
  const map = surfaces.find((/** @type {any} */ surface) => surface.renderer === 'coordinate_map').id;
  const list = options.map((item) => ({ surface: map, granted: true, asks_gm: false, cost_declared: true, available: true, ...item }));
  api.state.panelOptions = {
    campaign_id,
    revision,
    closed: null,
    queue_asked: api.queueAsked(),
    characters: [{ id: 'hero', turn: [], options: list }],
    shared: [],
    ...extra,
  };
}

function setup({ queueing = false } = {}) {
  /** @type {any} */
  const context = {
    window: {
      SylviaPanelHost: {
        create: () => ({
          snapshot: () => null,
          publish: async () => {
            context.published = (context.published || 0) + 1;
          },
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
        'queueAsked',
        'spellCardBlockedReason',
        'readySlot',
        'selectionCheckKey',
        'spellCardSelection',
        'tacticalActionSelection',
        'tacticalSelectionGuidance',
        'panelActionCheckKey',
        'characterInspection',
        'actionReadinessMarkup',
      ],
    },
    // The real renderRulesetPanels is kept for the read-order test; drawing only records.
    inject: [
      [
        'renderRulesetPanels',
        'window.spellQA = { renderRulesetPanels, readRulesetPanels }; ' +
          'renderRulesetPanelProjection = (projection) => { (globalThis.drawn ||= []).push(projection); }; ' +
          'checkButtons = async () => { globalThis.checked = (globalThis.checked || 0) + 1; };',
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

test('a group cast lists one card, toggles recipients, and drops the list after a map change', () => {
  const { api, map, cast } = setup({ queueing: true });
  const group = {
    ...cast,
    id: 'group',
    bindings: { caster: 'actor', targets: 'targets', spell: 'spell', slot_resource: 'slot' },
  };
  map.actions.push(group);
  const actor = map.data.entities.find((/** @type {any} */ item) => item.id === 'hero');
  actor.castable_spells = [
    { spell: 'ward', label: 'Ward', slots: ['cantrip'], targeting: { action: 'group', limits: { cantrip: 2 } } },
  ];
  api.state.tacticalViews[map.id] = { previewActionId: 'group', castChoice: { spell: 'ward', slot: 'cantrip' } };
  assert.equal((api.panelMarkup(map).match(/data-cast-spell="ward"/g) || []).length, 1);
  assert.match(api.panelActionBlockedReason(map, group), /target/i);
  const other = map.data.entities.find((/** @type {any} */ e) => e.id !== 'hero').id;
  const toggle = (/** @type {string} */ id) =>
    Object.assign(api.tacticalSelection(map), api.tacticalTargetSelection(map, id));
  toggle('hero');
  toggle(other);
  const queued = api.tacticalActionSelection(map, group);
  assert.deepEqual(Array.from(queued.targets), ['hero', other]);
  assert.match(api.panelMarkup(map), /2 of 2/);
  toggle('hero');
  assert.deepEqual(Array.from(api.tacticalActionSelection(map, group).targets), [other]);
  assert.deepEqual(Array.from(queued.targets), ['hero', other]);
  map.data.map_revision++;
  assert.match(api.tacticalSelectionGuidance(map, group), /target/i);
});

test('self, point and directional casts bind only their declared inputs and preview the selected area', () => {
  const { api, map, cast } = setup({ queueing: true });
  const hero = map.data.entities.find((/** @type {any} */ item) => item.id === 'hero');
  const { target, ...bindings } = cast.bindings;
  const own = { ...cast, id: 'self', bindings };
  const area = { ...cast, id: 'area', bindings: { ...bindings, origin: 'aim_point' } };
  const wave = { ...cast, id: 'wave', bindings: { ...bindings, direction: 'orientation' } };
  map.actions.push(own, area, wave);
  hero.castable_spells = [own, area, wave].map((a) => ({
    spell: a.id,
    label: a.id,
    slots: ['cantrip'],
    targeting: { action: a.id, shape: a === wave ? 'cube' : a === area ? 'sphere' : undefined, size: 10 },
  }));
  const choose = (/** @type {any} */ action) => {
    api.state.tacticalViews[map.id] = { previewActionId: action.id, castChoice: { spell: action.id, slot: 'cantrip' } };
  };
  choose(own);
  assert.equal(api.tacticalSelectionGuidance(map, own), null);
  assert.equal('target' in api.tacticalActionSelection(map, own), false);
  choose(area);
  assert.match(api.tacticalSelectionGuidance(map, area), /point/i);
  api.tacticalSelection(map).aim_point = [hero.position[0] + 5, hero.position[1], 0];
  assert.match(api.panelMarkup(map), /data-cast-area="sphere"/);
  choose(wave);
  assert.deepEqual(Array.from(api.tacticalActionSelection(map, wave).orientation), [1, 0]);
  assert.match(api.panelMarkup(map), /data-cast-area="cube"/);
});

test('a spell thrown at a creature that bursts around it previews the burst from the edge of its circle', () => {
  const { api, map, cast } = setup({ queueing: true });
  const hero = map.data.entities.find((/** @type {any} */ item) => item.id === 'hero');
  const target = map.data.entities.find((/** @type {any} */ item) => item.id !== 'hero');
  hero.castable_spells = [
    {
      spell: 'shard',
      label: 'Shard',
      slots: ['spell_slot_1'],
      targeting: { action: cast.id, shape: 'sphere', size: 5 },
    },
  ];
  api.state.tacticalViews[map.id] = {
    previewActionId: cast.id,
    castChoice: { spell: 'shard', slot: 'spell_slot_1' },
  };
  assert.match(api.panelMarkup(map), /Choose a target · 5 \S+ around it<\//);
  assert.doesNotMatch(api.panelMarkup(map), /data-cast-area/);
  Object.assign(api.tacticalSelection(map), api.tacticalTargetSelection(map, target.id));
  const radius = (/** @type {number} */ diameter) => {
    target.occupied_space = { status: 'declared', diameter };
    return Number(api.panelMarkup(map).match(/data-cast-area="around"[^>]* r="([\d.]+)"/)?.[1]);
  };
  // 2.5 ft of circle and 5 ft of burst, then 5 ft of circle: a third wider.
  assert.ok(radius(5) > 0);
  assert.ok(Math.abs(radius(10) / radius(5) - 10 / 7.5) < 1e-9);
  assert.match(api.panelMarkup(map), /Target: [^·]+ · 5 \S+ around it<\//);
  assert.equal(api.tacticalActionSelection(map, cast).target, target.id);
});

test('a cylinder previews its circle at the chosen point, and a line runs from the caster 5 feet wide', () => {
  const { api, map, cast } = setup({ queueing: true });
  const hero = map.data.entities.find((/** @type {any} */ item) => item.id === 'hero');
  const { target, ...bindings } = cast.bindings;
  const ball = { ...cast, id: 'ball', bindings: { ...bindings, origin: 'aim_point' } };
  const pillar = { ...cast, id: 'pillar', bindings: { ...bindings, origin: 'aim_point' } };
  const bolt = { ...cast, id: 'bolt', bindings: { ...bindings, direction: 'orientation' } };
  map.actions.push(ball, pillar, bolt);
  hero.castable_spells = [
    [ball, 'sphere', 10],
    [pillar, 'cylinder', 10],
    [bolt, 'line', 100],
  ].map(([a, shape, size]) => ({
    spell: a.id,
    label: a.id,
    slots: ['cantrip'],
    targeting: { action: a.id, shape, size },
  }));
  const choose = (/** @type {any} */ action) => {
    api.state.tacticalViews[map.id] = { previewActionId: action.id, castChoice: { spell: action.id, slot: 'cantrip' } };
  };
  const radius = (/** @type {string} */ shape) =>
    Number(api.panelMarkup(map).match(new RegExp(`data-cast-area="${shape}"[^>]* r="([\\d.]+)"`))?.[1]);
  choose(pillar);
  assert.match(api.tacticalSelectionGuidance(map, pillar), /point/i);
  api.tacticalSelection(map).aim_point = [hero.position[0] + 10, hero.position[1], 0];
  choose(ball);
  const sphere = radius('sphere');
  choose(pillar);
  assert.match(api.panelMarkup(map), /Choose a center · 10 \S+ cylinder preview/);
  assert.ok(sphere > 0);
  assert.equal(radius('cylinder'), sphere, 'a cylinder of the same size covers the same circle');
  choose(bolt);
  assert.deepEqual(Array.from(api.tacticalActionSelection(map, bolt).orientation), [1, 0]);
  assert.match(api.panelMarkup(map), /Choose a direction · 100 \S+ line preview/);
  const points = api
    .panelMarkup(map)
    .match(/data-cast-area="line"[^>]* points="([^"]+)"/)?.[1]
    .split(' ')
    .map((p) => p.split(',').map(Number));
  assert.equal(points.length, 4);
  const length = points[2][0] - points[0][0],
    width = points[1][1] - points[0][1];
  assert.ok(width > 0);
  assert.equal(length / width, 20, '100 feet long and 5 feet wide');
  assert.equal(length, sphere * 10, 'the same scale as the sphere');
});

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

test('a spell card that can’t be cast says why, in the owner’s words for that spell and slot', () => {
  const { api, map, cast, sheet } = setup();
  const why = (/** @type {any} */ choice) => api.spellCardBlockedReason(map, cast, 'hero', choice);
  const cantrip = { spell: 'vicious_mockery', slot: 'cantrip' };
  const word = { spell: 'healing_word', slot: 'spell_slot_1' };
  assert.equal(why(cantrip), '');
  ownerAnswers(api, [
    {
      action: 'cast',
      casts: [
        { ...cantrip, available: true },
        { ...word, available: false, reason: 'No embers left.' },
      ],
    },
  ]);
  assert.equal(why(cantrip), '');
  assert.equal(why(word), 'No embers left.');
  const closed = 'Waiting for the guard’s turn.';
  ownerAnswers(api, [{ action: 'cast', available: false, reason: closed }], { closed });
  assert.equal(why(cantrip), closed);
  const html = api.panelMarkup(sheet);
  assert.match(html, /<p class="grim-book-why" role="note">Waiting for the guard’s turn\.<\/p>/);
  assert.match(html, /aria-disabled="true" title="Waiting for/);
  ownerAnswers(api, [{ action: 'cast' }]);
  api.state.panelCommitPending = true;
  assert.equal(why(cantrip), 'Sending your last action…');
});

test('a spell is readied with its lowest slot the owner allows, or its lowest', () => {
  const { api, map, cast, sheet } = setup();
  const spell = 'healing_word';
  const choice = { spell, slots: ['spell_slot_1', 'spell_slot_2'] };
  // The slot on the character sheet's own card for the spell.
  const card = () =>
    api.panelMarkup(sheet).split(`data-grimoire-spell="${spell}" data-grimoire-slot="`)[1]?.split('"')[0];
  const answer = (/** @type {boolean} */ second) =>
    ownerAnswers(api, [
      {
        action: 'cast',
        casts: [
          { spell, slot: 'spell_slot_1', available: false, reason: 'None left.' },
          { spell, slot: 'spell_slot_2', available: second },
        ],
      },
    ]);
  assert.equal(api.readySlot(map, cast, 'hero', choice), 'spell_slot_1');
  assert.equal(card(), choice.slots[0]);
  answer(true);
  assert.equal(api.readySlot(map, cast, 'hero', choice), 'spell_slot_2');
  assert.equal(card(), choice.slots[1]);
  answer(false);
  assert.equal(api.readySlot(map, cast, 'hero', choice), 'spell_slot_1');
});

test('with a target picked, a spell card takes the rules check’s refusal as its reason', () => {
  const { api, map, cast } = setup();
  Object.assign(api.tacticalSelection(map), api.tacticalTargetSelection(map, 'guard'));
  const choice = { spell: 'vicious_mockery', slot: 'cantrip' };
  const key = api.selectionCheckKey(map, cast, api.spellCardSelection(map, cast, 'hero', choice));
  api.state.panelActionChecks.set(key, {
    available: false,
    reason: 'Casting needs this creature’s available combat action.',
  });
  assert.equal(
    api.spellCardBlockedReason(map, cast, 'hero', choice),
    'Casting needs this creature’s available combat action.',
  );
});

test('Queue follows the rules check, with its reason, and a queue that changed is asked about again', () => {
  const { api, map, cast } = setup({ queueing: true });
  Object.assign(api.tacticalSelection(map), api.tacticalTargetSelection(map, 'guard'));
  api.state.tacticalViews[map.id] = {
    previewActionId: 'cast',
    castChoice: { spell: 'vicious_mockery', slot: 'cantrip' },
  };
  ownerAnswers(api, [{ action: 'cast' }]);
  const refuse = () =>
    api.state.panelActionChecks.set(api.panelActionCheckKey(map, cast), {
      available: false,
      reason: 'Casting needs this creature’s available combat action.',
    });
  assert.equal(api.panelActionBlockedReason(map, cast), '');
  refuse();
  assert.equal(api.panelActionBlockedReason(map, cast), 'Casting needs this creature’s available combat action.');
  assert.match(
    api.panelMarkup(map),
    /data-panel-action-id="cast" disabled title="Casting needs this creature’s available combat action\." aria-description="Casting needs/,
  );
  // The answer was for an empty queue. With a step ahead the owner is asked again ...
  const asking = 'Checking whether this action is available…';
  api.state.actionSequence = queue([step('one', map.id, 'move-walk', { aim_point: [5, 0, 0] })], 1);
  assert.equal(api.panelActionBlockedReason(map, cast), asking);
  ownerAnswers(api, [{ action: 'cast' }]);
  assert.equal(api.panelActionBlockedReason(map, cast), '');
  // ... its new answer holds, and one more step asks again.
  refuse();
  assert.equal(api.panelActionBlockedReason(map, cast), 'Casting needs this creature’s available combat action.');
  api.state.actionSequence = queue([step('one', map.id, 'move-walk'), step('two', map.id, 'dash')], 2);
  assert.equal(api.panelActionBlockedReason(map, cast), asking);
  ownerAnswers(api, [{ action: 'cast' }]);
  assert.equal(api.panelActionBlockedReason(map, cast), '');
});

/** @param {any[]} steps @param {number} [version] */
function queue(steps, version = 1) {
  return { session_id: 'gm', sequence_id: 'queue', version, status: 'ready', steps };
}
/** @param {string} id @param {string} surface @param {string} action @param {any} [selection] */
function step(id, surface, action, selection = {}) {
  return {
    step_id: id,
    status: 'pending',
    actor: 'hero',
    label: action,
    source: { kind: 'panel', surface_id: surface, action_id: action },
    selection,
  };
}

test('what the steps already queued will spend is the owner’s answer, drawn on every control it closes', () => {
  const { api, map, cast, sheet } = setup({ queueing: true });
  Object.assign(api.tacticalSelection(map), api.tacticalTargetSelection(map, 'guard'));
  api.state.tacticalViews[map.id] = {
    previewActionId: 'cast',
    castChoice: { spell: 'healing_word', slot: 'spell_slot_1' },
  };
  api.state.actionSequence = queue([step('one', map.id, 'cast', { spell: 'vicious_mockery', slot: 'cantrip' })]);
  const melee = map.actions.find((/** @type {any} */ a) => a.id === 'attack-melee-strength');
  const walk = map.actions.find((/** @type {any} */ a) => a.id === 'move-walk');
  // Where the Ruleset declares its costs the page adds nothing up.
  ownerAnswers(api, [{ action: 'cast' }, { action: melee.id }, { action: walk.id }]);
  assert.equal(api.panelActionBlockedReason(map, cast), '');
  assert.equal(api.panelActionBlockedReason(map, melee), '');
  const held = 'No action left after the steps already queued.';
  ownerAnswers(api, [
    { action: 'cast', available: false, reason: held },
    { action: melee.id, available: false, reason: held },
    { action: walk.id },
  ]);
  assert.equal(api.panelActionBlockedReason(map, cast), held);
  assert.equal(api.panelActionBlockedReason(map, melee), held);
  assert.equal(api.spellCardBlockedReason(map, cast, 'hero', { spell: 'healing_word', slot: 'spell_slot_1' }), held);
  assert.match(api.panelMarkup(sheet), /aria-disabled="true" title="No action left after the steps already queued\."/);
  // Looks off in the palette and says why, and can still be picked to look at.
  assert.match(
    api.panelMarkup(map),
    /class="map-action-choice is-off" data-tactical-action="attack-melee-strength"[^>]*title="[^"]*: No action left after the steps already queued\." aria-description="No action left/,
  );
  // Moving stays open, and still asks for its destination first.
  Object.assign(api.tacticalSelection(map), { target: null, aim_point: null });
  assert.equal(api.panelActionBlockedReason(map, walk), 'Choose a destination on the map.');
  Object.assign(api.tacticalSelection(map), { aim_point: [5, 5, 0] });
  assert.equal(api.panelActionBlockedReason(map, walk), '');
});

// ---- A Ruleset that declares no cost: the panels' hints and the queue still turn its controls off ----
/** The hero's record as the panels carry it. @param {any} api */
function recorded(api) {
  return api.state.panelProjection.surfaces.find((/** @type {any} */ item) => item.renderer === 'party').data.entities
    .hero;
}

test('a step already queued for the creature turns off what needs the same action, with what holds it', () => {
  const { api, map, cast, sheet } = setup({ queueing: true });
  Object.assign(api.tacticalSelection(map), api.tacticalTargetSelection(map, 'guard'));
  api.state.tacticalViews[map.id] = {
    previewActionId: 'cast',
    castChoice: { spell: 'healing_word', slot: 'spell_slot_1' },
  };
  api.state.actionSequence = queue([step('one', map.id, 'cast', { spell: 'vicious_mockery', slot: 'cantrip' })]);
  const held = 'Your action is already queued (Cast Vicious Mockery).';
  assert.equal(api.panelActionBlockedReason(map, cast), held);
  const melee = map.actions.find((/** @type {any} */ a) => a.id === 'attack-melee-strength');
  assert.equal(api.panelActionBlockedReason(map, melee), held);
  assert.equal(api.spellCardBlockedReason(map, cast, 'hero', { spell: 'healing_word', slot: 'spell_slot_1' }), held);
  const html = api.panelMarkup(sheet);
  assert.match(html, /aria-disabled="true" title="Your action is already queued \(Cast Vicious Mockery\)\."/);
  // Movement is not the action: moving after the cast stays open once a destination is picked.
  const walk = map.actions.find((/** @type {any} */ a) => a.id === 'move-walk');
  Object.assign(api.tacticalSelection(map), { target: null, aim_point: null });
  assert.equal(api.panelActionBlockedReason(map, walk), 'Choose a destination on the map.');
  Object.assign(api.tacticalSelection(map), { aim_point: [5, 5, 0] });
  assert.equal(api.panelActionBlockedReason(map, walk), '');
});

test('a spent action disables the right spell before targeting and after a queued move', () => {
  const { api, map, cast, combat, sheet } = setup({ queueing: true });
  const hero = recorded(api);
  sheet.data.spell_casting_times = { healing_word: 'bonus_action', vicious_mockery: 'action' };
  Object.assign(combat, { encounter_active: true, turn_active: true, active_actor: 'hero', action_available: false });
  hero.bonus_action_available = true;
  const why = (/** @type {string} */ spell) => api.spellCardBlockedReason(map, cast, 'hero', { spell });
  assert.match(why('vicious_mockery'), /action.*spent/i);
  assert.equal(why('healing_word'), '');
  api.state.actionSequence = queue([step('walk', map.id, 'move-walk')]);
  Object.assign(api.tacticalSelection(map), api.tacticalTargetSelection(map, 'guard'));
  api.state.tacticalViews[map.id] = {
    previewActionId: 'cast',
    castChoice: { spell: 'vicious_mockery', slot: 'cantrip' },
  };
  assert.match(api.panelActionBlockedReason(map, cast), /action.*spent/i);
  combat.action_available = true;
  hero.bonus_action_available = false;
  assert.equal(why('vicious_mockery'), '');
  assert.match(why('healing_word'), /bonus action.*spent/i);
});

test('a spell spends what its casting time does: a queued bonus-action spell leaves the action free', () => {
  const { api, map, cast, sheet } = setup({ queueing: true });
  sheet.data.spell_casting_times = { healing_word: 'bonus_action', vicious_mockery: 'action' };
  Object.assign(api.tacticalSelection(map), api.tacticalTargetSelection(map, 'guard'));
  const card = (/** @type {string} */ spell, /** @type {string} */ slot) =>
    api.spellCardBlockedReason(map, cast, 'hero', { spell, slot });
  api.state.actionSequence = queue([step('one', map.id, 'cast', { spell: 'vicious_mockery', slot: 'cantrip' })]);
  assert.equal(card('vicious_mockery', 'cantrip'), 'Your action is already queued (Cast Vicious Mockery).');
  assert.equal(card('healing_word', 'spell_slot_1'), '');
  api.state.actionSequence = queue([step('two', map.id, 'cast', { spell: 'healing_word', slot: 'spell_slot_1' })]);
  assert.equal(card('healing_word', 'spell_slot_1'), 'Your bonus action is already queued (Cast Healing Word).');
  assert.equal(card('vicious_mockery', 'cantrip'), '');
  // A spell the panels don't list takes an action.
  delete sheet.data.spell_casting_times;
  assert.equal(card('vicious_mockery', 'cantrip'), 'Your action is already queued (Cast Healing Word).');
});

test('move, then attack: a queued move leaves the attack open; a queued turn end closes everything', () => {
  const { api, map } = setup({ queueing: true });
  const melee = map.actions.find((/** @type {any} */ a) => a.id === 'attack-melee-strength');
  const walk = map.actions.find((/** @type {any} */ a) => a.id === 'move-walk');
  assert.equal(api.panelActionBlockedReason(map, melee), 'Choose a target on the map.');
  Object.assign(api.tacticalSelection(map), api.tacticalTargetSelection(map, 'guard'));
  api.state.actionSequence = queue([
    {
      ...step('one', map.id, 'move-walk', { aim_point: [5, 0, 0] }),
      preview: { summary: [{ label: 'Movement spent', value: 10 }] },
    },
  ]);
  assert.equal(api.panelActionBlockedReason(map, melee), '');
  // The queued move spends all 30 feet: no further move fits, the attack still does.
  api.state.actionSequence.steps[0].preview.summary[0].value = 30;
  assert.equal(api.panelActionBlockedReason(map, walk), 'Your movement is already queued.');
  assert.equal(api.panelActionBlockedReason(map, melee), '');
  api.state.actionSequence.steps.push(step('two', map.id, 'end-turn'));
  assert.equal(api.panelActionBlockedReason(map, melee), 'Your turn’s end is already queued (end-turn).');
});

test('a declared cost wins over the intent: a queued bonus action closes bonus actions only', () => {
  const { api, map } = setup({ queueing: true });
  map.actions.push(
    {
      id: 'inspire',
      intent: 'use_srd_feature',
      label: 'Inspire',
      available: true,
      cost: { economy: 'bonus_action' },
      bindings: { actor: 'actor' },
    },
    {
      id: 'rally',
      intent: 'use_srd_feature',
      label: 'Rally',
      available: true,
      cost: { economy: 'bonus_action' },
      bindings: { actor: 'actor' },
    },
  );
  const rally = map.actions.find((/** @type {any} */ a) => a.id === 'rally');
  const dash = map.actions.find((/** @type {any} */ a) => a.id === 'dash');
  api.state.actionSequence = queue([step('one', map.id, 'inspire')]);
  assert.equal(api.panelActionBlockedReason(map, rally), 'Your bonus action is already queued (inspire).');
  assert.equal(api.panelActionBlockedReason(map, dash), '');
});

test('an Attack action under way lets its remaining attacks queue', () => {
  const { api, map, combat } = setup({ queueing: true });
  const melee = map.actions.find((/** @type {any} */ a) => a.id === 'attack-melee-strength');
  Object.assign(api.tacticalSelection(map), api.tacticalTargetSelection(map, 'guard'));
  api.state.actionSequence = queue([step('one', map.id, 'attack-melee-strength', { target: 'guard' })]);
  assert.equal(api.panelActionBlockedReason(map, melee), 'Your action is already queued (attack-melee-strength).');
  combat.attacks_remaining = 1;
  assert.equal(api.panelActionBlockedReason(map, melee), '');
});

test('a spell card that can’t be cast says why: another creature’s turn, Sylvia responding, no slot left', () => {
  const { api, map, cast, combat, sheet } = setup();
  const entity = recorded(api);
  const why = (/** @type {any} */ choice) => api.spellCardBlockedReason(map, cast, 'hero', choice);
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

test('a control the owner says the character has is still held to its hint where the Ruleset declares no cost', () => {
  const { api, map, combat } = setup({ queueing: true });
  const melee = map.actions.find((/** @type {any} */ a) => a.id === 'attack-melee-strength');
  Object.assign(api.tacticalSelection(map), api.tacticalTargetSelection(map, 'guard'));
  api.state.actionSequence = queue([step('one', map.id, 'attack-melee-strength', { target: 'guard' })]);
  const why = (/** @type {any} */ answer) => {
    ownerAnswers(api, [{ action: melee.id, ...answer }]);
    return api.panelActionBlockedReason(map, melee);
  };
  assert.equal(why({ cost_declared: true }), '');
  assert.equal(why({ cost_declared: false }), 'Your action is already queued (attack-melee-strength).');
  // The hint only refuses: with room left, the owner's refusal stands.
  combat.attacks_remaining = 1;
  assert.equal(why({ cost_declared: false }), '');
  const reason = 'Your hands are full.';
  assert.equal(why({ cost_declared: false, available: false, reason }), reason);
});

test('a creature whose Speed is 0 is told why, and one that has walked its Speed that none is left', () => {
  const { api, map, combat } = setup();
  const walk = map.actions.find((/** @type {any} */ a) => a.id === 'move-walk');
  walk.cost = { economy: 'movement', when: 'own_turn' };
  recorded(api).movement_remaining = 30;
  const why = () => {
    ownerAnswers(api, [{ action: walk.id, cost_declared: false, available: false }]);
    return api.panelActionBlockedReason(map, walk);
  };
  // The rules name the condition; a spell that stops a creature without one leaves only the Speed to say.
  for (const [stopped, said] of [
    ['Grappled', 'Grappled: Speed is 0.'],
    ['Restrained', 'Restrained: Speed is 0.'],
    [true, 'Speed is 0.'],
  ]) {
    combat.active_actor_speed_zero = stopped;
    assert.equal(why(), said);
    assert.match(api.actionReadinessMarkup(recorded(api), 'hero'), />0 ft to move</);
  }
  // Let go of, it has the movement it had.
  combat.active_actor_speed_zero = false;
  assert.match(api.actionReadinessMarkup(recorded(api), 'hero'), />30 ft to move</);
  recorded(api).movement_remaining = 0;
  assert.equal(why(), 'No movement left.');
});

test('in a fight the Character panel opens on the player’s creature whose turn begins; a choice lasts the turn', () => {
  const { api, sheet, combat } = setup();
  api.state.panelProjection.player_control.actors.push({ id: 'ally', name: 'Ally' });
  sheet.data.participants = [...(sheet.data.participants || []), { id: 'ally', data: { name: 'Ally' } }];
  sheet.data.entities.ally = { ...sheet.data.entities.hero, name: 'Ally' };
  assert.equal(api.characterInspection().id, 'hero');
  api.characterInspection().id = 'ally';
  assert.equal(api.characterInspection().id, 'ally');
  Object.assign(combat, { current_actor: 'guard', active_actor: 'guard' });
  assert.equal(api.characterInspection().id, 'ally');
  Object.assign(combat, { current_actor: 'hero', active_actor: 'hero', round: 2 });
  assert.equal(api.characterInspection().id, 'hero');
});

test('the Queue button is off with a reason while Sylvia is responding, never silently', () => {
  const { api, map, cast } = setup({ queueing: true });
  api.state.panelIntentPending = { campaignId: api.state.activeCampaignId, sessionId: 'gm' };
  assert.equal(api.panelActionBlockedReason(map, cast), 'Sending your last action…');
  api.state.panelIntentPending = null;
  api.state.sequencePending = true;
  assert.equal(api.panelActionBlockedReason(map, cast), 'Sylvia is running your queued actions.');
  api.state.sequencePending = false;
  // Withdrawing the tool clears checks_required. A map preview still supplies its refusal.
  Object.assign(cast, { available: false, checks_required: false, map_preview_enabled: true });
  assert.equal(api.panelActionBlockedReason(map, cast), 'Not available right now.');
  const key = api.panelActionCheckKey(map, cast);
  api.state.panelActionChecks.set(key, { available: false, reason: 'Your action is spent.' });
  assert.equal(api.panelActionBlockedReason(map, cast), 'Your action is spent.');
  api.state.panelActionChecks.set(key, { available: true });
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

/**
 * A chat after its reply, with an owner that may still hold the campaign for work of its own: `held` turns
 * every button off, and the count moves whenever it changes. `busy` is false where they are off for another
 * reason, such as another creature's turn. `wait` lets that many half seconds pass.
 */
function afterReply() {
  const { api, context, projection } = setup();
  const owner = {
    held: false,
    busy: true,
    count: 1,
    reads: 0,
    asked: 0,
    fails: false,
    beginsAfterRead: false,
    briefAfterRead: false,
  };
  /** @type {(() => void)[]} */
  let timers = [];
  context.drawn = [];
  context.setTimeout = (/** @type {() => void} */ callback) => timers.push(callback);
  Object.assign(api.state, { activeCampaignId: projection.campaign_id, activeSessionId: 'gm' });
  api.state.bridge = {
    campaign_panels: async () => {
      owner.reads++;
      const read = { ...projection, direct_actions_available: !owner.held };
      if (owner.beginsAfterRead) Object.assign(owner, { beginsAfterRead: false, held: true, count: owner.count + 1 });
      if (owner.briefAfterRead) Object.assign(owner, { briefAfterRead: false, count: owner.count + 2 });
      return read;
    },
    display_changes: async () => {
      owner.asked++;
      if (owner.fails) throw new Error('The owner did not answer');
      return { epoch: 1, campaign: owner.count, gated: 0, messages: 0, busy: owner.held && owner.busy };
    },
  };
  return {
    api,
    context,
    owner,
    finish: () => api.renderRulesetPanels(projection.campaign_id),
    hold: (/** @type {boolean} */ held) => Object.assign(owner, { held, count: owner.count + 1 }),
    on: () => context.drawn.at(-1).direct_actions_available,
    wait: async (/** @type {number} */ times) => {
      for (let n = 0; n < times; n++) {
        const due = timers;
        timers = [];
        due.forEach((callback) => callback());
        await new Promise((resolve) => setImmediate(resolve));
      }
    },
    waiting: () => timers.length > 0,
  };
}

for (const [time, halfSeconds] of /** @type {[string, number][]} */ ([
  ['ten seconds', 20],
  ['a minute', 120],
]))
  test(`buttons the owner still holds for ${time} after a reply come back by themselves`, async () => {
    const chat = afterReply();
    chat.hold(true);
    await chat.finish();
    assert.equal(chat.on(), false);
    await chat.wait(halfSeconds);
    assert.equal(chat.on(), false);
    assert.equal(chat.owner.reads, 1, 'the panels are not read again while nothing moved');
    // Asking can fail for a moment without ending the wait.
    chat.owner.fails = true;
    await chat.wait(3);
    chat.owner.fails = false;
    chat.hold(false);
    await chat.wait(2);
    assert.equal(chat.on(), true);
    assert.equal(chat.owner.reads, 2);
    // With the buttons on and nothing moved, it stops asking.
    await chat.wait(3);
    const { asked } = chat.owner;
    await chat.wait(20);
    assert.equal(chat.owner.asked, asked);
    assert.equal(chat.waiting(), false);
  });

test('work that begins just after the panels were read cannot leave a button off for good', async () => {
  const chat = afterReply();
  chat.owner.beginsAfterRead = true;
  await chat.finish();
  await chat.wait(2);
  assert.equal(chat.on(), false);
  chat.hold(false);
  await chat.wait(2);
  assert.equal(chat.on(), true);
});

for (const seen of ['by the wait', 'when the panels are asked for again'])
  test(`checks refused by work that is over already are asked again though the panels look the same, ${seen}`, async () => {
    const chat = afterReply();
    const { state } = chat.api;
    const refused = { available: false, reason: 'Sylvia is responding' };
    state.panelActionChecks = new Map(Object.entries({ attack: refused, move: { available: true } }));
    if (seen === 'by the wait') {
      // It begins and ends between the read of the panels and the first look.
      chat.owner.briefAfterRead = true;
      await chat.finish();
    } else {
      await chat.finish();
      await chat.wait(3);
      chat.hold(true);
      chat.hold(false);
      await chat.finish();
    }
    await chat.wait(3);
    assert.equal(chat.waiting(), false);
    assert.deepEqual([...state.panelActionChecks.keys()], ['move']);
    assert.deepEqual([chat.context.checked, chat.context.drawn.length], [1, 1]);
    // The panel windows ask again too.
    assert.deepEqual([state.panelChecksAgain, chat.context.published], [1, 1]);
    // Nothing moved since, so nothing is asked again.
    await chat.wait(5);
    assert.equal(chat.context.checked, 1);
  });

test('buttons that are off for a reason that lasts are not asked about without end', async () => {
  const chat = afterReply();
  chat.owner.busy = false;
  chat.hold(true);
  await chat.finish();
  await chat.wait(3);
  assert.deepEqual([chat.on(), chat.waiting(), chat.owner.reads], [false, false, 1]);
});

test('the wait for the buttons asks nothing during a reply, goes on after it and ends with the chat', async () => {
  const chat = afterReply();
  chat.hold(true);
  await chat.finish();
  await chat.wait(2);
  const { asked, reads } = chat.owner;
  chat.api.state.sessionActivities.set('gm', { sessionId: 'gm', phase: 'working' });
  chat.hold(true);
  await chat.wait(10);
  assert.deepEqual([chat.owner.asked, chat.owner.reads], [asked, reads]);
  chat.api.state.sessionActivities.delete('gm');
  await chat.wait(1);
  assert.equal(chat.owner.reads, reads + 1);
  chat.api.state.activeCampaignId = null;
  await chat.wait(2);
  assert.equal(chat.waiting(), false);
  chat.hold(false);
  await chat.wait(5);
  assert.equal(chat.owner.reads, reads + 1);
});

test('a queued Character panel action on its creature’s own turn says what the turn has spent', () => {
  const { api, projection, sheet, combat } = setup({ queueing: true });
  const wind = {
    id: 'second-wind',
    intent: 'use_srd_second_wind',
    label: 'Second Wind',
    available: true,
    bindings: { actor: 'actor', actor_state: 'actor' },
    cost: { economy: 'bonus_action', resource: 'second_wind', when: 'any' },
  };
  sheet.actions = [...(sheet.actions || []), wind];
  // Every party panel projects the same saved creature.
  const hero = (/** @type {Record<string, unknown>} */ fields) =>
    projection.surfaces
      .filter((/** @type {any} */ surface) => surface.data?.entities?.hero && !Array.isArray(surface.data.entities))
      .forEach((/** @type {any} */ surface) => {
        const entity = surface.data.entities.hero;
        Object.assign(entity, fields, { resources: { ...entity.resources, ...(fields.resources || {}) } });
      });
  hero({ resources: { second_wind: 1 } });
  assert.equal(api.panelActionBlockedReason(sheet, wind, 'hero'), '');
  hero({ bonus_action_available: false });
  assert.equal(api.panelActionBlockedReason(sheet, wind, 'hero'), 'Bonus action used.');
  hero({ bonus_action_available: true, resources: { second_wind: 0 } });
  assert.equal(api.panelActionBlockedReason(sheet, wind, 'hero'), 'No uses left.');
  // On another creature's turn the rules decide when the queue runs.
  Object.assign(combat, { current_actor: 'guard', active_actor: 'guard' });
  assert.equal(api.panelActionBlockedReason(sheet, wind, 'hero'), '');
});

test('a map action that spends a resource the character does not have is off, named for it', () => {
  const { api, map, projection } = setup();
  const inspire = {
    id: 'bardic-inspiration',
    label: 'Bardic Inspiration',
    available: true,
    bindings: { actor: 'actor', actor_state: 'actor', ally_state: 'target' },
    cost: { economy: 'bonus_action', resource: 'bardic_inspiration', when: 'any' },
  };
  map.actions.push(inspire);
  const hero = (/** @type {Record<string, unknown>} */ fields) =>
    projection.surfaces
      .filter((/** @type {any} */ surface) => surface.data?.entities?.hero && !Array.isArray(surface.data.entities))
      .forEach((/** @type {any} */ surface) => Object.assign(surface.data.entities.hero, fields));
  // A fighter's record has maxima for its own uses and none for Bardic Inspiration.
  hero({ resource_maxima: { hit_die: 1, second_wind: 2 }, resources: { hit_die: 1, second_wind: 2 } });
  assert.equal(api.panelActionBlockedReason(map, inspire), 'No Bardic Inspiration.');
  assert.match(
    api.panelMarkup(map),
    /data-tactical-action="bardic-inspiration"[^>]* disabled aria-description="No Bardic Inspiration\."/,
  );
  // A bard has the resource; spent uses are the cost's own reason, not this one.
  hero({ resource_maxima: { bardic_inspiration: 3 }, resources: { bardic_inspiration: 3 } });
  assert.notEqual(api.panelActionBlockedReason(map, inspire), 'No Bardic Inspiration.');
  assert.doesNotMatch(api.panelMarkup(map), /data-tactical-action="bardic-inspiration"[^>]* disabled/);
  hero({ resources: { bardic_inspiration: 0 } });
  assert.notEqual(api.panelActionBlockedReason(map, inspire), 'No Bardic Inspiration.');
  // Uses the record holds without a maximum still count, and a record without maxima is left to the rules.
  hero({ resource_maxima: {}, resources: { bardic_inspiration: 1 } });
  assert.notEqual(api.panelActionBlockedReason(map, inspire), 'No Bardic Inspiration.');
  hero({ resource_maxima: undefined, resources: {} });
  assert.notEqual(api.panelActionBlockedReason(map, inspire), 'No Bardic Inspiration.');
});

test('Fly and a ranged attack are off when the acting creature has no Fly Speed or no ranged weapon', () => {
  const { api, map, projection } = setup();
  const action = (/** @type {string} */ id) => map.actions.find((/** @type {any} */ item) => item.id === id);
  const hero = (/** @type {Record<string, unknown>} */ fields) =>
    projection.surfaces
      .filter((/** @type {any} */ surface) => surface.data?.entities?.hero && !Array.isArray(surface.data.entities))
      .forEach((/** @type {any} */ surface) => Object.assign(surface.data.entities.hero, fields));
  assert.equal(api.tacticalSelection(map).actor, 'hero');
  assert.equal(api.panelActionBlockedReason(map, action('move-fly')), 'No Fly Speed.');
  assert.match(
    api.panelMarkup(map),
    /data-tactical-action="move-fly" aria-pressed="false" title="Fly: No Fly Speed\." disabled aria-description="No Fly Speed\."/,
  );
  assert.match(api.panelMarkup(map), /data-tactical-action="move-walk" aria-pressed="true" title="Move">/);
  assert.notEqual(api.panelActionBlockedReason(map, action('move-walk')), 'No Fly Speed.');
  // A Fly Speed of its own or from a spell makes Fly a choice again.
  hero({ spell_flying_speed: 60 });
  assert.notEqual(api.panelActionBlockedReason(map, action('move-fly')), 'No Fly Speed.');
  hero({ spell_flying_speed: 0, flying_speed: 30 });
  assert.notEqual(api.panelActionBlockedReason(map, action('move-fly')), 'No Fly Speed.');

  // The hero's ranged pair holds a shortbow.
  const ranged = action('attack-ranged-dexterity');
  assert.notEqual(api.panelActionBlockedReason(map, ranged), 'No ranged weapon ready.');
  hero({
    weapon_sets: {
      format: 1,
      active_set: 'melee',
      melee: { main_hand: 'spear', off_hand: null },
      ranged: { main_hand: null, off_hand: null },
    },
  });
  assert.equal(api.panelActionBlockedReason(map, ranged), 'No ranged weapon ready.');
  assert.match(
    api.panelMarkup(map),
    /data-tactical-action="attack-ranged-dexterity"[^>]* disabled aria-description="No ranged weapon ready\."/,
  );
  assert.notEqual(api.panelActionBlockedReason(map, action('attack-melee-strength')), 'No ranged weapon ready.');
  assert.notEqual(api.panelActionBlockedReason(map, action('attack-thrown-strength')), 'No ranged weapon ready.');
  // A creature with no saved weapon sets or Speed is left to the rules.
  hero({ weapon_sets: undefined, speed: undefined, flying_speed: undefined, spell_flying_speed: undefined });
  assert.equal(api.panelActionBlockedReason(map, ranged) === 'No ranged weapon ready.', false);
  assert.equal(api.panelActionBlockedReason(map, action('move-fly')) === 'No Fly Speed.', false);
});

test('Climb is off before a point is chosen when the acting creature has no Climb Speed', () => {
  const { api, map, projection } = setup({ queueing: true });
  const climb = map.actions.find((/** @type {any} */ item) => item.id === 'move-climb');
  const hero = (/** @type {Record<string, unknown>} */ fields) =>
    projection.surfaces
      .filter((/** @type {any} */ surface) => surface.data?.entities?.hero && !Array.isArray(surface.data.entities))
      .forEach((/** @type {any} */ surface) => Object.assign(surface.data.entities.hero, fields));
  const off = () => {
    assert.equal(api.panelActionBlockedReason(map, climb), 'No Climb Speed.');
    assert.match(
      api.panelMarkup(map),
      /data-tactical-action="move-climb" aria-pressed="false" title="Climb: No Climb Speed\." disabled aria-description="No Climb Speed\."/,
    );
  };
  const on = () => {
    assert.notEqual(api.panelActionBlockedReason(map, climb), 'No Climb Speed.');
    assert.doesNotMatch(api.panelMarkup(map), /data-tactical-action="move-climb"[^>]* disabled/);
  };
  off();
  assert.match(api.panelMarkup(map), /data-tactical-action="move-walk" aria-pressed="true" title="Move">/);
  // A move waiting in the queue doesn't bring it back.
  api.state.actionSequence = {
    session_id: api.state.activeSessionId,
    status: 'ready',
    steps: [
      {
        step_id: 'walk',
        status: 'pending',
        actor: 'hero',
        source: { kind: 'panel', surface_id: map.id, action_id: 'move-walk' },
        selection: { aim_point: [5, 0, 0] },
      },
    ],
  };
  off();
  api.state.actionSequence = null;
  // A Climb Speed or the Spider Climb spell makes Climb a choice.
  hero({ climb_speed: 30 });
  on();
  hero({ climb_speed: 0 });
  off();
  hero({ climb_speed: null, spell_spider_climb: true });
  on();
  // A creature whose record gives no Speed is left to the rules.
  hero({ speed: undefined, climb_speed: undefined, spell_spider_climb: undefined });
  on();
});

test('a ranged attack is off while another weapon set is in hand, unless a switch to it is queued', () => {
  const { api, map, projection } = setup();
  const ranged = map.actions.find((/** @type {any} */ item) => item.id === 'attack-ranged-dexterity');
  const reason = 'Shortbow isn’t in hand. Use its weapon set first.';
  const hero = (/** @type {Record<string, unknown>} */ fields) =>
    projection.surfaces
      .filter((/** @type {any} */ surface) => surface.data?.entities?.hero && !Array.isArray(surface.data.entities))
      .forEach((/** @type {any} */ surface) => Object.assign(surface.data.entities.hero, fields));
  const sets = (/** @type {string} */ active) => ({
    format: 1,
    active_set: active,
    melee: { main_hand: 'greatsword', off_hand: null },
    ranged: { main_hand: 'shortbow', off_hand: 'shortbow' },
  });
  // A greatsword in hand and a shortbow in the ranged pair: the attack would use the greatsword.
  hero({ weapon_sets: sets('melee') });
  assert.equal(api.panelActionBlockedReason(map, ranged), reason);
  assert.match(
    api.panelMarkup(map),
    /data-tactical-action="attack-ranged-dexterity"[^>]* disabled aria-description="Shortbow isn’t in hand\. Use its weapon set first\."/,
  );
  // With the ranged set in hand it is a choice again.
  hero({ weapon_sets: sets('ranged') });
  assert.notEqual(api.panelActionBlockedReason(map, ranged), reason);
  // A queued switch to another set comes first, so the rules judge the attack after it.
  hero({ weapon_sets: sets('melee') });
  const inventory = projection.surfaces.find((/** @type {any} */ surface) => surface.data?.equipment?.sets);
  const use = inventory.data.equipment.sets.find((/** @type {any} */ set) => set.id === 'ranged').switch_action;
  api.state.actionSequence = {
    session_id: api.state.activeSessionId,
    status: 'ready',
    steps: [
      {
        step_id: 'switch',
        status: 'pending',
        actor: 'hero',
        source: { kind: 'panel', surface_id: inventory.id, action_id: use },
      },
    ],
  };
  assert.notEqual(api.panelActionBlockedReason(map, ranged), reason);
  assert.doesNotMatch(api.panelMarkup(map), /data-tactical-action="attack-ranged-dexterity"[^>]* disabled/);
});
