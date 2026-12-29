# A pressed button costs the model no more than the Game Master's own call

- Part: Playing
- Why: what a button did was sent to the model with the rules' working data in it: about 28,000 tokens for one
  spell and 11,500 for one End turn, where the Game Master's own calls came to a few hundred. A fight played
  with the buttons filled the model's room much sooner than the same fight typed.
- Test: `one_copy_of_a_result` `an_action_is_told_to_the_game_master_in_one_form`

The Game Master is given an action's outcome, its result card and its lines, in the same form for its own call,
a button, a queue of buttons, a Retry after the action was saved, and a message sent in place of an unfinished
reply. The working data (`context`), what only the page draws and the map's evidence stay in the saved action,
where the page, the log and Full Audit read them as before. The code is `model_copy_of_result` in
`crates/sylvia-agent/src/provider_session/narration_facts.rs`.

A queue the Game Master runs itself, with its own tools, is told as before, working data included.
