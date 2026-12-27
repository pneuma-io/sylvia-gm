# A creature can stand up, and drop Prone

- Part: Rulesets, packages and other content
- Why: nothing in the rules ended Prone, so a creature knocked down by a shove or a fall stayed down for
  good. Told "I stand up", the Game Master could only move the character, who stayed Prone.
- Test: `a_player_drops_prone_crawls_and_stands_up`, `everybody_stands_up_when_told_and_pays_once`,
  `an_enemy_knocked_prone_stands_up_on_its_turn`, `a_change_of_posture_that_cannot_be_is_refused`,
  `a_held_creature_cannot_stand_up`, `a_move_while_prone_says_it_was_a_crawl` and
  `a_creature_the_player_cannot_see_changes_its_posture_in_private` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`

SRD Lite's new action `change_srd_posture` stands a creature up for half its Speed, or drops it Prone
for free. The Combat map shows a player whichever of the two applies, with the feet it takes before the
press, and the Game Master uses the same action for a character, a companion or an enemy. Outside a fight
it costs nothing. A Speed of 0 allows neither.

A move made while Prone says "Crawling" on its card, with the extra foot for each foot. A move the Game
Master records without the map now costs that extra foot too.

When the player can't see the creature, they get no card, and the saved result names nobody. The Game
Master is told what happened.
