# A creature that is down shows it on the map

- Part: Playing
- Why: a companion, or the player's own character, at 0 Hit Points looked exactly like a standing one on the
  Combat map. Only the Party and Encounter panels said who needed help. An unconscious enemy looked awake.
- Test: `tests/frontend_map_down.test.cjs` and `tests/frontend_map_down.browser.cjs`

The figure of a creature at 0 Hit Points, or an unconscious one, lies on its side, has no facing mark and
carries a small lying figure. It keeps its side's colour and its name. A dead one still goes grey with its name
struck through. The figure's label says "down at 0 HP", "unconscious" or "asleep". The map says nothing of a
creature it doesn't show, or of one whose rules give no hit points and no such condition.
