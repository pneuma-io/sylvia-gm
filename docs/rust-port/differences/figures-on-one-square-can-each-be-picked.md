# Two creatures on one square can each be picked

- Part: Playing
- Why: figures on one spot were drawn on top of each other, so only the top one could be seen or clicked. It happens
  when a creature falls onto another, stands over a fallen one, or flies above one.
- Test: `tests/frontend_map_shared_spot.test.cjs`, `tests/frontend_map_shared_spot.browser.cjs`

Figures of about one size on one spot of a coordinate map are now drawn smaller and side by side. A small creature in
a much larger one's space is drawn over it. Only the drawing moves: distances, lines and the written position still go
by the saved place.
