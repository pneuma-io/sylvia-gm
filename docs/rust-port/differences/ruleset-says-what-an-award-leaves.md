# A Ruleset says what an award leaves on a character

- Part: Rulesets, packages and other content
- Why: the check that builds every character at every level had to be told, outside the Ruleset, how a level is earned and in what campaign, so an author's own Ruleset couldn't be levelled by it.
- Test: `character_building_tests` `an_award_leaves_the_character_what_the_next_level_reads_and_nothing_else`; `rules_update` `an_update_that_changes_only_a_starting_states_example_goes_through`

`character_building.advancement` takes an optional `earned`, and a `state_schemas` entry an optional
`example`. A Ruleset with neither works as before. A saved campaign takes an update that adds or
changes an `example`; any other change to a state schema still stops it.
