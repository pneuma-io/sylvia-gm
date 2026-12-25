# Slow ground has a name on the map

- Part: Playing
- Why: squares that cost extra movement were only hatched. Nothing said what the hatching means, and a
  screen reader was told nothing.
- Test: `tests/frontend_map_slow_ground.test.cjs`

Each patch of such squares reads "Slow ground" on the map, and the key under Map tools says what it
costs: "Slow ground, each foot costs 2". The route's feet still come from the rules.
