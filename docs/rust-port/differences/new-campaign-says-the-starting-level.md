# New Campaign says the level an adventure is written for

- Part: Playing
- Why: some Plans' details said nothing of their level, and the party step and the last step said it for
  none, so a player found out only when the adventure began.
- Test: "New Campaign reaches Review in five pages" and "an adventure for a span of levels says where it starts
  and ends" in `tests/frontend_new_campaign.browser.cjs`,
  `tests/frontend_plan_levels.test.cjs`,
  `a_plan_row_says_the_levels_its_own_state_runs_between` (`sylvia-owner`) and
  `a_ruleset_may_say_where_a_plans_levels_are` (`sylvia-domain`).

The party step says, for example, "This adventure is written for level 2 characters." and the last step
"Written for: level 2". A longer adventure gives its span: "This adventure takes characters from level 1 to
level 12." and "Written for: levels 1 to 12". The words describe the adventure, not the party, who may have
levels still to choose.

The levels are the Plan's public ones, or else those in the Plan's own starting state, where its Ruleset says they
are kept (`starting_level` and `maximum_level`, in `docs/reference/content-formats.md`). A player's own saved
adventure says them the same way. A Plan with neither shows none.

Only the player's own page is told. What a model reads of the Plans is unchanged.
