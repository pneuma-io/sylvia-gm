# The Game Master is told which of its words the player has read

- Part: Playing
- Why: on an enemy's turn the story told the same sentences twice, with a few more words the second time,
  because the Game Master was never told that the first telling had been shown.
- Test: `crates/sylvia-owner/tests/told_what_was_shown.rs`

The result of every narrated call says whether its words were shown to the player, once it is known whether
all of the reply's calls were carried out. Words beside a refused call are said to be not shown.

What the Game Master sends with calls that were all carried out is shown as it was sent, also when it tells
an earlier passage again: two events can be told in the same words, and nothing in the words says which it is.

Only play with a live Game Master shows whether being told stops it from telling a passage twice. The tests
show what it is told and what the story shows, not what a model then writes.

The result of an action the player pressed, and the request that picks up an interrupted reply, also say to
address the player as "you", as the standing instructions do.

The code is `tell_what_was_shown` in `crates/sylvia-agent/src/provider_turn/tool_batch.rs`.
