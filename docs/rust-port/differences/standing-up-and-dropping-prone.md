# A creature can stand up, and drop Prone

- Part: Rulesets, packages and other content
- Why: nothing in the rules ended Prone, so a creature knocked down by a shove or a fall stayed down for
  the rest of the fight, and a player could drop Prone only in words, which changed nothing.
- Test: `a_player_drops_prone_crawls_and_stands_up`, `an_enemy_knocked_prone_stands_up_on_its_turn`,
  `a_change_of_posture_that_cannot_be_is_refused` and `a_held_creature_cannot_stand_up` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`

SRD Lite's new action `change_srd_posture` stands a creature up for half its Speed, or drops it Prone
for free. The Combat map shows a player whichever of the two applies, with the feet it takes before the
press, and the Game Master uses the same action for enemies and companions. Outside a fight it costs
nothing. A Speed of 0 allows neither.
