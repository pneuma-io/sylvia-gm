# A step the rules refuse goes to the Game Master, and the player is answered

- Part: Playing
- Why: when the rules refused a step Sylvia takes by itself, such as beginning a creature's turn, the reply
  stopped with an error before the Game Master was asked, and the next message met the same step (#1292).
- Test: `a_refused_automatic_step_goes_to_the_game_master_with_the_reason` and
  `a_refused_automatic_step_never_stops_the_answers` and
  `the_game_master_carries_out_a_step_sylvia_cannot_take` in `crates/sylvia-owner/tests/question_set_aside.rs`;
  `a_turn_the_rules_refuse_to_begin_leaves_every_message_answered` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

The Game Master is told the reason in a private line, has every tool the campaign offers, and may answer the
player in words. Sylvia takes the step again once another operation has been carried out, and once at the next
message. The private record keeps `automatic_engine_transition_refused` with the step and the reason. The player
isn't shown any of it.

A step the rules could not work out is treated the same, and so are two faults of a ruleset: more than one
automatic step due at once, and an automatic step that needs inputs. A campaign that changed meanwhile, a save that
failed and the player's own Stop end the reply as before.

One recorded turn ends another way because of this, and `audit_turn_vectors` names it with the place where it
leaves its recording: its automatic step needs inputs, and the reply ended with an error. The step is still never
carried out with made-up inputs.
