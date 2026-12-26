# A creature drawn round moves and is targeted like any other

- Part: Rulesets, packages and other content
- Why: a map may give a creature a round body, and many of SRD Lite's rules only know square ones. On a
  map with water such a creature couldn't move at all, and a round creature anywhere on the map could
  stop a teleport or a spell.
- Test: `a_round_creature_fights_as_a_square_of_the_same_width` and
  `a_042_fight_with_round_creatures_goes_on` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

In a fight, a creature drawn round is now treated as a square of the same width: a body 4 feet across
becomes 4 by 4 feet. Only where that square would reach into a wall or a neighbour, it is the largest
square inside the creature's circle instead, so nobody overlaps and nobody is stuck. This happens when a
fight starts, and at the next turn of a fight saved before the update. Nobody is moved.

The map looks the same: a creature's circle there is the space it controls, which hasn't changed. A cube,
cone or line cast on a diagonal by a caster who was drawn round starts slightly further out: at most two
fifths of the body's radius, which is 10 inches for a body 4 feet across.

Round objects stay round. The rule is `square_srd_round_creatures`.
