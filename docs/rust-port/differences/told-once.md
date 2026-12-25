# Each part of a reply is told to the player once

- Part: Playing
- Why: on an enemy's turn the story told the same sentences twice, with a few more words the second time,
  because the Game Master was never told that the first telling had been shown.
- Test: `crates/sylvia-owner/tests/told_once.rs`, and the tests in
  `crates/sylvia-agent/src/provider_turn/told_again.rs`.

The result of every narrated call says whether its words were shown to the player, once it is known whether
all of the reply's calls were carried out. Words beside a refused call are said to be not shown.

A passage that still tells the whole of the passage shown just before it again, word for word, is shown from
where it goes on. That looks inside one reply only, and needs at least two whole sentences: a passage that
only begins alike is shown as it was written, and so is a line said again.

The result of an action the player pressed, and the request that picks up an interrupted reply, also say to
address the player as "you", as the standing instructions do.

The code is `tell_what_was_shown` in `crates/sylvia-agent/src/provider_turn/tool_batch.rs` and
`not_told_yet` in `told_again.rs` beside it.
