# Sylvia replies after you answer a question from the rules

- Part: Playing
- Why: a question from the rules ends the reply that asked it. Only a fight's opening questions were
  replied to once answered; after any other, a level-up included, nothing followed. When the player had
  asked for two companions to be levelled, the second was dropped until the player asked again. The
  message itself was also left out of every later request, because its reply had no words.
- Test: `crates/sylvia-owner/tests/question_set_aside.rs` and
  `both_companions_asked_for_in_one_message_are_levelled` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

Answering a "Choice required" card now brings the Game Master's next reply by itself. It has the player's
last message and what the answer led to, so it can go on with whatever else was asked for. Setting a
question aside stays as it was.
