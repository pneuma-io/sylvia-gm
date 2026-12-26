# Tactical Mind can turn a failed check into a success

- Part: Playing
- Why: the Fighter's feature was on the character sheet and did nothing.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (the `tactical_mind` plays of
  `plays/fighter.json` and `plays/beside_the_book.json`).

When a level 2 Fighter fails an ability check by 10 or less and has a Second Wind left, the player
is asked whether to roll 1d10 and add it. The Second Wind is used only if the check then succeeds.
The check's card gains a line, "Extra die": what was rolled, what gave it, and whether the use was
spent. Each check asks once.

The question comes before the one for a Bardic Inspiration die. If the two together make the check,
both are used.
