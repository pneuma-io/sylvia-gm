# The map draws a spell's area at the size the chosen slot gives

- Part: Playing
- Why: Fog Cloud fills 20 feet more for each slot level above 1, but the map always drew 20 feet before the cast (#1578).
- Test: `tests/frontend_cast_choice.test.cjs`, `crates/sylvia-app/tests/cast_choice.rs`

A ruleset's map entry for a spell may give `sizes`, one for each slot, beside `size`. The map draws the area, and says
its size, for the slot the player chose. An entry without `sizes` is drawn as before.
