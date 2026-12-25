# The dead leave the turn order

- Part: Playing
- Why: a dead creature stood among those still to act, and was counted in how many turns were left before yours.
- Test: `a dead creature leaves Up next for the Dead group, and comes back when it lives again` in
  `tests/frontend_suite_order_categories.browser.cjs`.

In Encounter, a creature that dies leaves "Up next" at once, and "in 2" counts only the living. It is listed
greyed under "Dead (1)", below the order, and goes back to its place if it lives again. A character at 0 hit
points who isn't dead keeps their turn. A creature that dies on its own turn stays under "Acting now", greyed
and marked dead, until that turn ends.

A creature that died where the player can't see it is neither listed nor counted. In a fight with a map that
means one the map doesn't show, unless it is in the party.
