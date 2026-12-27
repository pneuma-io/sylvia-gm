// The level-up card: the choices the rules offer, drawn by how each is answered, and its place in
// the story. The card never works out a rule: what it shows is the owner's answer.
const test = require('node:test');
const assert = require('node:assert/strict');
const { runFrontend } = require('./frontend_sources.cjs');
const { cardFor, choice, oldRulesOffer, option, recommendedFor, waitingOffer } = require('./level_up_rules.cjs');

const sandbox = { window: {}, document: { addEventListener() {} } };
runFrontend(sandbox, {
  expose: { levelUpTest: ['state', 'draftOf', 'levelUpCardMarkup', 'pressed', 'withAnswer', 'withLevelUpCards'] },
});
const { state, draftOf, levelUpCardMarkup, pressed, withAnswer, withLevelUpCards } = sandbox.window.levelUpTest;
const plain = (value) => JSON.parse(JSON.stringify(value));

function fresh() {
  state.levelUpDrafts.clear();
}

test('the open card shows the choices, the answers it starts with, and the locked options with their reasons', () => {
  fresh();
  const html = levelUpCardMarkup('session-1', cardFor());
  assert.match(html, /Level 2 earned/);
  assert.match(html, /Neri Vale: level 1 → 2/);
  assert.match(html, /<span>Bard 2<\/span><\/div>/);
  assert.match(html, /class="lu-option selected"[^>]*data-lu-pick="class" data-lu-value="bard"/);
  assert.match(html, /class="lu-option selected"[^>]*data-lu-pick="hit_points" data-lu-value="fixed"/);
  assert.match(html, /Expertise · Jack of All Trades/);
  assert.match(html, /2 options Neri Vale can&#39;t take now/);
  assert.match(html, /Wizard: <span>Needs Intelligence 13\.<\/span>/);
  assert.doesNotMatch(html, /data-lu-value="wizard"/);
  assert.match(html, /5 \+ Con 1/);
  assert.match(html, /1d8 \+ 1/);
  assert.match(html, /<b>Expertise<\/b><span class="lu-state need">0 of 2</);
  assert.match(html, /<b>Replace a Bard spell<\/b><span class="lu-state done">Optional</);
  assert.match(html, /Make each needed choice first\./);
  assert.match(html, /data-level-up-take[^>]*disabled/);
  assert.doesNotMatch(html, /What this level gives/);
});

test('a complete card says what the level gives and opens its button', () => {
  fresh();
  const ready = cardFor({
    choice: { expertise: ['performance', 'persuasion'] },
    spell_learning: { bard_spells: ['bane'] },
    hit_points: 'roll',
  });
  const html = levelUpCardMarkup('session-1', ready);
  assert.match(html, /What this level gives/);
  assert.match(html, /<dt>Maximum HP<\/dt><dd>11 to 18<\/dd>/);
  // The card's head has the name already.
  assert.doesNotMatch(html, /<dt>Character<\/dt>/);
  assert.match(html, /This applies at once\./);
  assert.doesNotMatch(html, /data-level-up-take[^>]*disabled/);

  const busy = levelUpCardMarkup('session-1', ready, { busy: true });
  assert.match(busy, /Sylvia is responding\. You can level up when the reply ends\./);
  assert.match(busy, /data-level-up-take[^>]*disabled/);
  const asked = levelUpCardMarkup('session-1', ready, { choicePending: true });
  assert.match(asked, /Answer the question that is waiting first\./);
  assert.match(asked, /data-level-up-take[^>]*disabled/);
});

test('the button names a class the character is new to', () => {
  fresh();
  assert.match(levelUpCardMarkup('session-1', cardFor({})), />Level up to 2<\/button>/);
  fresh();
  const html = levelUpCardMarkup('session-1', cardFor({ class: 'rogue' }));
  assert.match(html, />Level up to Rogue 1<\/button>/);
  assert.match(html, /<dt>Tools<\/dt><dd>Thieves(?:'|&#39;) Tools<\/dd>/);
});

test('an action that would refuse says so on the card before the press', () => {
  fresh();
  const html = levelUpCardMarkup(
    's',
    cardFor({}, { ready: false, missing: [], refused: 'These rules need a free hand.' }),
  );
  assert.match(html, /These rules need a free hand\./);
  assert.match(html, /data-level-up-take[^>]*disabled/);
});

test('a level earned in a fight waits and says why, with nothing to press', () => {
  fresh();
  const html = levelUpCardMarkup('session-1', waitingOffer());
  assert.match(html, /Level 2 earned/);
  assert.match(html, /Finish the fight before levelling up\./);
  assert.doesNotMatch(html, /<button/);
});

test('a campaign on earlier rules gets the note and the update button', () => {
  fresh();
  const html = levelUpCardMarkup('session-1', oldRulesOffer());
  assert.match(html, /This campaign uses an earlier version of its rules\./);
  assert.match(html, /data-level-up-update>Update campaign rules<\/button>/);
  assert.doesNotMatch(html, /data-level-up-take/);
});

test('a choice with nothing left says so and holds nothing up', () => {
  fresh();
  const knowledge = choice('choice', 'Primal Knowledge', 'many', [], { row: 'primal_knowledge', count: [0, 0] });
  const html = levelUpCardMarkup('s', cardFor({}, { choices: [knowledge], missing: [], ready: true }));
  assert.match(html, /<b>Primal Knowledge<\/b><span class="lu-state done">Nothing left</);
  assert.match(html, /There(?:'|&#39;)s nothing left on this list for Neri Vale\. The level goes ahead without it\./);
  assert.doesNotMatch(html, /data-level-up-take[^>]*disabled/);
});

test('a list with fewer left than the level gives says so', () => {
  fresh();
  const short = (ids) =>
    choice(
      'spell_learning',
      'New Paladin spells',
      'many',
      ids.map((id) => option(id, id)),
      { row: 'paladin_spells', count: [ids.length, ids.length], asks: 4 },
    );
  const html = (ids) =>
    levelUpCardMarkup('s', cardFor({}, { choices: [short(ids)], missing: ['spell_learning.paladin_spells'] }));
  assert.match(
    html(['Heroism', 'Command']),
    /The rules give 4 here, but only 2 are left on this list, so take them all\./,
  );
  assert.match(html(['Heroism', 'Command']), /<span class="lu-state need">0 of 2</);
  assert.match(html(['Heroism']), /The rules give 4 here, but only 1 is left on this list, so take that one\./);
  assert.match(html([]), /nothing left on this list for Neri Vale/);
});

test('each kind of choice is drawn by how it is answered', () => {
  fresh();
  const drawn = (item, picks) =>
    levelUpCardMarkup('s', cardFor({}, { character: item.id, choices: [item], picks, missing: [] }));
  const many = Array.from({ length: 9 }, (_, index) => option(`feat_${index}`, `Feat ${index}`));
  // A long plain list reads as chips, a short one as rows.
  assert.match(drawn(choice('feat', 'Feat', 'one', many), { feat: 'feat_3' }), /lu-chip selected"[^>]*="feat_3"/);
  assert.match(drawn(choice('oath', 'Oath', 'one', many.slice(0, 3)), {}), /class="lu-option"/);
  const points = drawn(
    choice('increase', 'Ability increase', 'allocate', [option('strength', 'Strength', { aside: '15', max: 2 })], {
      points: 2,
    }),
    { increase: { strength: 2 } },
  );
  assert.match(points, /Points to place: 2\./);
  assert.match(points, /Strength 15 \+2/);
  const linked = [option('parry', 'Parry', { needs: ['stance'] }), option('stance', 'Stance')];
  assert.match(
    drawn(choice('technique', 'Techniques', 'many', linked, { count: [2, 2] }), {}),
    />Parry<small>With Stance\.<\/small>/,
  );
  linked[0].detail = 'Turn a blow aside.';
  assert.match(
    drawn(choice('technique', 'Techniques', 'many', linked, { count: [2, 2] }), {}),
    />Parry<small>With Stance\. Turn a blow aside\.<\/small>/,
  );
  const name = drawn(choice('motto', 'Motto', 'text', [], { max_length: 40 }), { motto: 'Hold "fast"' });
  assert.match(name, /<input type="text"[^>]*maxlength="40"[^>]*value="Hold &quot;fast&quot;"/);
  const scores = drawn(choice('scores', 'Scores', 'assign', [option('might', 'Might')], { values: [15, 12] }), {
    scores: { might: 12 },
  });
  assert.match(scores, /<option value="1" selected>12<\/option>/);
});

test('pressing an option changes only the answer it belongs to', () => {
  const two = choice('choice', 'Expertise', 'many', [], { row: 'expertise', count: [2, 2] });
  assert.deepEqual(plain(pressed(two, undefined, 'a')), ['a']);
  assert.deepEqual(plain(pressed(two, ['a', 'b'], 'c')), ['a', 'b'], 'a full list keeps what it has');
  assert.deepEqual(plain(pressed(two, ['a', 'b'], 'a')), ['b']);
  const swap = choice('swap', 'Swap', 'many', [], { count: [0, 1] });
  assert.deepEqual(plain(pressed(swap, ['a'], 'b')), ['b'], 'a choice of one moves');
  assert.equal(pressed(choice('class', 'Class', 'one', []), 'bard', 'rogue'), 'rogue');

  const raise = choice(
    'increase',
    'Increase',
    'allocate',
    [option('str', 'S', { max: 2 }), option('dex', 'D', { max: 1 })],
    { points: 2 },
  );
  assert.deepEqual(plain(pressed(raise, undefined, 'str')), { str: 1 });
  assert.deepEqual(plain(pressed(raise, { str: 1 }, 'str')), { str: 2 });
  assert.deepEqual(plain(pressed(raise, { str: 1 }, 'dex')), { str: 1, dex: 1 });
  assert.deepEqual(plain(pressed(raise, { str: 2 }, 'str')), {}, 'pressing a full option clears it');
  assert.deepEqual(plain(pressed(raise, { str: 2 }, 'dex')), { dex: 1 }, 'with no point left it starts over');

  assert.deepEqual(plain(withAnswer({ class: 'bard', choice: { style: ['x'] } }, two, ['a'])), {
    class: 'bard',
    choice: { style: ['x'], expertise: ['a'] },
  });
});

test('the page keeps its answers for a level until the owner has them, by session, character and level', () => {
  fresh();
  const draft = draftOf('s', cardFor());
  draft.asked = 1;
  draft.picks = { class: 'rogue' };
  assert.equal(draftOf('s', cardFor()).picks.class, 'rogue');
  assert.equal(draftOf('other', cardFor()).picks.class, 'bard');
  assert.equal(draftOf('s', cardFor({}, { next_level: 3 })).picks.class, 'bard');
});

test('the card follows the award that earned it, or ends the story', () => {
  fresh();
  const award = { message_id: 'award', kind: 'evidence', content: { tool_name: 'award_srd_advancement' } };
  const later = { message_id: 'later', kind: 'assistant', content: {} };
  const html = withLevelUpCards([award, later], ['AWARD', 'LATER'], [cardFor()], { sessionId: 's' }).join('');
  assert(html.indexOf('AWARD') < html.indexOf('level-up-card'));
  assert(html.indexOf('level-up-card') < html.indexOf('LATER'));
  const end = withLevelUpCards([later], ['LATER'], [cardFor()], { sessionId: 's' });
  assert.equal(end.length, 2);
  assert.match(end[1], /level-up-card/);
});

test("a companion's card comes after the player's own, folded", () => {
  fresh();
  const bram = cardFor({}, { character: 'bram', name: 'Bram', played: false });
  const award = { message_id: 'award', kind: 'evidence', content: { tool_name: 'award_srd_advancement' } };
  const html = withLevelUpCards([award], ['AWARD'], [bram, cardFor()], { sessionId: 's' }).join('');
  const [, own, companion] = html.split('<section class="level-up-card"');
  assert.match(own, /Neri Vale: level 1 → 2/);
  assert.doesNotMatch(own, /<details class="lu-companion"/);
  assert.match(companion, /Bram: level 1 → 2/);
  assert.match(companion, /<details class="lu-companion"[^>]*><summary>Choose what level 2 gives Bram<\/summary>/);
  // Its choices are read when the player opens it.
  assert.doesNotMatch(companion, /data-level-up-take/);
});

// A companion's open card, with what the rules recommend.
function recommendedCard(levels, extra = {}, held = {}) {
  fresh();
  const bram = cardFor({}, { character: 'bram', name: 'Bram', played: false, earned_level: 4 });
  const plan = recommendedFor(levels, { character: 'bram', name: 'Bram', ...extra });
  Object.assign(draftOf('s', bram), { plan, given: extra.given || {} });
  return levelUpCardMarkup('s', bram, held);
}

test("a companion's card lists every pick of every waiting level by name before anything is taken", () => {
  const html = recommendedCard([2, 3, 4]);
  assert.match(html, /<summary>Choose what levels 2 to 4 give Bram<\/summary>/);
  assert.match(html, /<h3>Bram: level 1 → 4<\/h3><span>Recommended choices<\/span>/);
  for (const level of [2, 3, 4]) assert.match(html, new RegExp(`<b>Level ${level}</b>`));
  assert.equal(html.match(/<dt>Expertise<\/dt><dd>Performance, Persuasion<\/dd>/g).length, 3);
  assert.equal(html.match(/<dd>College of Lore <small>This is the only one left<\/small><\/dd>/g).length, 3);
  assert.match(html, /<dt>Maximum HP<\/dt><dd>27<\/dd>/);
  assert.match(html, /data-level-up-own>Choose myself<\/button>/);
  assert.match(html, /data-level-up-take>Level up to 4<\/button>/);

  const busy = recommendedCard([2], {}, { busy: true });
  assert.match(busy, /Sylvia is responding\. You can level up when the reply ends\./);
  assert.match(busy, /data-level-up-take disabled/);
});

test('a level the rules recommend only part of asks the player for the rest, on the same card', () => {
  const open = recommendedCard([2, 3, 4], { yours: 3 });
  assert.match(open, /<h3>Bram: level 1 → 2<\/h3>/);
  assert.match(open, /<b>New Bard spells<\/b><span class="lu-state need">0 of 1<\/span>/);
  assert.match(open, /Choose this one yourself\./);
  assert.match(open, /data-lu-pick="spell_learning\.bard_spells" data-lu-level="3" data-lu-value="bane"/);
  assert.match(open, /This applies at once\. Level 3 waits for your choice\./);
  assert.match(open, /data-level-up-take>Level up to 2<\/button>/);
  // What the rules do recommend for that level is filled in.
  assert.equal(open.match(/<dt>Expertise<\/dt>/g).length, 2);

  const given = { 3: { spell_learning: { bard_spells: ['bane'] } } };
  const answered = recommendedCard([2, 3, 4], { yours: 3, given });
  assert.match(answered, /class="lu-chip selected"[^>]*data-lu-level="3" data-lu-value="bane"/);
  assert.match(answered, /<span class="lu-state done">1 of 1<\/span>/);
  assert.match(answered, /data-level-up-take>Level up to 4<\/button>/);

  const first = recommendedCard([2, 3], { yours: 2 });
  assert.match(first, /Make each needed choice first\./);
  assert.match(first, /data-level-up-take disabled>Level up to 2<\/button>/);
});

test('a level the action would refuse ends the recommended ones and says why', () => {
  const left = { next_level: 4, picks: {}, choices: [], yours: [], refused: 'A hand must be free.' };
  const refused = recommendedCard([2, 3], { left });
  assert.match(refused, />Level up to 3<\/button>/);
  assert.match(refused, /Level 4 can&#39;t be taken like this: A hand must be free\./);
});

test('options that are the last ones left are not called recommended', () => {
  const left = {
    next_level: 4,
    picks: {},
    choices: [
      { key: 'spells', label: 'New spells', options: ['Light', 'Thaumaturgy'], from: 'only' },
      { key: 'cantrips', label: 'New cantrips', options: ['Mending'], from: 'last_resort' },
    ],
    yours: [],
    refused: null,
  };
  const html = recommendedCard([2, 3], { left });
  assert.match(html, /<dd>Light, Thaumaturgy <small>These are the only ones left<\/small><\/dd>/);
  assert.match(html, /<dd>Mending <small>Nothing better is left<\/small><\/dd>/);
});

test('choices sent from an earlier version keep their marker in the story', () => {
  fresh();
  const sent = {
    message_id: 'sent',
    kind: 'user',
    content: {
      level_up_choice: { character: 'neri', level: 2 },
      ooc_text: 'Level-up choices for Neri Vale, character level 2:\n- Class: Bard 2',
    },
  };
  const html = withLevelUpCards([sent], ['SENT'], [], { sessionId: 's' }).join('');
  assert.match(html, /Neri Vale's level 2 choices sent/);
  assert(html.indexOf('choices sent') < html.indexOf('SENT'));
  assert.doesNotMatch(html, /level-up-card/);
});

test('a story with no offers gets no card and no error', () => {
  assert.equal(withLevelUpCards([{ message_id: 'a' }], ['A'], undefined).join('|'), 'A');
  assert.equal(withLevelUpCards([{ message_id: 'a' }], ['A'], []).join('|'), 'A');
});

test('the page escapes the rules’ text', () => {
  fresh();
  const html = levelUpCardMarkup('s', cardFor({}, { name: '<b>Neri</b>' }));
  assert.doesNotMatch(html, /<b>Neri<\/b>/);
  assert.match(html, /&lt;b&gt;Neri&lt;\/b&gt;/);
});
