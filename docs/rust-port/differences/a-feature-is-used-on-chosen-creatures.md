# A feature is used on the party, at a point or on a weapon

- Part: Playing
- Why: Preserve Life, Land's Aid and Sacred Weapon were names on the character sheet that did nothing.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (their plays in `plays/cleric.json`, `plays/druid.json`,
  `plays/paladin.json` and `plays/beside_the_book.json`), and `tests/frontend_owner_options.test.cjs`.

Preserve Life is a button on the character sheet. It finds the Cleric and their allies within 30 feet who are at
half their Hit Points or fewer, and shares 5 Hit Points per Cleric level among them, none past half. When that
isn't enough for everyone the player is asked who comes first. Outside a fight the party is near enough.

Land's Aid is a button on the map. The player chooses a point within 60 feet; enemies within 10 feet of it save
against its damage, and one hurt ally there regains Hit Points, the player's choice where there are several.
Outside a fight a second button on the character sheet heals one of the party.

A companion the Game Master plays doesn't stop the reply for either choice: they share Preserve Life evenly, and
Land's Aid heals whoever has lost the most.

Sacred Weapon is a button on the character sheet, pressed before the turn's Attack action. For 10 minutes the
weapon adds the Paladin's Charisma modifier to its attack rolls and sheds light, and two more buttons switch its
hits between its normal damage and Radiant. It ends when the weapon is no longer carried. A turn that ends without
an attack roll didn't use it, so the use comes back and the turn's card says so.

A ruleset can have a feature take the whole party, or a point: a `per_feature` control that also binds `party` or
`aim_point` stands for the features that ask for them. A control that takes the character and the party stands with
the character's features, not with the party's rests.
