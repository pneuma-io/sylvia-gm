# You can stop with a question open

- Part: Playing
- Why: while the rules were waiting for your answer ("Choice required"), Stop Session was refused, and
  the page gave no reason.
- Test: `a_question_waits_for_the_player_who_stops_the_session` and
  `a_question_waits_when_the_reply_beside_it_is_stopped` in
  `crates/sylvia-owner/tests/question_set_aside.rs`; `a question waits while its session is stopped` in
  `tests/frontend_mechanics_choices.test.cjs`; and `tests/open_question.cjs` in the real app.

Stop Session now stops the session and keeps the question. While the session is stopped the question
stays on the page with its buttons held, and says to press Resume Session. After that you answer it or
set it aside as before, also when you closed Sylvia in between. If stopping ever fails, the page says why.
