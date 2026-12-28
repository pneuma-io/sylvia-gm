# Everyone has their Reaction from the start of a fight

- Part: Playing
- Why: A new character's Reaction only came with their first turn in a fight. Until then Shield, an Opportunity Attack and every other Reaction were refused as already spent.
- Test: `everyone_in_a_new_fight_has_their_reaction`, `shield_answers_before_the_mages_first_turn`, `a_companion_strikes_before_their_first_turn_and_once_a_round` and `a_042_character_strikes_before_their_first_turn` (`crates/sylvia-owner/tests/srd_lite_scenarios.rs`)

When a fight starts, everyone in it has their Reaction. It is spent when they use it and comes back on their next turn, as before. A character saved by 0.4.2 gets the same.
