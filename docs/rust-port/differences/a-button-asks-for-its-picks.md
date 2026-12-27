# A button asks for what its action needs picked

- Part: Playing
- Why: a Ruleset could say where an input's values come from and Sylvia answered for each value, but no
  panel asked the player, so a button whose action needed a pick couldn't be used.
- Test: `player_options` `a_press_takes_only_what_the_choices_offer`, `a_queued_step_is_named_with_its_picks`;
  `frontend_owner_options.test.cjs`

The pick is made beside the button, in any panel: a list with each value's words, cost or the reason it is
off, a number between two, or words of the player's own. What is offered can depend on another pick. A
single value is taken without asking, a button still missing a pick says which, and the queue and the story
name a step with its picks. A number picked reads in the Ruleset's words, "two level 1 slots", where its
`range` has a `label`. Rulesets write it with `text` and `per` beside `from` and `range`
(`docs/reference/content-formats.md`). A press with a pick the button doesn't offer,
or without one it asks for, is refused.
