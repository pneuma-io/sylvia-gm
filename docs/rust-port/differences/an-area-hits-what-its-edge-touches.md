# Fireball, Burning Hands and the other areas hit a creature when they touch its circle

- Part: Rulesets, packages and other content
- Why: The Combat map draws each creature as a circle by its size, but an area looked for the body as drawn, which is narrower. A Fireball could reach well into a creature's circle and leave it unhurt.
- Test: `srd_lite_scenarios` `an_area_catches_a_creature_whose_circle_it_touches`, `mass_cure_wounds_reaches_a_creature_whose_circle_it_touches`, `an_area_is_placed_within_its_range_in_a_straight_line`, `a_fireball_into_a_crowd_hits_those_it_touches`, `a_hidden_creature_at_an_areas_edge_is_not_given_away`

Every area that acts at once asks one rule which creatures it touches: spheres, cylinders, cubes, cones and
lines, a monster's as well as yours. Touching is enough. Doors, chests and other things count as they are
drawn, and so do cover and walls.

The range to the point you put an area on is a straight line from the edge of the caster's circle, no longer
a count of 5 ft squares.
