# A creature takes the short way past someone who is down

- Part: Playing
- Why: a route could not turn at a place inside a creature that can be walked through but not stopped
  on, such as one at 0 Hit Points, and nothing else was tried there. A creature went the long way
  round, was told it had too little movement, or its move failed.
- Test: `a_wolf_takes_the_short_way_round_a_fallen_bard` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`, and `a_passable_creature_is_walked_round_like_any_other`
  in `crates/sylvia-engine/tests/spatial_routes.rs`.

A turning place that lies inside such a creature now moves straight out until it is clear. A route is
never longer than before. A place where the mover can't stand is now "no way" at once, without a
search; the answer is the same as before. The code is `resolve_circle_route` in
`crates/sylvia-engine/src/spatial/engine.rs`.
