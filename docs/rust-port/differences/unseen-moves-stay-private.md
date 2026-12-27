# A creature the player can't see moves without a card

- Part: Rulesets, packages and other content
- Why: when an enemy the player couldn't see moved, the card of the move named it and said how far it went.
- Test: `a_creature_the_player_cannot_see_moves_in_private`,
  `an_unseen_move_finished_after_an_attack_stays_private` and
  `a_spell_makes_a_creature_the_player_cannot_see_move_in_private` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`

What counts is whether the player can see the creature when the move ends. If not, there is no card, the
saved result names nobody and gives no distance, and the Game Master is told that the move wasn't shown. The
same goes for a move finished after an Opportunity Attack, and for one that Command or Fear forces. The
party's own moves are shown as before.
