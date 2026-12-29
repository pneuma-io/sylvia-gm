// @ts-check
// The Character and Inventory panels outside the map's own controls: prepared spells the map can't
// cast start a message to the GM, what the character is trained in is listed, a resource the class
// doesn't have stays off the sheet, Hit Dice show their size, sleep reads as asleep, and carried
// coins and stacks show their amounts.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { runFrontend } = require('./frontend_sources.cjs');

const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures/srd-lite-combat-projection.json'), 'utf8'));

/** @param {{ fight?: boolean, castable?: any[] }} [options] */
function setup({ fight = true, castable = [] } = {}) {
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
  // SRD Lite draws its Character panel as the fantasy look's character sheet, as in the app.
  runFrontend(context, { scripts: ['panel-looks.js'], expose: { sheetQA: ['state', 'panelMarkup'] } });
  const api = context.window.sheetQA;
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
  map.data.entities.find((/** @type {any} */ entity) => entity.id === 'hero').castable_spells = castable;
  if (!fight) projection.surfaces = projection.surfaces.filter((/** @type {any} */ surface) => surface !== map);
  const sheet = projection.surfaces.find((/** @type {any} */ surface) => surface.renderer === 'unit_list');
  const inventory = projection.surfaces.find((/** @type {any} */ surface) => surface.renderer === 'inventory');
  Object.assign(api.state, {
    activeCampaignId: projection.campaign_id,
    activeSessionId: 'gm',
    activeSessionRole: 'dm',
    panelProjection: projection,
  });
  return { api, sheet, inventory, map, hero: sheet.data.entities.hero, details: sheet.data.participants[0].data };
}

/** @param {string} html */
const askedSpells = (html) => [...html.matchAll(/data-grimoire-ask="([^"]+)"/g)].map((match) => match[1]);

test('out of combat, every prepared spell is a button that starts the message to the GM', () => {
  const { api, sheet, hero } = setup({ fight: false });
  hero.prepared_spells = ['vicious_mockery', 'healing_word', 'command'];
  const html = api.panelMarkup(sheet);
  assert.deepEqual(askedSpells(html), ['Vicious Mockery', 'Healing Word', 'Command']);
  assert.match(html, /Prepared spells · ask the GM to cast/);
  assert.match(
    html,
    /<button type="button" class="grim-ask"[^>]*aria-label="Cast Command: start the message to the GM"/,
  );
  assert.doesNotMatch(html, /choose, then target/);
});

test('a prepared spell says what it does when the Ruleset projects a summary', () => {
  const { api, sheet, hero } = setup({ fight: false });
  hero.prepared_spells = ['command', 'healing_word'];
  sheet.data.spell_summaries = { command: 'Speak a one-word command; the creature obeys on a failed save.' };
  const html = api.panelMarkup(sheet);
  assert.match(
    html,
    /data-grimoire-ask="Command".*<small class="grim-spell-summary">Speak a one-word command; the creature obeys on a failed save\.<\/small>/,
  );
  assert.equal((html.match(/grim-spell-summary/g) || []).length, 1, 'a spell without a summary shows none');
});

test('in a fight, the map’s spells stay cards and only the others are asked of the GM', () => {
  const { api, sheet, hero } = setup({
    castable: [
      { spell: 'vicious_mockery', label: 'Vicious Mockery', slots: ['cantrip'] },
      { spell: 'healing_word', label: 'Healing Word', slots: ['spell_slot_1'] },
    ],
  });
  hero.prepared_spells = ['vicious_mockery', 'healing_word', 'command'];
  const html = api.panelMarkup(sheet);
  assert.match(html, /Prepared · choose, then target on the/);
  assert.equal([...html.matchAll(/data-grimoire-cast=/g)].length, 2);
  assert.deepEqual(askedSpells(html), ['Command']);
  assert.match(html, /More prepared spells · ask the GM/);
  sheet.data.spell_summaries = { healing_word: 'A creature you can see regains 2d4 Hit Points plus your modifier.' };
  assert.match(
    api.panelMarkup(sheet),
    /data-grimoire-spell="healing_word".*?<small class="grim-spell-summary">A creature you can see regains 2d4/,
  );
});

