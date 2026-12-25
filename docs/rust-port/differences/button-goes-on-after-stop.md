# Your buttons go on after a stopped reply

- Part: Playing
- Why: after Stop, Stop here or a failed reply, an action you pressed was saved but the Game Master
  was never asked about it. After End turn, nobody played the enemies' turns.
- Test: `the Game Master answers … after …` in `tests/frontend_saved_sessions.test.cjs`;
  `a_button_pressed_after_a_failed_response_is_answered` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`; `a_pressed_button_ends_the_stopped_turn` in
  `crates/sylvia-app/tests/narration_redirect_choice.rs`.

An action, a queue of actions and End turn now leave the unfinished reply behind, as a message does.
The Game Master answers the action you pressed, tells what the unfinished reply had saved but not
told, and goes on. You are asked nothing first, since the action is already saved.
