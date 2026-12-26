# The buttons work as soon as a reply has ended

- Part: Playing
- Why: after every reply Sylvia works on the chat by itself, to shorten it ahead of need. That held the
  campaign, so every button went off again for seconds, longer as a fight went on, and a press in that
  moment was refused. A typed message stopped the work; a press didn't.
- Test: `crates/sylvia-owner/tests/press_during_tidying.rs`; played in
  `tests/srd_lite_buttons_after_reply.cjs` with a slow model that shortens the chat.

A press now stops that work, as a message does, and the buttons stay on during it. The same goes for
archiving the campaign and updating its rules. Stopped work saves nothing, so nothing of the chat is lost,
and the next request shortens the chat itself when it has to. If the work is saving its one message at that
instant, the press waits for it: 30 seconds at most, as long as any save waits for the database. After that
the press is refused as before, and the button stays on to be pressed again.

The code is `begin_yielding` in `crates/sylvia-store/src/work.rs` and `run_maintenance` in
`crates/sylvia-agent/src/session_loop/campaign/compaction.rs`. Work asked for by the player, such as
`/compact`, still turns the buttons off until it is over (`buttons-come-back.md`).
