# The Game Master remembers a message that led to a question, or whose reply was retried

- Part: Playing
- Why: when the rules asked you something ("Choice required") before the Game Master had written a
  word, your message and the action it led to were left out of everything the Game Master read
  afterwards. It could contradict what you had said, and it was never told what came of your answer.
  The same happened to every message whose reply failed and was then finished with Retry: the message,
  what was done and the reply you read were gone from what the Game Master read next.
- Test: `the_game_master_remembers_a_message_that_led_to_a_question`,
  `the_game_master_remembers_a_message_whose_question_was_set_aside`,
  `the_game_master_remembers_a_message_whose_reply_was_retried`,
  `the_game_master_remembers_an_opening_that_led_to_a_question`,
  `a_question_after_a_failed_reply_is_not_told_as_the_game_masters_words` and
  `an_older_save_gets_back_what_its_history_lost` in
  `crates/sylvia-owner/tests/question_set_aside.rs`; `a_journal_that_lacks_an_earlier_message_starts_again`
  and `a_journal_that_lacks_an_earlier_call_starts_again` in
  `crates/sylvia-agent/tests/send_once_vectors.rs`.

The message stays in the conversation with the action, and with what became of it: your answer and its
result, that the question was set aside, or that it is still open. The next request goes on from the one
before; until now the whole history was sent again after every such question, and after every Retry. A
message and its Retry are one exchange: the actions of both tries, and the words you read in answer. An
opening that ends at a question is kept in the same way. When a Retry, or the message you send after a
failed reply, ends at a question, the Story shows the question's text as well as its card; the Game Master
is told the question with its action only, so it doesn't take that text for a question of its own.

One case is left (#1623). A reply fails, you press Retry or send another message, and that reply ends the turn
before yours. Sylvia then starts your turn by itself, and its first step asks you something: which enemy your
Faithful Hound bites, for example. The Game Master still reads that question as something it said, so it may
ask you again in the story. Your answer on the card counts as always.

A saved campaign that already lost such messages or actions gets them back at its next turn, and its
history is sent whole once (`message_restored`); the story and everything saved stay as they are.
