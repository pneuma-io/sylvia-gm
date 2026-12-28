# In a fight, the Game Master can call for an ability or skill check

- Part: Rulesets, packages and other content
- Why: the Game Master had no check to roll once a fight ran, so forcing a door or picking a lock in a
  fight was told without dice, or refused.
- Test: `a_check_in_a_fight_takes_the_action_once`, `a_check_that_is_no_action_costs_nothing`,
  `a_check_refused_as_free_is_made_with_the_action`, `the_named_actions_keep_their_own_checks_in_a_fight`,
  `an_enemy_forces_a_door_with_its_own_modifier` and
  `a_creature_the_player_cannot_see_is_checked_in_private` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`

SRD Lite's new action `make_srd_check_action` rolls the check with the creature's own modifier and takes its
Action, on its own turn. A second one the same turn is refused. A climb or a jump that is part of a move, or
something forced on the creature, takes no Action: only Strength, Dexterity or Constitution, with Athletics,
Acrobatics or no skill. Each refusal says what to do instead.

A Wisdom or Intelligence check by a character shows its roll and total, but not the DC or whether it
succeeded. The story says what the character finds or makes of it.

Hide, Search, Study and Influence keep their own checks in a fight. When the player can't see the creature,
they get no card, and the saved result names nobody.
