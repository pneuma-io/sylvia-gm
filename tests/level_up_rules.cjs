// A stand-in for the owner's `character_offer` in the page tests: a bard's second level as the rules
// offer it, with the answers so far. It keeps the owner's answer shape (sylvia-app `Card` and
// `authority::advancement`); which choices a real level has, and what each allows, is the Rust tests'.
'use strict';

const option = (id, label, extra = {}) => ({
  id,
  label,
  detail: null,
  aside: null,
  available: true,
  reason: null,
  needs: [],
  max: null,
  ...extra,
});
const choice = (id, label, pick, options, extra = {}) => ({
  id,
  label,
  pick,
  parent: null,
  row: null,
  options,
  count: null,
  points: null,
  values: null,
  max_length: null,
  default: null,
  ...extra,
});

const CLASSES = [
  option('bard', 'Bard 2', { detail: 'Expertise · Jack of All Trades', aside: 'd8' }),
  option('rogue', 'Rogue 1', { detail: 'Multiclass', aside: 'd8' }),
  option('wizard', 'Wizard', { available: false, reason: 'Needs Intelligence 13.' }),
  option('paladin', 'Paladin', { available: false, reason: 'Needs Strength 13 and Charisma 13.' }),
];

function choicesFor(picks) {
  const choices = [
    choice('class', 'Class', 'one', CLASSES, { default: 'bard' }),
    choice(
      'hit_points',
      'Hit Points',
      'one',
      [
        option('fixed', 'Fixed', { detail: '5 + Con 1', aside: '+6' }),
        option('roll', 'Roll', { detail: 'When the level is applied', aside: '1d8 + 1' }),
      ],
      { parent: 'class', default: 'fixed' },
    ),
  ];
  if (picks.class !== 'bard') return choices;
  const swapped = picks.spell_replacement?.bard?.length ? 1 : 0;
  return [
    ...choices,
    choice(
      'choice',
      'Expertise',
      'many',
      [
        option('performance', 'Performance'),
        option('persuasion', 'Persuasion'),
        option('insight', 'Insight'),
        option('sleight_of_hand', 'Sleight of Hand'),
      ],
      { parent: 'class', row: 'expertise', count: [2, 2] },
    ),
    choice('spell_replacement', 'Replace a Bard spell', 'many', [option('sleep', 'Sleep')], {
      parent: 'class',
      row: 'bard',
      count: [0, 1],
    }),
    choice(
      'spell_learning',
      'New Bard spells',
      'many',
      [
        option('bane', 'Bane'),
        option('command', 'Command'),
        option('healing_word', 'Healing Word'),
        option('thunderwave', 'Thunderwave'),
      ],
      { parent: 'class', row: 'bard_spells', count: [1 + swapped, 1 + swapped] },
    ),
  ];
}

/** The card for `picks`: the answers that stand, what is missing, and what the level gives. */
function cardFor(picks = {}, extra = {}) {
  const kept = {};
  const missing = [];
  // Answers open choices and change counts, so the choices are read again until they settle.
  for (let round = 0; round < 4; round += 1) {
    missing.length = 0;
    for (const item of choicesFor(kept)) {
      const given = item.row == null ? picks[item.id] : picks[item.id]?.[item.row];
      const open = (id) => item.options.some((entry) => entry.available && entry.id === id);
      const key = item.row == null ? item.id : `${item.id}.${item.row}`;
      if (item.pick === 'one') {
        const answer = open(given) ? given : item.default;
        if (answer) kept[item.id] = answer;
        else missing.push(key);
        continue;
      }
      const answer = (given || []).filter(open).slice(0, item.count[1]);
      if (given) kept[item.id] = { ...kept[item.id], [item.row]: answer };
      if (answer.length < item.count[0]) missing.push(key);
    }
  }
  const rolled = kept.hit_points === 'roll';
  return {
    stage: 'advancement',
    open: true,
    reason: null,
    waiting: false,
    level: 1,
    next_level: 2,
    earned_level: 2,
    maximum_level: 20,
    character: 'neri',
    name: 'Neri Vale',
    played: true,
    campaign_revision: 7,
    awarded_by: ['award_srd_advancement'],
    choices: choicesFor(kept),
    picks: kept,
    missing,
    ready: !missing.length,
    ...(missing.length
      ? {}
      : {
          gives: [
            { label: 'Character', value: 'Neri Vale' },
            { label: 'Level', value: 2 },
            { label: 'Maximum HP', value: rolled ? '11 to 18' : 15 },
            { label: 'Maximum HP gained', value: rolled ? '2 to 9' : 6 },
            ...(kept.class === 'bard'
              ? [
                  { label: 'New', value: 'Expertise, Jack of All Trades' },
                  { label: 'Class', value: 'Bard 2' },
                  { label: 'Hit Dice', value: '2 (was 1)' },
                  { label: 'Level 1 spell slots', value: '3 (was 2)' },
                ]
              : [
                  { label: 'New', value: 'Expertise, Sneak Attack' },
                  { label: 'Class', value: 'Rogue 1' },
                  { label: 'Tools', value: "Thieves' Tools" },
                ]),
          ],
        }),
    ...extra,
  };
}

