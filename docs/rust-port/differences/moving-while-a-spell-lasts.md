# A character under a lasting spell can move on the map

- Part: Playing
- Why: every move was refused on the Combat map while Shillelagh, Freedom of Movement or Beacon of
  Hope lasted (#1435).
- Test: `a_caster_under_shillelagh_walks_on_the_map` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`, and `a_look_refreshes_conditions_on_its_copy` in
  `crates/sylvia-engine/tests/preflight_conditions.rs`.

Before the map offers a move, the ruleset checks the route on a copy of the campaign. That check can now
put a creature's conditions on and take them off, on the copy. It still can't roll dice, move anyone or ask
the player to choose, and nothing it does is saved.
