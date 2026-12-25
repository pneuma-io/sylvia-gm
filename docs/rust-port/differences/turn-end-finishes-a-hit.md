# Ending a turn finishes an attack or spell that hit

- Part: Playing
- Why: a hit takes more than one step, because the target may react before the damage. Ending the
  turn or the fight took only the first step and then failed. The turn could not end, and each try
  could roll the attack again.
- Test: the `ending_the_turn_` scenarios in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`, and
  `crates/sylvia-app/tests/action_guarantee_runs.rs`

When the Game Master ends a turn with an attack or spell unfinished, the app now carries it out to
its end: the roll, the hit and the damage, however many steps it takes. The turn end's result lists
each step with its card for the Game Master; the story doesn't show those cards. If the turn end is
refused for another reason, nothing is saved, and trying again gives the same roll. The same spell
left unfinished in a later round or fight rolls anew. It works the same for any Ruleset that says how
its actions are finished.
