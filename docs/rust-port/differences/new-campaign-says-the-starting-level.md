# New Campaign says the level a Plan starts at

- Part: Playing
- Why: some Plans' details said nothing of the level they start at, and the party step and the last step said
  it for none, so a player found out only when the adventure began.
- Test: "New Campaign reaches Review in five pages" in `tests/frontend_new_campaign.browser.cjs`,
  `a_plan_row_says_the_level_its_own_state_starts_at` (`sylvia-owner`) and
  `a_ruleset_may_say_where_a_plans_starting_level_is` (`sylvia-domain`).

A Plan's details read, for example, "One-shot · Starts at level 2", the party step says "This adventure starts
at level 2." and the last step "Starting level: 2". The level comes from the Plan's own starting state, where
its Ruleset says that is kept (`starting_level`, in `docs/reference/content-formats.md`), or else from the
Plan's public level. A Plan with neither shows none.

Only the player's own page is told. What a model reads of the Plans is unchanged.
