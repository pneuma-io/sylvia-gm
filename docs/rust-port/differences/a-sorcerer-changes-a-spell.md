# A Sorcerer changes a spell

- Part: Playing
- Why: nine of the ten Metamagic options could not be chosen, because nothing carried them out.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (their plays in `plays/sorcerer.json` and
  `plays/beside_the_book.json`).

A Sorcerer can now choose any of the ten Metamagic options on the level-up card. Each is a button on the character
sheet, pressed before the spell is cast: "Distant Spell is ready for your next spell." Pressed again, it is taken back.
The points are spent when the spell is cast. A spell the option can't be used on is refused with the reason, and
nothing is spent.

- Careful Spell: the caster and their allies succeed on every save against the spell, as many as the Charisma modifier,
  and take no damage where a success would mean half. The player is asked when there are more of them.
- Distant Spell: twice the range, or 30 feet for a range of Touch.
- Empowered Spell: the lowest damage dice are rolled again, as many as the Charisma modifier, those below the die's
  average only.
- Extended Spell: twice as long, up to 24 hours, with Advantage on saves to keep Concentration on it.
- Heightened Spell: one creature has Disadvantage on every save against the spell, later ones too. The player is asked
  which when the spell reaches several.
- Seeking Spell: the d20 of a miss is rolled again.
- Subtle Spell: no words, gestures or materials, unless a material has a price or is used up.
- Transmuted Spell: the player picks the new damage type on the button.
- Twinned Spell: one more creature, without a higher slot.

One option is ready at a time. Empowered Spell and Seeking Spell may stand beside another; they cost their point only
when dice are rolled again.
