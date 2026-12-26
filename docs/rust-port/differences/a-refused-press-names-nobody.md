# A press refused for a missing creature names nobody to the player

- Part: Playing
- Why: a rule that needs a creature the campaign holds nothing about answers in words meant for the Game
  Master, with the creature's id. The player's own press showed those words too, so ending a turn could name
  somebody hidden on the map.
- Test: `a_press_refused_for_a_hidden_creature_doesnt_give_it_away` and
  `a_press_refused_for_a_missing_creature_is_put_right_by_the_game_master` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`, `a_direct_press_doesnt_name_who_is_missing` in
  `crates/sylvia-commands/src/actions.rs`, and "a press refused for something missing tells the player what
  to do, and shows no more" in `tests/frontend_saved_sessions.test.cjs`.

The player reads "Sylvia is missing something this action needs. Tell the Game Master what you want to do, or
choose another action. This step was not saved." It is chosen where the refusal is made, not by reading its
words.

The Game Master's next request now carries the refused press with the full sentence, so they can add who is
missing. Before, a press that saved nothing never reached them. The words are kept on the saved queue as
`gm_error`, which is taken off everything the page reads.
