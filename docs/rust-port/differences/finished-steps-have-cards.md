# What the end of a turn finishes by itself has its card

- Part: Playing
- Why: an attack or spell still waiting when a turn ended was finished with it, and no card said so. A
  character lost Hit Points with no word why.
- Test: `a_waiting_bite_finished_by_the_turns_end_has_its_card`, `a_fall_begun_by_the_turns_end_has_its_card`,
  `a_fall_the_turns_end_cannot_finish_is_said_to_be_open` and
  `a_step_of_a_creature_the_player_cannot_see_is_finished_in_private` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`; the page draws those plays in
  `tests/frontend_finished_steps.test.cjs`.

Each step shows the card it would have had on its own, in the order it happened: before the turn's own card, or
after it for a step the end of the turn began, such as a fall. A step that waits for the player's choice
says that something is still to be finished, and not what. One the rules refuse to finish shows nothing; the
Game Master is told. This holds for every Ruleset.

In SRD Lite, a fall and the end of a forced retreat show nothing of a creature the player can't see. The Game
Master is told.
