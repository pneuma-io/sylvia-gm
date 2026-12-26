# A message typed while a question is open no longer spoils its answers

- Part: Playing
- Why: when the player typed instead of answering and the Game Master's reply saved a note, every answer
  on the card was refused from then on.
- Test: `a_question_can_still_be_answered_after_typed_messages_and_notes` in
  `crates/sylvia-owner/tests/question_set_aside.rs`.

An answer is good while nothing but Campaign File notes was saved since the question, because a note never
changes the game the answer is worked out from. A campaign already held by such a question can be answered
once it is opened in this version. If the rules no longer come to the same question, the answer is refused
with a sentence that says so, and the question can be set aside.

The code is `answers_still_fit` in `crates/sylvia-store/src/mechanics_choices.rs`.
