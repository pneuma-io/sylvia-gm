# A ruleset can ask for the nearest free place on whole squares

- Part: Rulesets, packages and other content
- Why: a creature set down on a round number stood on the corner between four squares. A ruleset had no way to find
  the nearest place that fills whole squares, is free, and is on the same side of a wall.
- Test: `crates/sylvia-engine/tests/spatial_lattice.rs`

A `placement` query takes an optional `lattice`: the step between places, the space each needs, the spaces already
taken and how far to look. The answer is the nearest free place, or what keeps the body from it: the edge of the map,
a wall, another body, or the end of the floor it would stand on. It may give the height of what is placed, and geometry to leave out. A query
without a `lattice` answers as before: a ruleset that doesn't ask for one has nothing to change.
