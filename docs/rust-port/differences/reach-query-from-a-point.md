# A reach check can start from any point

- Part: Rulesets, packages and other content
- Why: a ruleset could ask where a move leaves a creature's reach only from the place the mover stands now, so it couldn't tell the player about a later stretch of a route before the move.
- Test: `spatial_touching_bodies` `a_reach_query_from_a_given_point_answers_as_if_the_mover_stood_there`

A `body_proximity` query takes an optional `start`, three coordinates inside the map. Without it the move
starts where the body is, as before.