test('a spell whose offered cast lacks an input its cast requires is asked of the GM instead', () => {
  const offered = (/** @type {string} */ action) => [
    { spell: 'ice_knife', label: 'Ice Knife', slots: ['spell_slot_1'], targeting: { action } },
    { spell: 'guidance', label: 'Guidance', slots: ['cantrip'], targeting: { action } },
    { spell: 'magic_missile', label: 'Magic Missile', slots: ['spell_slot_1'], targeting: { action: 'cast' } },
  ];
  /** @param {string} html */
  const cards = (html) => [...html.matchAll(/data-grimoire-spell="([^"]+)"/g)].map((match) => match[1]).sort();
  const { api, sheet, hero, map } = setup({ castable: offered('cast') });
  hero.prepared_spells = ['ice_knife', 'guidance', 'magic_missile'];
  const html = api.panelMarkup(sheet);
  assert.deepEqual(cards(html), ['magic_missile']);
  assert.deepEqual(askedSpells(html), ['Ice Knife', 'Guidance']);
  const mapped = api.panelMarkup(map);
  assert.match(mapped, /data-cast-spell="magic_missile"/);
  assert.doesNotMatch(mapped, /data-cast-spell="(ice_knife|guidance)"/);
  // Offered on a cast that supplies what it needs, a spell is a card again: a target list for Ice
  // Knife; Guidance still needs its skill.
  const cast = map.actions.find((/** @type {any} */ action) => action.id === 'cast');
  map.actions.push({
    ...cast,
    id: 'group',
    bindings: { caster: 'actor', caster_state: 'actor', targets: 'targets', spell: 'spell', slot_resource: 'slot' },
  });
  map.data.entities.find((/** @type {any} */ entity) => entity.id === 'hero').castable_spells = offered('group');
  const listed = api.panelMarkup(sheet);
  assert.deepEqual(cards(listed), ['ice_knife', 'magic_missile']);
  assert.deepEqual(askedSpells(listed), ['Guidance']);
  // A Ruleset that gives the size of Ice Knife's burst finds the creatures in it: one target is enough.
  const [knife, ...others] = offered('cast');
  map.data.entities.find((/** @type {any} */ entity) => entity.id === 'hero').castable_spells = [
    { ...knife, targeting: { action: 'cast', shape: 'sphere', size: 5 } },
    ...others,
  ];
  assert.deepEqual(cards(api.panelMarkup(sheet)), ['ice_knife', 'magic_missile']);
  map.actions.push({ ...cast, id: 'skilled', params: { ...cast.params, selected_skill: 'athletics' } });
  map.data.entities.find((/** @type {any} */ entity) => entity.id === 'hero').castable_spells = offered('skilled');
  assert.deepEqual(cards(api.panelMarkup(sheet)), ['guidance', 'magic_missile']);
});

test('a character with nothing the map can cast gets no empty spell heading', () => {
  const { api, sheet, hero } = setup({ castable: [] });
  hero.prepared_spells = [];
  const html = api.panelMarkup(sheet);
  assert.doesNotMatch(html, /choose, then target/);
  assert.doesNotMatch(html, /class="grim-book"/);
  assert.deepEqual(askedSpells(html), []);
});

test('the sheet lists skills, tools, weapons and feats in words', () => {
  const { api, sheet, details } = setup({ fight: false });
  Object.assign(details, {
    skill_proficiencies: ['sleight_of_hand', 'persuasion'],
    tool_proficiencies: ['musical_instrument_lute'],
    weapon_proficiencies: ['simple_weapons'],
    origin_feats: ['musician'],
  });
  const html = api.panelMarkup(sheet);
  assert.match(
    html,
    /data-proficiency="skill_proficiencies"><small>Skills<\/small><span>Sleight Of Hand, Persuasion<\/span>/,
  );
  assert.match(html, /data-proficiency="tool_proficiencies"><small>Tools<\/small><span>Lute<\/span>/);
  assert.match(html, /data-proficiency="weapon_proficiencies"><small>Weapons<\/small><span>Simple Weapons<\/span>/);
  assert.match(html, /data-proficiency="origin_feats"><small>Feats<\/small><span>Musician<\/span>/);
});

