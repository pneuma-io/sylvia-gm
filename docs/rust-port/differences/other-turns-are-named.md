# While others take their turns, the panels say whose turn it is

- Part: Playing
- Why: after End turn, the panels said "Sending your last action…" through every other creature's turn, for minutes, though the action was saved long before.
- Test: `tests/frontend_owner_options.test.cjs`, "while a reply runs, the panels say whose turn is being played, not that the press is still being sent".

Once a reply is running the panels name the creature whose turn it is, or say Sylvia is responding. "Sending your last action…" shows only until the action is saved (`panelGateReason` in `src-tauri/frontend/game-panels.js`).
