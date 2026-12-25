# Reach is counted between the squares creatures fill

- Part: Playing
- Why: reach and range were measured between the bodies the Game Master drew. A creature drawn small
  could stand in the next square and be out of reach, and two drawn as wide as their squares could strike
  across an empty one.
- Test: `crates/sylvia-app/tests/srd_lite_spaces.rs`, and `a_dagger_reaches_a_large_creature_drawn_small` and
  `a_dagger_does_not_reach_across_an_empty_square` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`

A creature fills the squares of its size (SRD 5.2.1). Creatures whose squares touch are 5 ft apart, and each
empty square between them adds 5 ft. Walls, cover and sight still go by the drawn body. An enemy whose reach
you leave now strikes while you are still beside it, half a square before the square out of its reach.
