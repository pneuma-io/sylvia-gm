# A creature stopped for good on its way no longer holds up the fight

- Part: Playing
- Why: a creature that walked out of an enemy's reach and was dropped, killed, grabbed or shoved Prone
  by the Opportunity Attack left the rest of its move waiting. Nobody could finish that move, and its turn
  could not end until the Game Master thought to cancel it.
- Test: `a_creature_killed_on_its_way_ends_its_move_and_its_turn` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`, and the scenarios beside it.

SRD Lite now ends the rest of the move itself as soon as the creature can no longer move: it is dead
or at 0 Hit Points, or something holds its Speed at 0. It does the same when
a Prone creature hasn't the movement for the rest, crawling at twice the cost or standing up for half its Speed. The distance it
walked stays, the card says the move ends there, and no other enemy is asked about a move that isn't
happening. The turn's end and the fight's end look once more, so a creature stopped later, or a
campaign saved with such a move waiting, goes on too.

A move that can still go on is still the Game Master's to finish or cancel. The refusal now says so:
"A move is waiting: the Game Master settles its Opportunity Attack, then finishes or cancels it.
If nothing happens, ask the Game Master to finish or cancel it."

`read_srd_creature_can_move` is the one statement of whether a creature can move,
`read_srd_saved_movement_halt` says why a waiting move is over, if it is,
`check_srd_saved_movement_is_over` says whether a waiting move still holds up the turn's end and the
fight's end, and `end_srd_halted_saved_movement` ends the move. All four are in
`rulesets/srd-lite/runtime/ruleset.yaml`. The map's End turn button asks the third, so it is off
while the player's own move waits, and on once the move is over.
