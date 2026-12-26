# The cards of a move an Opportunity Attack can stop read plainly

- Part: Playing
- Why: the two cards showed the player words from inside the rules, such as "Native Opportunity Attack
  prepared" and "Saved movement continued through the native movement owner".
- Test: `each_card_of_a_move_two_wolves_could_stop_reads_plainly`,
  `the_card_of_a_move_stopped_twice_says_it_is_made_only_at_its_end` and
  `the_card_of_a_move_called_off_reads_plainly` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

The cards are called "Opportunity Attack" and "Rest of the move". They say that the attack is ready to be
rolled or that none is made, and that the rest of the move has been made, waits for another Opportunity
Attack or is called off. They name nobody, so they give away no creature the player can't see.
