# Danger Sense, Feral Instinct and Remarkable Athlete work

- Part: Playing
- Why: the three features were on the character sheet and did nothing.
- Test: `sylvia-owner/tests/srd_lite_features/mod.rs`, which plays every declared feature against
  what the book says of it (`book.json`).

A Barbarian of level 2 or higher has Advantage on Dexterity saving throws while they aren't
Incapacitated, and from level 7 Advantage on Initiative rolls. A Champion Fighter of level 3 or higher has Advantage on Initiative rolls and on
Strength (Athletics) checks. The card of a check or saving throw says which feature its Advantage
came from ("Advantage from: Danger Sense"). The move Remarkable Athlete gives after a Critical Hit
isn't in the game yet.
