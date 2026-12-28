# A ruleset can look along a way that starts anywhere

- Part: Rulesets, packages and other content
- Why: a `sweep` could start only where the creature stands now, so a ruleset couldn't look along the middle of a jump before the creature had moved, and a player's button couldn't be checked at all.
- Test: `spatial_sweep_start` `a_sweep_from_a_given_point_answers_as_if_the_body_stood_there`

A `sweep` query takes an optional `start`, three coordinates. Without it the sweep starts where the body is,
as before. A start outside the map gives the same answer as a destination outside it: not clear.
