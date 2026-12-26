# A character under a lasting spell can move on the map

- Part: Playing
- Why: every move was refused on the Combat map while Shillelagh, Beacon of Hope, Fire Shield,
  Foresight or Freedom of Movement lasted (#1435).
- Test: `neri_walks_under_shillelagh` and the four beside it in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`, `crates/sylvia-app/tests/look_before_an_action.rs` and
  `crates/sylvia-engine/tests/preflight_conditions.rs`.

Before the map offers a move, the ruleset checks the route on a copy of the campaign. That check can now
put a creature's conditions on and take them off, on the copy. It still can't roll dice, tick a clock, move
anyone or ask the player to choose, and nothing it does is saved: looking at a route never shortens a spell.
