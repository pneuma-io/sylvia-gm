# A Ruleset can offer a choice outside a level

- Part: Rulesets, packages and other content
- Why: a new version of a Ruleset could ask for something at a level, and a character already past it was never asked.
- Test: `crates/sylvia-engine/src/ruleset/character_building.rs` `a_choice_asked_when_missing_is_a_flow_with_an_action_of_its_own`; `character_building_tests` `the_card_for_a_choice_outside_a_level_waits_for_an_answer`

`character_building.ask_when_missing` is optional. It has the same `facts`, `choices`, `apply` and `action`
keys as a level's flow, on a card like a level's. Only that card runs the action; the Game Master is not
offered it.
See `docs/reference/content-formats.md`, "A choice an older version never asked for".
