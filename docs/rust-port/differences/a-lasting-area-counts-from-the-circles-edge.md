# A lasting area catches a creature when its circle touches

- Part: Rulesets, packages and other content
- Why: Insect Plague, Sleet Storm, Stinking Cloud, Web, Wall of Fire and Zone of Truth went by the drawn body, and Aura of Life by the space between two of them, so a creature could stand with most of its circle in the fire and feel nothing.
- Test: `srd_lite_scenarios` `walking_into_a_lasting_area_counts_from_the_circles_edge`, `standing_in_a_lasting_area_counts_from_the_circles_edge`, `aura_of_life_reaches_an_ally_whose_circle_is_near`, `a_walk_split_close_to_an_areas_edge_is_paid_for_once`, `a_lasting_area_over_a_crowd_catches_those_it_touches`, `a_042_fight_in_a_lasting_area_hits_nobody_twice`

A creature is in a lasting area while any part of its circle is, and enters it the moment the circle touches. How
often an area can hurt a creature is as before. The heat beside a Wall of Fire reaches ten feet from its face to the
circle, and Aura of Life thirty feet from the caster's circle to another's. A fight that was open keeps its areas:
someone whose circle already touched one is in it, and isn't caught again for it. A walk
that meets an area's edge less than half a foot from its start or its end is walked and paid for once; it was refused.
