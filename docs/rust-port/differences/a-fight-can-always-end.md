# A fight can always end, whatever its map names

- Part: Playing
- Why: when the map named a creature nobody had prepared, no turn could end and neither could the fight.
  A lamp or a door did the same when the Game Master had given it a creature's name (#1412).
- Test: `a_042_fight_with_a_wolf_nobody_prepared_ends_after_the_rules_update`,
  `a_042_fight_beside_a_lamp_ends_after_the_rules_update`,
  `a_creature_nobody_saved_is_caught_before_the_fight` and
  `a_lamp_with_a_creature_reference_is_still_a_lamp`
  (`crates/sylvia-owner/tests/srd_lite_scenarios.rs`).

A new creature on the map that names someone the campaign has never saved is refused when the fight
starts, with the name in the refusal, and not in the middle of the fight.

A fight that 0.4.2 saved with such a creature on its map can end after the rules update. The Game Master
prepares the creature and starts again.

A body marked as an object no longer keeps a link to a creature, whether it is new or saved by an older
version, so nothing asks the lamp for its Hit Points. Something whose kind is `object` no longer stops a
turn from ending either, even if nobody marked it as one.

A fight that ends no longer checks whether the creature whose turn it was stands in somebody's space, so
nobody falls Prone as the fight ends.
