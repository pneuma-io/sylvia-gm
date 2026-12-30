# A button that asks for less than its rules need says so in plain words

- Part: Playing
- Why: a campaign can use a Ruleset older than Sylvia, whose buttons don't ask for everything its rules need.
  The player then read the rule's internal names, such as "Missing required parameter 'target_willing'".
- Test: `a_spell_an_older_ruleset_cannot_cast_from_the_map_says_what_to_do` in
  `crates/sylvia-owner/tests/srd_lite_scenarios/offered_spells.rs`.

The player reads: "This button can't ask for everything this campaign's rules need. Nothing was used. Tell the
Game Master in the chat what you want to do." The Game Master still reads which input is missing.
