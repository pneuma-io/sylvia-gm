# The queued steps stay in view when the panel is wide

- Part: Playing
- Why: in a wide Queued actions panel the lit Execute button took the whole row, so no queued step could be read, moved or removed.
- Test: `tests/frontend_shell_layout.browser.cjs`, "every queued step can be read and changed beside Execute, however wide the panel is".

Execute, Review remaining actions and Clear queue now take only their own width beside the steps, and what the queue is waiting for reads across the top (`src-tauri/frontend/app.css`).
