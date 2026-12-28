# A package says that its Ruleset builds characters by its rules

- Part: Rulesets, packages and other content
- Why: a Sylvia that doesn't know a Ruleset's `character_building` section plays the Ruleset without it and says nothing.
- Test: `a_character_building_section_without_its_engine_feature_is_found`

A package may require the engine feature `character_building.v1`. A Sylvia that doesn't know the
feature refuses to import the package and names it. The ruleset check reports a package that has a
`character_building` section and doesn't require the feature; the package still installs and plays.
