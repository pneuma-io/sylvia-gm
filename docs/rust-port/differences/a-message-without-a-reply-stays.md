# The Game Master keeps a message whose reply had no words

- Part: Playing
- Why: when a reply ended without words and the player typed on, the Game Master's next request left out the
  player's earlier message and the calls made for it. That happened after a question from the rules, a failed
  connection and three mistakes in a row. After a Retry that worked it left out the message and the Retry's
  words. The history also started over, so all of it was paid for again.
- Test: `question_set_aside` `a_message_without_a_reply_stays_when_the_player_types_on`

The message and its calls stay in every request after it, whether the player types next or presses a button. The
one exception is a reply the player stopped: that message is taken back, as before. The code is `Replies` in
`crates/sylvia-agent/src/provider_session/messages.rs`.
