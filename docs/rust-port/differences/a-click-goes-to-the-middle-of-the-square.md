# A click on the Combat map goes to the middle of the square

- Part: Playing
- Why: a click was rounded to the nearest corner of its square, so a character who moved stood between
  four squares, a few feet from the place clicked, with other feet than the squares show.
- Test: `tests/srd_lite_click_through.cjs`, `tests/frontend_map_click.browser.cjs`

A click anywhere in a square now chooses its middle, for a move and for the direction of a spell. A
creature two squares wide stands on a corner, where it fills whole squares. An area placed on the map
goes by the same rule: one an even number of squares across, such as Fireball or Web, is centred on a
corner, and Cloud of Daggers on the middle of a square. A square area is now drawn where it will be, not
as if it started at the caster. A character an earlier version left on a corner comes back to the middle of a
square with the next move. The coordinate fields under Map tools take any point, as before.