test('the sheet marks the skills the character has Expertise in', () => {
  const { api, sheet, details, hero } = setup({ fight: false });
  details.skill_proficiencies = ['stealth', 'perception', 'acrobatics'];
  assert.doesNotMatch(api.panelMarkup(sheet), /data-proficiency="expertise"/);
  hero.expertise_skills = ['stealth', 'perception'];
  assert.match(
    api.panelMarkup(sheet),
    /data-proficiency="expertise"><small>Expertise<\/small><span>Stealth, Perception<\/span>/,
  );
});

test('the sheet shows the lines the Ruleset gives: a bonus beside each skill, and what each feature does', () => {
  const { api, sheet, details } = setup({ fight: false });
  Object.assign(details, { skill_proficiencies: ['stealth'], weapon_masteries: ['longsword'], languages: ['elvish'] });
  sheet.data.character_lines = {
    hero: {
      fighting_styles: {
        label: 'Fighting Style',
        rows: [{ text: 'Defense', note: '+1 to Armor Class.', marked: false }],
      },
      skill_proficiencies: {
        label: 'Skills',
        rows: [
          { text: 'Arcana', number: -1, marked: false },
          { text: 'Athletics', number: 0, marked: false },
          { text: 'Religion', marked: false },
          { text: 'Stealth', number: 5, marked: true },
        ],
      },
      weapon_masteries: {
        label: 'Weapon Mastery',
        rows: [{ text: 'Longsword', note: 'Sap: a hit weakens.', marked: false }],
      },
      reach: { label: 'Reach', rows: [{ text: 'Arm', number: 5, marked: true }] },
    },
    other: { fighting_styles: { label: 'Not Theirs', rows: [{ text: 'Archery', marked: false }] } },
  };
  const html = api.panelMarkup(sheet);
  const words = html.replace(/<[^>]+>/g, '|').replace(/\|+/g, '|');
  assert.match(words, /\|Fighting Style\|Defense\|\+1 to Armor Class\.\|/);
  assert.match(words, /\|Weapon Mastery\|Longsword\|Sap: a hit weakens\.\|/);
  // A skill's number is a bonus, with its sign; one the Ruleset gave no number shows none.
  assert.match(words, /\|Skills\|Arcana\| \|−1\|Athletics\| \|\+0\|Religion\|Stealth\| \|\+5\| proficient\|/);
  assert.equal(html.match(/>Skills</g)?.length, 1, 'the record’s own list isn’t drawn beside it');
  assert.match(words, /\|Reach\|Arm\| \|5\|/, 'another number is no bonus');
  assert.doesNotMatch(html, /Not Theirs|undefined/);
});

test('a character the Ruleset gives no lines keeps the sheet it had', () => {
  const { api, sheet, details } = setup({ fight: false });
  details.skill_proficiencies = ['stealth'];
  const before = api.panelMarkup(sheet);
  for (const lines of [
    {},
    { other: {} },
    { hero: {} },
    { hero: { skill_proficiencies: { label: 'Skills', rows: [] } } },
  ]) {
    sheet.data.character_lines = lines;
    assert.equal(api.panelMarkup(sheet), before);
  }
});

test('a group of lines for every creature stays off the sheet’s own lines', () => {
  const { api, sheet } = setup({ fight: false });
  const rows = [{ text: 'Steady', marked: false }];
  sheet.data.character_lines = {
    hero: { lasting: { label: 'Lasting', creatures: true, rows }, drills: { label: 'Drills', rows } },
  };
  const html = api.panelMarkup(sheet);
  assert.match(html, /data-character-lines="drills"/);
  assert.doesNotMatch(html, /data-character-lines="lasting"/);
});

