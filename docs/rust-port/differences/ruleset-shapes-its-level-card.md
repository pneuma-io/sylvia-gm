# A Ruleset can say where a card starts, and what stands at an option's edge

- Part: Rulesets, packages and other content
- Why: the level-up card is drawn from the Ruleset's declared choices, which had no place for the answer the card starts with, a short figure beside an option, or which award the card follows in the story.
- Test: `character_building_tests` `card`; `ruleset::character_building` `the_card_keys_are_read`

A choice takes an optional `default` and its options an optional `aside`, and
`character_building.advancement` takes an optional `awarded_by`, the list of tools that announce a level.
A Ruleset without them works as before.
