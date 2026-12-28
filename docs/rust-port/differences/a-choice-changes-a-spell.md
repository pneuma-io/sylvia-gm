# A level's choice changes a spell

- Part: Playing
- Why: Agonizing Blast and Eldritch Spear could not be chosen, because nothing carried them out.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (their plays in `plays/warlock.json` and
  `plays/beside_the_book.json`).

A Warlock can now choose Agonizing Blast and Eldritch Spear on the level-up card, each for a cantrip they know.

Agonizing Blast adds the Charisma modifier to every damage roll of that cantrip, so to each beam of Eldritch Blast.
The card of the spell says "Each damage roll +4" and names the feature. Eldritch Spear lets the cantrip reach 30 feet
further for each Warlock level.

A companion's card for a Warlock starts with Agonizing Blast for Eldritch Blast.
