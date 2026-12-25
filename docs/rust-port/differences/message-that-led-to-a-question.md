# The Game Master remembers a message that led to a question from the rules

- Part: Playing
- Why: when the rules asked you something ("Choice required") before the Game Master had written a
  word, your message and the action it led to were left out of everything the Game Master read
  afterwards. It could contradict what you had said, and it was never told what came of your answer.
- Test: `the_game_master_remembers_a_message_that_led_to_a_question` and
  `the_game_master_remembers_a_message_whose_question_was_set_aside` in
  `crates/sylvia-owner/tests/question_set_aside.rs`; `a_journal_that_lacks_an_earlier_message_starts_again`
  in `crates/sylvia-agent/tests/send_once_vectors.rs`.

The message stays in the conversation with the action, and with what became of it: your answer and its
result, that the question was set aside, or that it is still open. The next request goes on from the one
before; until now the whole history was sent again after every such question. A saved campaign that
already lost such messages gets them back at its next turn, and its history is sent whole once
(`message_restored`); the story and everything saved stay as they are.
