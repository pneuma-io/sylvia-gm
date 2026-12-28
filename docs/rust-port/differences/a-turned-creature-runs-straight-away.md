# A turned creature runs straight away

- Part: Rulesets, packages and other content
- Why: it went from square to square, so it veered off and stopped on a rounded spot.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (the `turn_undead` plays in `plays/beside_the_book.json`).

An Undead turned by a Cleric or Paladin runs directly away from them, as far as its movement goes, and
ends where its whole circle fits, clear of walls and the map's edge. If a wall, the edge of the map or another creature is in the way, it goes
round when that gets it farther, and spends the movement it has left running straight on.

A Ruleset's own rule that makes a creature run from another can call the same shared rule.
