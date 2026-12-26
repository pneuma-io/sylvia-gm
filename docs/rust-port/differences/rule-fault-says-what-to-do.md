# A rule that can't be worked out says so, and what to do next

- Part: Playing
- Why: the Game Master was told to "report a Ruleset defect", which it can't do, and the player read
  "Sylvia could not complete this action. Try again.", when trying again gives the same.
- Test: `a rule at fault has words for the player` in `tests/frontend_agent_activity.test.cjs`, and
  `an_action_that_must_be_right_is_refused_whole` in `crates/sylvia-owner/tests/failed_values.rs`.

When a rule itself is at fault, such as one that looks up a row that isn't there, the player reads "This
rule couldn't be worked out, so nothing has changed. Try it another way, or tell the Game Master what you'd
like to do instead." That is the same on the card, beside a panel and for a queued action. The Game Master is told
to correct a missing or wrong input, or to carry on another way, and not to narrate the action as done. An
action that declares `failed_values: refuse` has the same result code, `tool_execution_failed`. Like any other refusal that no input
can correct, it leaves the player's action settled, so the Game Master can go on without it.
