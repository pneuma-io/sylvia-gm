# A click on the Combat map is the place clicked

- Part: Playing
- Why: a click jumped to the nearest line crossing of the map's 5 ft grid, up to 3.5 ft from the pointer. The
  Combat map has no squares: a creature may stand anywhere.
- Test: `tests/frontend_map_click.browser.cjs`, `tests/srd_lite_click_through.cjs`

A character now moves exactly where the player clicks or taps, and a spell is aimed there too. The feet shown are
the feet to that place. A move that reads as the last foot the character has is never refused for a rounding, and
a click at the edge of the map keeps the character whole on it. An area whose shape is a square, such as Web's, is
drawn where it will be before the cast, not as if it started at the caster.
