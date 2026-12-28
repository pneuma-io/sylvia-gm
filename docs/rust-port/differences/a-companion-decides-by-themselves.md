# A companion uses what turns a failed roll by themselves

- Part: Playing
- Why: a companion the Game Master plays stopped the reply with a question for the player, each time a
  roll of theirs failed.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (the `companion` plays of
  `plays/beside_the_book.json`).

The player is asked about a failed roll only for a character they play. A companion decides by
themselves, and the reply goes on:

- Tactical Mind: they roll the die after every failed check. The use goes only if the check then succeeds,
  so this costs nothing.
- Bardic Inspiration and Heroic Inspiration: they use it when it could be enough. When they keep it,
  nothing is said of it.
- Indomitable: they roll the failed saving throw again.
- False Life, with Temporary Hit Points already there: they have the higher number.

What is rolled, used and shown is the same as when the player says yes. A player who plays both
characters is asked for both.
