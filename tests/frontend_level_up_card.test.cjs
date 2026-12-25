// The level-up card: a player character's earned level, chosen in the story from the
// Ruleset's options, sent as the player's picks.
const test = require('node:test');
const assert = require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');

const sandbox = { window: {}, document: { addEventListener() {} } };
runFrontend(sandbox, {
  expose: { levelUpTest: ['state', 'levelUpChoice', 'levelUpDraft', 'levelUpCardMarkup', 'withLevelUpCards'] },
});
const { state, levelUpChoice, levelUpDraft, levelUpCardMarkup, withLevelUpCards } = sandbox.window.levelUpTest;

// The Ruleset's card wording, as SRD Lite gives it (srd_advancement_card_labels).
const LABELS = {
  award_title: 'Advancement earned',
  class: 'Class',
  multiclass: 'Multiclass',
  locked_one: "1 class {name} can't take yet",
  locked_many: "{count} classes {name} can't take yet",
  hit_points: 'Hit Points',
  hit_points_request: 'Hit points',
  fixed: 'Fixed',
  roll: 'Roll',
  roll_note: 'When the level is applied',
  bonus: 'Con',
  fixed_request: 'the fixed {fixed} plus Constitution modifier',
  roll_request: 'roll 1d{die} plus Constitution modifier',
  subclass: 'Subclass',
  fighting_style: 'Fighting Style',
  style_alternative: 'Instead of a style',
  style_alternative_request: '{option} instead of a style',
  feat: 'Feat',
  increase_split: '+{amount} to one ability, or +1 to two.',
  increase_one: '+{amount} to one ability.',
  increase_maximum: 'Up to {maximum}.',
  spells: '{source} spells',
  cantrips: 'New cantrips',
  new_spells: 'New spells, up to level {max_level}',
  spellbook: 'Add to the spellbook',
  savant: 'Evocation Savant',
  prepare: 'Newly prepared',
  swap_cantrip: 'Optional: swap a cantrip',
  swap_spell: 'Optional: swap a spell',
  keep_all: 'Keep all',
  choose: 'Choose',
  cantrips_request: 'new cantrips',
  new_spells_request: 'new spells',
  spellbook_request: 'add to the spellbook',
  savant_request: 'Evocation Savant spells',
  prepare_request: 'newly prepared',
  replace_request: 'replace {from} with {to}',
};

// A bard's second level as the options tool reads it, with a locked Wizard (the shape the app's
// own tests use).
function offer(extra = {}) {
  const spells = {
    source: 'bard',
    name: 'Bard',
    choice: '',
    book: false,
    cantrips: 0,
    spells: 1,
    cantrip_swaps: 0,
    spell_swaps: 1,
    spellbook: 0,
    savant: 0,
    max_level: 1,
    known: ['vicious_mockery', 'sleep'],
    known_names: [{ id: 'sleep', name: 'Sleep' }],
    cantrip_options: [],
    spell_options: [
      { id: 'bane', name: 'Bane', level: 1 },
      { id: 'command', name: 'Command', level: 1 },
    ],
    prepare_options: [],
  };
  const expertise = {
    id: 'expertise',
    label: 'Expertise',
    kind: 'expertise',
    choose: 2,
    options: [
      { id: 'performance', name: 'Performance' },
      { id: 'persuasion', name: 'Persuasion' },
      { id: 'insight', name: 'Insight' },
    ],
  };
  return {
    character: 'neri',
    name: 'Neri Vale',
    level: 1,
    next_level: 2,
    blocked: '',
    campaign_revision: 7,
    constitution_modifier: 1,
    labels: LABELS,
    abilities: { strength: 8, dexterity: 14, constitution: 13, intelligence: 11, wisdom: 12, charisma: 17 },
    classes: [
      {
        id: 'bard',
        name: 'Bard',
        class_level: 2,
        multiclass: false,
        eligible: true,
        reason: '',
        hit_die: 8,
        hp_fixed: 5,
        features: ['Expertise', 'Jack of All Trades'],
        ability_budget: 0,
        feat_slot: '',
        feats: [],
        subclasses: [],
        fighting_style: null,
        choices: [expertise],
        spells: [spells],
      },
      {
        id: 'rogue',
        name: 'Rogue',
        class_level: 1,
        multiclass: true,
        eligible: true,
        reason: '',
        hit_die: 8,
        hp_fixed: 5,
        features: [],
        ability_budget: 0,
        feat_slot: '',
        feats: [],
        subclasses: [],
        fighting_style: null,
        choices: [],
        spells: [],
      },
      {
        id: 'wizard',
        name: 'Wizard',
        class_level: 1,
        multiclass: true,
        eligible: false,
        reason: 'Needs Intelligence 13.',
      },
    ],
    ...extra,
  };
}

