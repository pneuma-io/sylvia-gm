# A character who drops to 0 Hit Points falls Prone

- Part: Rulesets, packages and other content
- Why: a character healed from 0 Hit Points was on their feet at once and walked off for free.
- Test: `a_character_healed_from_0_hit_points_is_still_prone` and `a_creature_saved_at_0_hit_points_wakes_prone`
  in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`, and
  `a_raging_character_dropped_to_0_hit_points_falls_prone` and
  `a_spell_or_a_fall_drops_a_raging_character_prone` there for a character in a Rage

A character at 0 Hit Points is Unconscious and now also Prone, and shows both. Healing in a fight ends
Unconscious only: standing up takes half the Speed. In a fight saved before this, a character already at 0
Hit Points becomes Prone when healed.

A hit that takes a raging character's last Hit Points is carried out, and ends the Rage. A fall, or a spell such as
Magic Missile, that does so ends it too: before, the Rage went on.
