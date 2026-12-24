# A Ruleset's source can say how characters are made

- Part: Rulesets, packages and other content
- Why: a Ruleset written as `ruleset-source.yaml`, the way Builder writes one, had no place to declare its characters' choices, so its players could never get the level-up card.
- Test: `ruleset_source_vectors` `character_building_reaches_the_runtime_as_written`

`character_building` at the source's top level is copied to the package as it is written.
