# Spells that need the ground or a lit spot work on a map drawn without either

- Part: Rulesets, packages and other content
- Why: a fight's map often has no floor piece and no lit zone, and nothing asked the Game Master for one. Wall of Fire failed with "Ray endpoint is outside map bounds" (#1400), and Misty Step and Summon Dragon were refused for want of "actual ambient lighting in a containing scene zone" (#1399).
- Test: `first_spell_clock` `a_bare_map_takes_every_spell_a_drawn_one_does`; `srd_lite_scenarios` `misty_step_reaches_a_spot_no_lit_zone_holds`, `a_spot_in_a_dark_zone_stays_dark`, `a_spot_beside_a_creature_in_the_dark_is_dark`, `a_spot_whose_light_is_not_recorded_takes_the_cast`, `summon_dragon_reaches_a_spot_no_lit_zone_holds`, `wall_of_fire_stands_on_a_map_with_no_floor_drawn`, `wall_of_stone_stands_once_the_floor_is_recorded_as_stone`, `a_fall_lands_on_a_map_with_no_floor_drawn`, `a_second_fight_on_the_same_map_keeps_its_floor`, `a_fight_that_starts_in_the_air_has_its_floor_below`, `a_042_fight_on_a_bare_map_has_its_floor_at_the_first_cast`

- **The floor.** A map drawn with no ground gets one when its fight starts: a plain floor across the
  whole map at height 0, or lower where a creature stands lower. If a creature is in the air below
  that, the floor is the bottom of the map. A map with a piece of ground of its own is left as it is
  drawn, so a pit stays a pit. A fight saved by an earlier version gets its floor before its next spell
  or fall. The player's map doesn't draw the floor.
- **Falls.** A creature that loses what holds it up on such a map now falls and takes damage. Before, the
  fall was refused and it stayed in the air.
- **What it is made of.** The floor has no material until the Game Master records one, and stone can
  now be recorded as well as dirt, sand and clay. Wall of Stone's refusal says that it needs stone
  ground, and to ask the Game Master about it.
- **The light.** Where nothing on the map says how light a spot is, it is as light as the nearest creature
  stands, first of those outside every lit zone, and bright if that isn't recorded either. A spot inside a
  dark zone is still dark. A cast at a spot that is only too dark to see is told: "That spot is in darkness.
  Choose a lit spot, or ask the Game Master to light it."
