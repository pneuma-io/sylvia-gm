# A ruleset can ask for the farthest place a creature can run to

- Part: Rulesets, packages and other content
- Why: a grid `path` query always needed a goal, so a ruleset could not work out where a frightened creature runs. Someone had to name the place.
- Test: `crates/sylvia-engine/tests/spatial_path_away.rs`.

A `path` query takes `away_from: [x, y]` and `max_cost` (movement in cells) in place of `goal`. Its
path leads to the farthest cell from that point that so much movement reaches, or stays where it is
when nowhere in reach is farther. A query with a `goal` answers as before.
A package that asks this way says it needs `spatial_path_away.v1`.
