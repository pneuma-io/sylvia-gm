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

/**
 * The owner's answer to `character_offer` with `recommended`: each of `levels` with its choices.
 * `left` is the level that needs the player.
 */
function recommendedFor(levels, { left = null, ...extra } = {}) {
  return {
    character: 'neri',
    name: 'Neri Vale',
    campaign_revision: 7,
    levels: levels.map((level) => ({
      next_level: level,
      picks: RECOMMENDED,
      choices: [
        { label: 'Class', options: [`Bard ${level}`], from: 'default' },
        { label: 'Subclass', options: ['College of Lore'], from: 'only' },
        { label: 'Expertise', options: ['Performance', 'Persuasion'], from: 'recommended' },
        { label: 'New Bard spells', options: ['Healing Word'], from: 'recommended' },
      ],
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

module.exports = { cardFor, choice, oldRulesOffer, option, RECOMMENDED, recommendedFor, waitingOffer };
