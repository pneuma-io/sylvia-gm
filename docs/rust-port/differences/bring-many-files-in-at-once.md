# Bring many characters, personas and lorebooks in at once

- Part: Playing
- Why: files came in one at a time, through Settings only.
- Test: `sylvia-app/tests/import_review.rs`, `sylvia-owner/tests/import_review.rs`,
  `tests/frontend_world_import.browser.cjs` and the browser session `imported-characters`.

"Bring your world into Sylvia", on Home and in Settings, takes several files or a whole folder and
shows one list of what it found. The player opens a row to read it, ticks what to bring in, and can
stop at any time. What was reviewed is exactly what is saved, even if the file changes meanwhile.
In the browser version, a file whose name can't be used is listed with the reason and the others are
read. Files of keys are never opened, and nothing is kept of a review that is closed.

Character chat has a button to it. Without a character it named a place in Settings and a kind of card
that a player had no reason to know; now it says where one can come from, and what comes in is in its
list when the player is back.

`docs/reference/character-card-import.md` has the detail.
