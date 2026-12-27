# A Ruleset names the action that takes a level

- Part: Rulesets, packages and other content
- Why: a level went through whatever tool the Game Master was told to call, with whatever inputs it took.
- Test: `ruleset::character_building` `the_level_action_is_held_to_its_shape`; `character_building_tests` `action`

`character_building.advancement` takes an optional `action`: a public tool with exactly the inputs
`character`, `character_state` and `picks`. The engine checks the picks before it runs and finishes the
character after it. A Ruleset without one works as before. A `many` choice whose `count.min` is 0 may
now be left out of the answers, where an empty list was needed.
