# A Game Master's reply loads the campaign's chat once

- Part: Playing
- Why: a reply loaded every saved message of the chat five times (six after a press, and again for
  each Campaign File save), though only its first request is built from them, so the wait grew all
  through a campaign.
- Test: `a_reply_never_loads_the_whole_history_and_loads_its_chat_once` in
  `crates/sylvia-owner/tests/reply_reads.rs`, and `a_chat_read_before_goes_on_to_the_whole_chat` in
  `crates/sylvia-app/tests/targeted_session_reads.rs`.

The chat is loaded when the reply takes the campaign's work. Saved messages are only ever added, so
the first request reads just what was saved since, and so does the shortening between turns, which is
handed the reply's chat. The steps that need only the session, or only whether a message exists, ask
for that. What a reply is sent, does, saves and shows is unchanged.

A Retry still loads the chat twice, a failed reply once more as it ends, and words typed after a Stop once
more, to find the Stop they go on from.
