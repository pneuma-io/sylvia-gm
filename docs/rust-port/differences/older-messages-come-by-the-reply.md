# "Load older messages" brings about ten replies at a time

- Part: Playing
- Why: a press read 50 saved messages, and one reply can save about that many (tool calls, rolls and
  bookkeeping the player never sees), so each press brought back about one reply.
- Test: "one press on Load older messages brings back several replies, however much each one saved" in
  `tests/frontend_saved_sessions.test.cjs`.

A press, or scrolling to the top, now goes back at least ten of the player's turns, or to the start of the
story. The reader stays at the line they were on, as before.