function fresh() {
  state.levelUpDrafts.clear();
}

test('the open card shows the Ruleset’s classes, locked classes with their reasons, hit points and the level’s choices', () => {
  fresh();
  const html = levelUpCardMarkup('session-1', offer(), false);
  assert.match(html, /Level 2 earned/);
  assert.match(html, /Neri Vale: level 1 → 2/);
  // The continuing class is chosen to start with; a multiclass option is offered beside it.
  assert.match(html, /class="lu-option selected"[^>]*data-lu-pick="class_id" data-lu-value="bard"/);
  assert.match(html, /data-lu-value="rogue"/);
  assert.match(html, /1 class Neri Vale can&#39;t take yet/);
  assert.match(html, /Wizard: <span>Needs Intelligence 13\.<\/span>/);
  assert.doesNotMatch(html, /data-lu-value="wizard"/);
  // Fixed is 5 + Con 1 (+6); a roll is 1d8 + 1 when the level is applied.
  assert.match(html, /5 \+ Con 1/);
  assert.match(html, /\+6/);
  assert.match(html, /1d8 \+ 1/);
  assert.match(html, /Expertise/);
  assert.match(html, /0 of 2/);
  assert.match(html, /Bard spells/);
  assert.match(html, /Optional: swap a spell/);
  // Send waits for every needed choice.
  assert.match(html, /data-level-up-send[^>]*disabled/);
});

test('a complete card sends only the player’s picks, in the shape the app checks', () => {
  fresh();
  const card = offer();
  const draft = levelUpDraft('session-1', card);
  draft.choices = { expertise: ['performance', 'persuasion'] };
  draft.spells = { bard: { spells: ['bane'], swap_spell: { from: 'sleep', to: 'command' } } };
  assert.deepEqual(JSON.parse(JSON.stringify(levelUpChoice(card, draft))), {
    character: 'neri',
    level: 2,
    class_id: 'bard',
    hp_method: 'fixed',
    choices: { expertise: ['performance', 'persuasion'] },
    spells: [{ source: 'bard', spells: ['bane'], replace: [{ from: 'sleep', to: 'command' }] }],
  });
  const html = levelUpCardMarkup('session-1', card, false);
  assert.doesNotMatch(html, /data-level-up-send[^>]*disabled/);
  // A busy turn or a fight keeps Send off, with the reason.
  assert.match(levelUpCardMarkup('session-1', card, true), /data-level-up-send[^>]*disabled/);
  const fighting = levelUpCardMarkup('session-1', offer({ blocked: 'combat' }), false);
  assert.match(fighting, /Finish the fight before choosing the new level\./);
  assert.match(fighting, /data-level-up-send[^>]*disabled/);
});

test('a choice with nothing left says so and holds nothing up', () => {
  fresh();
  const card = offer();
  card.classes[0].choices = [
    { id: 'primal_knowledge', label: 'Primal Knowledge', kind: 'skill', choose: 0, options: [] },
  ];
  const draft = levelUpDraft('session-1', card);
  draft.spells = { bard: { spells: ['bane'] } };
  const html = levelUpCardMarkup('session-1', card, false);
  assert.match(html, /Primal Knowledge/);
  assert.match(html, /There's nothing left on this list for Neri Vale\. The level goes ahead without it\./);
  assert.doesNotMatch(html, /0 of 0/);
  assert.doesNotMatch(html, /data-level-up-send[^>]*disabled/);
  assert.deepEqual(JSON.parse(JSON.stringify(levelUpChoice(card, draft).choices)), { primal_knowledge: [] });
});

test('a locked class is never sent, and a multiclass pick leaves the continuing class’s choices behind', () => {
  fresh();
  const card = offer();
  const draft = levelUpDraft('session-1', card);
  draft.class_id = 'wizard';
  assert.equal(levelUpChoice(card, draft), null);
  draft.class_id = 'rogue';
  assert.deepEqual(JSON.parse(JSON.stringify(levelUpChoice(card, draft))), {
    character: 'neri',
    level: 2,
    class_id: 'rogue',
    hp_method: 'fixed',
  });
});

test('the card follows the award that earned it; sent choices leave a marker and the card waits for the turn', () => {
  fresh();
  const award = {
    message_id: 'award',
    kind: 'evidence',
    content: {
      result: { result_card: { title: 'Advancement earned', summary: [{ label: 'Character', value: 'Neri Vale' }] } },
    },
  };
  const later = { message_id: 'later', kind: 'assistant', content: {} };
  const html = withLevelUpCards([award, later], ['AWARD', 'LATER'], [offer()], { sessionId: 's' }).join('');
  assert(html.indexOf('AWARD') < html.indexOf('level-up-card'));
  assert(html.indexOf('level-up-card') < html.indexOf('LATER'));

  // Without the award in the loaded history the card sits at the end.
  const end = withLevelUpCards([later], ['LATER'], [offer()], { sessionId: 's' });
  assert.equal(end.length, 2);
  assert.match(end[1], /level-up-card/);

  const sent = {
    message_id: 'sent',
    kind: 'user',
    content: {
      level_up_choice: { character: 'neri', level: 2 },
      ooc_text: 'Level-up choices for Neri Vale, character level 2:\n- Class: Bard 2',
    },
  };
  const working = withLevelUpCards([award, sent], ['AWARD', 'SENT'], [offer()], { sessionId: 's', busy: true }).join(
    '',
  );
  assert.match(working, /Neri Vale's level 2 choices sent/);
  assert(working.indexOf('choices sent') < working.indexOf('SENT'));
  assert.doesNotMatch(working, /level-up-card/);
  // While the engine's confirmation waits, the card stays away too.
  assert.doesNotMatch(
    withLevelUpCards([award, sent], ['AWARD', 'SENT'], [offer()], { sessionId: 's', choicePending: true }).join(''),
    /level-up-card/,
  );
  // Kept, or refused: the card opens again after the choices it last sent.
  const reopened = withLevelUpCards([award, sent], ['AWARD', 'SENT'], [offer()], { sessionId: 's' }).join('');
  assert(reopened.indexOf('SENT') < reopened.indexOf('level-up-card'));

  // Applied: the level is gone from the offers, so no card; the engine's own result card says so.
  const applied = withLevelUpCards([award, sent], ['AWARD', 'SENT'], [], { sessionId: 's' }).join('');
  assert.doesNotMatch(applied, /level-up-card/);
});

test('an older campaign with no offers gets no card and no error', () => {
  assert.equal(withLevelUpCards([{ message_id: 'a' }], ['A'], undefined).join('|'), 'A');
  assert.equal(withLevelUpCards([{ message_id: 'a' }], ['A'], []).join('|'), 'A');
});

test('the page escapes the Ruleset’s text', () => {
  fresh();
  const html = levelUpCardMarkup('s', offer({ name: '<b>Neri</b>' }), false);
  assert.doesNotMatch(html, /<b>Neri<\/b>/);
  assert.match(html, /&lt;b&gt;Neri&lt;\/b&gt;/);
});
