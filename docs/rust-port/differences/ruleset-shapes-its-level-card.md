# A Ruleset can say where a card starts, what it recommends, and what stands at an option's edge

- Part: Rulesets, packages and other content
- Why: the level-up card is drawn from the Ruleset's declared choices, which had no place for the answer the card starts with, the options worth recommending, a short figure beside an option, or which award the card follows in the story.
- Test: `character_building_tests` `card`; `ruleset::character_building` `the_card_keys_are_read`; `character_building_tests` `recommend`

A choice takes an optional `default` and an optional `recommended` list of option ids, best first, which only a
companion's card uses, with an optional `last_resort` list for when none of those is left. Its options take an optional `aside`, and
`character_building.advancement` takes an optional `awarded_by`, the list of tools that announce a level.
A Ruleset without them works as before.
