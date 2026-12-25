# New Campaign says the level an adventure is written for

- Part: Playing
- Why: some Plans' details said nothing of their level, and the party step and the last step said it for
  none, so a player found out only when the adventure began.
- Test: "New Campaign reaches Review in five pages" and "an adventure for a span of levels says where it starts
  and ends" in `tests/frontend_new_campaign.browser.cjs`,
  `a_plan_row_says_the_level_its_own_state_starts_at` (`sylvia-owner`) and
  `a_ruleset_may_say_where_a_plans_starting_level_is` (`sylvia-domain`).

The party step says, for example, "This adventure is written for level 2 characters." and the last step
"Written for: level 2". A longer adventure gives its span: "This adventure takes characters from level 1 to
level 12." and "Written for: levels 1 to 12". The words describe the adventure, not the party, who may have
levels still to choose.

The level is the Plan's public one, or else the one in the Plan's own starting state, where its Ruleset says that
is kept (`starting_level`, in `docs/reference/content-formats.md`). A Plan with neither shows none.

Only the player's own page is told. What a model reads of the Plans is unchanged.
