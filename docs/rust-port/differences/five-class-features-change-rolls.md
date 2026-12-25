# Five class features change the rolls their text says

- Part: Playing
- Why: the five features were on the character sheet and did nothing.
- Test: `sylvia-owner/tests/srd_lite_features/mod.rs`, which plays every declared feature against
  what the book says of it (`book.json`).

- Danger Sense (Barbarian 2): Advantage on Dexterity saving throws, not while Incapacitated.
- Feral Instinct (Barbarian 7): Advantage on Initiative rolls.
- Indomitable Might (Barbarian 18): a Strength check or saving throw is never below the Strength
  score.
- Remarkable Athlete (Champion Fighter 3): Advantage on Initiative rolls and on Strength
  (Athletics) checks. The move it gives after a Critical Hit isn't in the game yet.
- Reliable Talent (Rogue 7): on a check with a skill or tool the Rogue is proficient in, a d20 of 9
  or lower counts as 10.

The card of a check or saving throw names the feature: "Advantage from", "Die raised by" or "Total
raised by".
