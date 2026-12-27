# The End of turn card lists each saving throw once

- Part: Playing
- Why: the card counted one throw twice and showed its sum in the rules' own notation. A player couldn't tell how many
  throws were made, or which effect had ended.
- Test: `a_creature_that_shakes_off_sleep_shows_one_throw`, `two_effects_at_one_turn_end_show_two_throws` and
  `an_unseen_creatures_turn_end_shows_the_player_nothing` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`, and
  `every_saving_throw_at_the_end_of_a_turn_is_shown_by_one_rule` in `crates/sylvia-app/tests/audit_srd_content.rs`.

Each throw has one row: the creature and the spell, the ability, the DC and the outcome, with the d20, its modifier
and the total beside it. A throw that isn't rolled says whether it succeeded or failed. *Saving throws* counts those
rows. A new row, *Ended*, names what ended and why. One rule, `show_srd_end_turn_save`, writes the row for every
spell. A creature the player can't see gets no card at its turn's end; the Game Master is told instead.
