# A reply you have read to its end is finished

- Part: Playing
- Why: two kinds of reply told to their end were called failures. After Stop, a reply that ended with
  its closing scene shown stopped at "Retry resolution does not name retry chronology". And when you had
  written out of character, the Game Master was refused for leaving the answer out and refused again for
  adding it, until "the Game Master is struggling" with your turn waiting.
- Test: `a_reply_after_a_failed_response_may_end_with_its_closing_scene_shown`,
  `a_question_out_of_character_is_answered_after_the_shown_scene`,
  `an_ooc_answer_may_follow_the_shown_closing_scene` and
  `a_told_reply_ends_when_its_records_are_refused` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`;
  `crates/sylvia-app/tests/narration_redirect_choice.rs`.

What you write out of character gets its answer even when the closing scene is already on the page: the
Game Master is asked for it, and it appears after the scene. If the Game Master can't get its records
of a reply you have read accepted in three tries, the reply still ends and the turn is yours. When
something it told wasn't saved, a note under the story says what, for example: "This reply is finished,
but the game couldn't save all of it. Not saved yet: changes to the characters. The Game Master will be
asked to put this right in its next reply, and you can go on playing." The note goes away once a later
reply has saved it.
