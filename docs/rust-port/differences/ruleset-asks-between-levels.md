# A Ruleset can offer a choice outside a level

- Part: Rulesets, packages and other content
- Why: a new version of a Ruleset could ask for something at a level, and a character already past it was never asked.
- Test: `crates/sylvia-engine/src/ruleset/character_building.rs` `choices_between_levels_are_a_flow_with_an_action_of_their_own`; `character_building_tests` `the_card_for_a_choice_outside_a_level_waits_for_an_answer`

`character_building.between_levels` is optional. It has the same `facts`, `choices`, `apply` and `action`
keys as a level's flow, and the card and the Game Master use it as they use a level's.
See `docs/reference/content-formats.md`, "A choice an older version never asked for".
