# What a creature does when it dies comes by itself

- Part: Rulesets, packages and other content
- Why: a Death Burst only happened if the Game Master remembered it, and often it didn't happen at all.
- Test: `a_burst_comes_by_itself_right_after_the_death`, `a_burst_that_kills_a_second_mephit_makes_it_burst_too`,
  `the_last_enemys_burst_brings_a_character_down_before_the_fight_ends`,
  `without_a_map_the_game_master_is_reminded_of_the_burst`,
  `an_entry_at_a_death_the_rules_cannot_carry_out_holds_no_turn_open` and
  `a_042_fight_takes_every_automatic_step_after_the_rules_update` in
  `crates/sylvia-owner/tests/srd_lite_scenarios/creature_entries.rs`.

- In a fight with a Combat map the rules carry it out themselves, right after the death and before anything
  else, on anyone's turn. Its card is in the Story like any other area's.
- A burst that kills another creature that bursts makes that one burst next. The last enemy's burst comes
  before the fight ends.
- Outside a fight the Game Master gets word of it on the creature, as before.
- If the rules can't tell who it touches, the Game Master gets that word, and the turn goes on. Ending the turn
  or the fight never waits for a burst.
