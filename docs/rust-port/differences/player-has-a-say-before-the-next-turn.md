# The player has a say before the next turn begins

- Part: Playing
- Why: when the player's only character had fallen, the rules rolled its save and passed its turn by
  themselves, so the reply went on to the next turn, and the next save. A character could go from the first
  save to death in one reply, with nothing the player could do between.
- Test: the scenarios `a_fallen_character_*`, `a_retry_after_a_fallen_characters_save_makes_no_other`,
  `after_the_player_character_dies_a_reply_plays_one_round` and
  `a_fight_without_the_player_character_plays_one_round_a_reply` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`, and
  `a_turn_the_rules_pass_inside_anothers_end_is_the_replys_last`,
  `a_turn_order_the_engine_keeps_goes_round_once_a_reply`,
  `acting_inside_anothers_turn_is_no_turn_of_ones_own`, `a_turn_handed_over_and_taken_back_is_one_turn`,
  `telling_something_in_a_new_turn_does_not_end_it` and `a_retry_plays_the_turn_that_had_just_begun` in
  `crates/sylvia-owner/tests/player_has_a_say.rs`, on Rulesets made up for them.

A reply now tells what happened and stops, and the next turn begins after the player writes:

- when the rules pass the turn of a character the player plays, such as a fallen character's after its save;
- when a creature the Game Master plays would begin a second turn since the player last wrote or pressed
  something. This happens only when no turn in the round is the player's: their character has died and the
  companions fight on, or the companions fight without it. Such a fight is now told a round at a time.

A Retry counts from the same point and makes no second save. A save that asks the player something ends its
reply there, and the reply to what they write next makes one save. Nothing changes in a round where the player takes a turn.

The app asks only whose turn it is, who controls each character, and whether a turn end the Ruleset declares
(`action_guarantees.boundaries.turn_end`) is on offer. A Ruleset that declares none keeps the first case as it
was; one whose sides act together keeps the second. A Ruleset that passes a turn inside the end of another's
is stopped when a turn comes up again; without declared turn ends that takes a second creature of the Game
Master's in the order. A creature that acts inside another's turn, as one that is made to flee does, has no
turn of its own for that, and the turn it interrupts isn't a second one when it goes on; neither is a turn
handed to a mount and taken back in the same round. The reference for authors is `docs/reference/content-formats.md`,
"Turn ends, and the player's say". The code is `crates/sylvia-agent/src/provider_turn/hand_back.rs`.
