# A move can be previewed when something on the map has run out

- Part: Rulesets, packages and other content
- Why: before the map offers a move, the ruleset checks the route on a copy of the campaign. When that check
  met a spell or another effect whose time was up, and ending it meant counting something or changing the map,
  the move was refused.
- Test: `a_preview_past_something_overdue_is_what_the_press_does` in
  `crates/sylvia-app/tests/look_before_an_action.rs`, `neri_walks_when_a_spell_has_run_out` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs` and `crates/sylvia-engine/tests/preflight_conditions.rs`.

The check may now count (`increment`, `decrement`) and change the map (`spatial_mutation`) on its copy. It
still never rolls dice, asks a question or deals damage, and nothing it does is saved. The preview shows the
way and the price the move then has, on the map as the player sees it.
