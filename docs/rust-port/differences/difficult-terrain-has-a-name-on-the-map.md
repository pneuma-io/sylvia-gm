# Difficult terrain has a name on the map

- Part: Playing
- Why: squares that cost extra movement were only hatched. Nothing said what the hatching means, and a
  screen reader was told nothing. An area such as Web didn't say that it slows a move.
- Test: `tests/frontend_map_difficult_terrain.test.cjs`, and `a_displayed_area_says_that_it_is_difficult_terrain`
  in `crates/sylvia-app/tests/tactical_surface_vectors.rs`

Each patch of such squares reads "Difficult terrain" on the map, and the key under Map tools says what it
costs: "Difficult terrain, each foot costs 2". An area the player sees says there that it is difficult
terrain. The route's feet still come from the rules.
