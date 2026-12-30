# A button stays lit while what refuses it depends on a pick

- Part: Playing
- Why: a rule on something worked out from the player's pick, such as a spell's casting time, was asked before
  anything was picked. The button, or every value under it, then gave a reason that wasn't true for all of them.
- Test: `player_options` `a_check_on_a_value_worked_out_from_a_pick_waits_for_the_pick`

A `player_controls` calculation that reads an input still to pick waits for it, and so does everything that reads
that calculation. Each value offered, and the whole choice before a press, are still checked with the value in
place. The code is `prepare_player_control_values` in `crates/sylvia-app/src/package_mechanic.rs`.
