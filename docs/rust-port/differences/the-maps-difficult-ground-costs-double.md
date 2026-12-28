# A move over the map's own Difficult Terrain costs what the map says

- Part: Playing
- Why: a fight's map can say that a patch of its ground costs more to cross. The map hatched such ground, but a
  move over it cost no more than open ground. Only terrain laid down as an area, such as a spell's, was counted.
- Test: `a_move_over_the_maps_difficult_ground_costs_double` and the tests beside it in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

Each foot a creature moves over such ground costs the number the map gives it: 2 is Difficult Terrain, and a map
can say more. The feet are counted along the line the creature's centre takes. Ground that is difficult for two
reasons is paid once, at the dearer price. Crawling, climbing and swimming add their own extra foot, as before.
Flying and jumping creatures pay nothing extra for the ground below, and neither does one that is pushed, pulled
or falling. A jump that ends on such ground asks for the Acrobatics check, as landing in a spell's does
(`a_jump_into_mud_may_end_prone`). Ground on one floor does not count on another. The map shows the cost before
the player commits, and it is what is taken.

An area of Difficult Terrain the scene gives no name to show was left out of the player's map, so the map
showed too low a cost and let the player queue a move that was then refused. The map now shows it as
"Difficult ground" and counts it (`a_difficult_area_nobody_named_is_shown_and_priced_before_the_move`).

An area of Difficult Terrain that doesn't say which plane it lies on now lies on the material plane, as a
creature or a wall without one does. Before, it cost nothing extra
(`a_difficult_area_with_no_plane_recorded_costs_double`).

A move that is too dear is refused as before, and the refusal now ends "Choose a nearer spot."
