# A button can say what it will use at this moment

- Part: Rulesets, packages and other content
- Why: a control had one label for every character and moment, so a button, its row in the action
  queue and its confirmation couldn't all name the weapon it would use. The map worked one out for
  itself, from what was in hand and not from what a queued switch would put there.
- Test: `a_control_is_called_what_the_ruleset_calls_it_at_this_moment`,
  `a_controls_name_is_read_from_nothing_about_another_creature`,
  `a_controls_name_is_sent_to_no_model`, `a_button_is_named_only_in_words_for_the_player` and
  "a control says the ruleset’s own name for it at this moment, as text" in
  `tests/frontend_owner_options.test.cjs`.

A tool's `player_controls` can declare `named_by`, a private rule that gives the name for the
character and the moment. The owner runs it for each control it lists, behind the queued steps,
and the button, the queued step and the confirmation all show that name, as text. A rule that
gives no name, or one no player could read, leaves the declared label. The rule reads only the
acting character's own records and choices, so a name can't tell of a creature the player
hasn't found, and no model is sent it. Rulesets without `named_by` show what they showed
before. See `docs/reference/content-formats.md`.
