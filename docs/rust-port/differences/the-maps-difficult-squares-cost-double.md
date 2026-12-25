# A move over the map's Difficult Terrain squares costs double

- Part: Playing
- Why: a fight's map can say that a square costs more to enter. The map hatched such squares, but a move over
  them cost no more than open ground. Only terrain laid down as an area,
  such as a spell's, was counted.
- Test: `a_move_over_the_maps_difficult_squares_costs_double` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

Every foot a creature walks or swims inside such a square costs one extra foot, and terrain of both kinds
in the same place counts once. The map shows the cost before the player commits, and a move that is too
dear is refused because the creature does not have enough movement remaining. Flying and jumping creatures
pay nothing extra for the ground below. A square on one floor does not count on another.
