# A character who drops to 0 Hit Points falls Prone

- Part: Rulesets, packages and other content
- Why: a character healed from 0 Hit Points was on their feet at once and walked off for free.
- Test: `a_character_healed_from_0_hit_points_is_still_prone`, `a_creature_saved_at_0_hit_points_wakes_prone`,
  `the_end_of_a_fight_gets_a_prone_creature_up`, `a_character_healed_after_the_fight_stands` and
  `a_creature_that_cannot_stand_starts_the_next_fight_prone` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

A character at 0 Hit Points is Unconscious and now also Prone, and shows both. Healing in a fight ends
Unconscious only: standing up takes half the Speed. In a fight saved before this, a character already at 0
Hit Points becomes Prone when healed. Once the fight is over there is time to stand, so a Prone creature
that can stand up does, when the fight ends or when it is healed after it. No card or note says so. One that
can't stand, at 0 Hit Points or held at Speed 0, stays Prone and starts the next fight that way.
