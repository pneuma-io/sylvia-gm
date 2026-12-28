# Prone ends outside a fight

- Part: Rulesets, packages and other content
- Why: a character who fell outside a fight was still Prone after a five-hour walk and a Long Rest, and
  began the next fight that way.
- Test: `a_fall_outside_a_fight_is_over_when_the_story_goes_on`, `a_fight_starts_with_an_old_prone_gone`,
  `a_bystander_with_an_old_prone_is_up_once_time_passes`, `the_end_of_a_fight_gets_a_prone_creature_up`,
  `a_character_healed_after_the_fight_stands`, `a_creature_that_cannot_stand_starts_the_next_fight_prone`,
  `a_fight_starts_with_a_helpless_creature_still_prone` and
  `a_creature_knocked_prone_in_the_fight_stays_down_until_it_stands` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`

Outside a fight there is time to get up. A Prone creature that can stand does so when a fight ends, when it
is healed, when time passes, when its rest is over, and when the next fight starts. That also frees one that
was Prone in a campaign saved before this. No card or note says so. One that can't stand stays Prone: at 0 Hit
Points, asleep, Paralyzed, at Speed 0, or under a spell that keeps it down.

A fight always starts with everybody who can stand on their feet, also when somebody fell a moment before.
One knocked Prone after that stays down until it stands up on its turn.
