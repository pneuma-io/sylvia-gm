# Distances in a fight run from the edge of one creature's circle to the edge of the other's

- Part: Rulesets, packages and other content
- Why: The Combat map draws each creature as a circle by its size and you stand anywhere on it, but a distance was counted in whole 5 ft squares from the bodies as drawn, which are narrower. A Large wolf against you could be "10 ft away", out of a sword's reach.
- Test: `srd_lite_scenarios` `a_large_creature_drawn_small_is_in_reach_when_the_circles_touch`, `a_reach_of_five_feet_is_the_gap_between_the_circles`, `the_last_foot_of_a_move_is_not_refused_where_a_foot_costs_two`, `a_commanded_creature_that_walks_three_feet_has_approached`, `a_frightened_creature_that_flees_three_feet_to_a_wall_has_retreated`, `a_042_fight_with_an_attack_open_takes_the_rules_update`

One number now stands for the distance between two creatures: 0 when their circles touch, the same in
every direction, with a height gap as part of the line, to a tenth of a foot. "Within 5 feet" is a gap
of 5 ft or less. Attacks, spell ranges, touch, auras and the monsters' areas around themselves use it,
and a refusal gives it: "Target 5.1 ft away".

A door, a chest or a hand in the air counts as it is drawn.

A move that costs up to half a foot more than the feet left is no longer refused, so a rounding on the
way can't stop it. It uses what is left.

A fight saved before the update goes on where it stands. More creatures can be in reach of each other
than a moment before, on both sides.
