# A reach check can measure between the circles two creatures control

- Part: Rulesets, packages and other content
- Why: a ruleset could only measure from the bodies as drawn, which are often much narrower than the space a creature controls, so a sword's reach depended on the drawing.
- Test: `spatial_touching_bodies` `a_reach_query_measures_between_the_circles_two_creatures_control`

A `body_proximity` query takes an optional `moving_radius` and `fixed_radius` in map units. The distance then
runs from circle to circle, with any height gap as part of the straight line. Without them it is measured from the
drawn bodies, as before.