/** What the rules recommend for the bard's level, as `cardFor` keeps it. */
const RECOMMENDED = cardFor({
  choice: { expertise: ['performance', 'persuasion'] },
  spell_learning: { bard_spells: ['healing_word'] },
}).picks;

/** The choice of the bard's level that `recommendedFor` can leave to the player. */
const YOURS = choicesFor({ class: 'bard' }).at(-1);

/**
 * The owner's answer to `character_offer` with `recommended`: each of `levels` with its choices. At
 * level `yours` the new spell is the player's: the levels stop there until `given`, their answers by
 * level, has it. `left` is the level that can't be taken yet.
 */
function recommendedFor(levels, { left = null, yours = null, given = {}, ...extra } = {}) {
  const spells = given[yours]?.spell_learning?.bard_spells || [];
  const stop = yours !== null && !spells.length ? yours : Infinity;
  const { spell_learning: _, ...rest } = RECOMMENDED;
  const choicesAt = (level) => [
    { key: 'class', label: 'Class', options: [`Bard ${level}`], from: 'default' },
    { key: 'subclass', label: 'Subclass', options: ['College of Lore'], from: 'only' },
    { key: 'choice.expertise', label: 'Expertise', options: ['Performance', 'Persuasion'], from: 'recommended' },
  ];
  const spellsAt = (level) => {
    const names = YOURS.options.filter((item) => spells.includes(item.id)).map((item) => item.label);
    return level === yours
      ? { key: 'spell_learning.bard_spells', label: YOURS.label, options: names, from: 'player' }
      : { key: 'spell_learning.bard_spells', label: YOURS.label, options: ['Healing Word'], from: 'recommended' };
  };
  if (stop < Infinity)
    left = { next_level: stop, picks: rest, choices: choicesAt(stop), yours: [YOURS], refused: null };
  return {
    character: 'neri',
    name: 'Neri Vale',
    campaign_revision: 7,
    levels: levels
      .filter((level) => level < stop)
      .map((level) => ({
        next_level: level,
        picks: level === yours ? { ...rest, spell_learning: { bard_spells: spells } } : RECOMMENDED,
        choices: [...choicesAt(level), spellsAt(level)],
        yours: level === yours ? [YOURS] : [],
        gives: [
          { label: 'Character', value: extra.name || 'Neri Vale' },
          { label: 'Level', value: level },
          { label: 'Maximum HP', value: 3 + 6 * level },
        ],
      })),
    left,
    ...extra,
  };
}

/** A level that is earned while something else, a fight, keeps it closed. */
const waitingOffer = (extra = {}) => ({
  ...cardFor(),
  open: false,
  waiting: true,
  reason: 'Finish the fight before levelling up.',
  choices: [],
  picks: {},
  missing: [],
  ready: false,
  ...extra,
});

/** A level due in a campaign whose rules have no level action yet. */
const oldRulesOffer = (extra = {}) => ({
  character: 'neri',
  name: 'Neri Vale',
  played: true,
  campaign_revision: 7,
  level: 1,
  next_level: 2,
  open: false,
  old_rules: true,
  ...extra,
});

/** The card of a druid whose Wild Shape forms an earlier version never asked for; `known` are saved already. */
function betweenLevelsCard(picks = {}, known = []) {
  const options = [
    option('riding_horse', 'Riding Horse'),
    option('rat', 'Rat'),
    option('spider', 'Spider'),
    option('wolf', 'Wolf'),
    option('weasel', 'Weasel'),
  ].filter((form) => !known.includes(form.id));
  const most = 4 - known.length;
  const given = picks.class_options?.wild_shape_forms;
  const forms = (given || []).filter((id) => options.some((form) => form.id === id)).slice(0, most);
  return {
    stage: 'between_levels',
    open: true,
    reason: null,
    waiting: false,
    level: null,
    next_level: null,
    earned_level: null,
    maximum_level: null,
    character: 'sela',
    name: 'Sela Marsh',
    played: true,
    campaign_revision: 7,
    awarded_by: null,
    choices: [
      choice('class_options', 'Wild Shape forms', 'many', options, { row: 'wild_shape_forms', count: [0, most] }),
    ],
    picks: given ? { class_options: { wild_shape_forms: forms } } : {},
    missing: [],
    ready: forms.length > 0,
    ...(forms.length ? { gives: [{ label: 'Options', value: 'Wolf' }] } : {}),
  };
}

module.exports = {
  betweenLevelsCard,
  cardFor,
  choice,
  oldRulesOffer,
  option,
  RECOMMENDED,
  recommendedFor,
  waitingOffer,
};