test('a character’s lines are text, never markup', () => {
  const { api, sheet } = setup({ fight: false });
  const markup = '<img src=x onerror="alert(1)">';
  const rows = [{ text: markup, note: markup, number: markup, marked: true }];
  sheet.data.character_lines = {
    hero: { skill_proficiencies: { label: markup, rows }, ['"><b>id']: { label: markup, rows } },
  };
  const html = api.panelMarkup(sheet);
  assert.doesNotMatch(html, /<img|"><b>id/);
  assert.equal(
    html.match(/&lt;img src=x onerror=/g)?.length,
    4,
    'the skill, and the other group’s label, name and note',
  );
});

test('the sheet names species, class and background each as what it is', () => {
  const { api, sheet, details } = setup({ fight: false });
  Object.assign(details, { species: 'elf', background: 'soldier', classes: [{ id: 'ranger', level: 1 }] });
  const html = api.panelMarkup(sheet);
  assert.match(html, /<p>Elf · Ranger 1 · Soldier background<\/p>/);
  assert.doesNotMatch(html, /Elf Soldier/);
});

test('a resource the class doesn’t have stays off the sheet, and Hit Dice show their size', () => {
  const { api, sheet, hero } = setup({ fight: false });
  hero.resources = { second_wind: 0, hit_die: 1, bardic_inspiration: 3 };
  hero.resource_maxima = { second_wind: 0, hit_die: 1, bardic_inspiration: 3 };
  hero.hit_die_size = 8;
  const html = api.panelMarkup(sheet);
  assert.doesNotMatch(html, /Second Wind/i);
  assert.match(html, /data-resource-tile="hit_die">Hit Dice<b>1d8<\/b>/);
  assert.match(html, /data-resource-tile="bardic_inspiration">[^<]*<b>3<\/b>/);
});

test('a character asleep after a rest reads as asleep; knocked out still reads as unconscious', () => {
  const { api, sheet, hero } = setup({ fight: false });
  hero.conditions = ['unconscious'];
  hero.rest_added_unconscious = true;
  let html = api.panelMarkup(sheet);
  assert.match(html, /<span class="panel-condition" data-condition-rest>asleep<\/span>/);
  assert.doesNotMatch(html, />unconscious</);
  hero.rest_added_unconscious = false;
  html = api.panelMarkup(sheet);
  assert.match(html, /<span class="panel-condition">unconscious<\/span>/);
  assert.doesNotMatch(html, /asleep/);
});

test('carried coins show their amount and stacks their count; single items stand alone', () => {
  const { api, inventory } = setup({ fight: false });
  const hero = inventory.data.entities.hero;
  // The Ruleset's name for an item says where its count goes; the page knows no coin.
  inventory.data.item_names = { gp: '{count} gp', lute: 'Lute' };
  hero.inventory = ['gp', 'dagger', 'lute'];
  hero.inventory_quantities = { gp: 27, dagger: 2, lute: 1 };
  const html = api.panelMarkup(inventory);
  const items = [...html.matchAll(/<span class="panel-inventory-item"([^>]*)>([^<]*)<\/span>/g)].map((match) => [
    match[2],
    /data-inventory-counted/.test(match[1]),
  ]);
  assert.deepEqual(items, [
    ['27 gp', true],
    ['Dagger × 2', false],
    ['Lute', false],
  ]);
  assert.doesNotMatch(html, /<button[^>]*panel-inventory-item/);
});

test("an item's button is ready for a character who carries one, with or without a recorded count", () => {
  const { api, sheet, map, hero } = setup({ fight: false });
  const kit = {
    id: 'use-kit',
    label: 'Kit',
    available: true,
    actor_reference: 'participant_ref',
    bindings: { actor_state: 'actor' },
    cost: { economy: 'none', item: 'kit', when: 'any' },
  };
  map.actions = [kit];
  api.state.panelProjection.surfaces.push(map);
  const offered = () => /data-[a-z-]+="use-kit"/.test(api.panelMarkup(sheet));
  hero.inventory = ['kit'];
  delete hero.inventory_quantities;
  assert.equal(offered(), true, 'no counts at all');
  hero.inventory_quantities = { dagger: 2 };
  assert.equal(offered(), true, 'a count for something else');
  hero.inventory_quantities = { kit: 0 };
  assert.equal(offered(), false, 'none left');
  hero.inventory = [];
  hero.inventory_quantities = {};
  assert.equal(offered(), false, 'not carried');
});
