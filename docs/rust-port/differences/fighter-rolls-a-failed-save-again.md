# A Fighter can roll a failed saving throw again

- Part: Playing
- Why: Indomitable had a count on the character sheet, and no rule let a player use it.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (the `indomitable` plays of `plays/fighter.json` and
  `plays/beside_the_book.json`).

When a Fighter of level 9 or higher fails a saving throw and has a use left, the player is asked whether
to roll it again with their Fighter level added. The use is spent and the new roll stands. If that fails
too and another use is left, they are asked again. A Death Saving Throw counts. Nobody is asked about a
save that fails without a roll.

The card gives the new roll and total, with a line such as "Rolled again: Indomitable, +9. Uses left: 0".
