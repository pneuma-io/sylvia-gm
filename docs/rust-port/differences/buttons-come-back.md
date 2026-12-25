# The panel buttons come back by themselves after a reply

- Part: Playing
- Why: after a reply Sylvia can work on the chat by itself for a while, with every panel button off. The
  page looked once more, 750 ms later, and never again, so on a long campaign the action and rest buttons
  stayed off until the player left the campaign and opened it again.
- Test: "buttons the owner still holds for ten seconds after a reply come back by themselves", the same for a
  minute, "work that begins just after the panels were read cannot leave a button off for good", "buttons that
  are off for a reason that lasts are not asked about without end", "checks refused by work that is over
  already are asked again though the panels look the same" and "the wait for the buttons asks nothing
  during a reply, goes on after it and ends with the chat" in `tests/frontend_spell_controls.test.cjs`; played
  in `tests/srd_lite_buttons_after_reply.cjs` with a slow model that shortens the chat.

After the panels are drawn or their buttons checked, the page asks the owner for its count of changes, as it
does during a reply, and reads the panels again when the count moved since they were read. It goes on every
half second for as long as the owner says it holds the campaign (`busy` in `display_changes`), with no limit on
how long, and stops when the owner is free, or when the campaign is closed or another is opened. Buttons that
are off for a reason that lasts, such as another creature's turn, are not asked about. Only the owner turns a
button on. The question reads nothing of the campaign. When the panels turn out the same as before, only the
checks that were refused are asked again, also in panel windows, since the work may have refused them and be
over already.

The code is `followButtons` in `src-tauri/frontend/game-panels.js` and `handle_display_changes` in
`crates/sylvia-owner/src/commands/sessions/reads.rs`.
