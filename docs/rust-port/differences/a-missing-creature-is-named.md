# The Game Master is told which creature is missing, and what to do

- Part: Playing
- Why: when one rule called another and the second looked up a creature nobody had saved, the Game Master
  read "Parameter validation failed: Entity 'wolf-2' not found for parameter 'subject'" (#1412). That says
  nothing about what to do.
- Test: `a_call_passes_on_who_is_missing` in `crates/sylvia-engine/tests/refusals_name_the_missing.rs`, and
  `the_game_master_is_told_who_is_missing_from_the_map` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

A rule already said "This campaign has no saved game statistics for 'wolf-2'. … Choose one that is listed
there, add the missing one first if a tool for that is offered, or narrate the outcome without this action."
when the action itself named the creature. It now says so too when a rule inside the action looked the
creature up. The ids travel up with the refusal; a rule's own refusal is as before.
