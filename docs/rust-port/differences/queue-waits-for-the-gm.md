# The queue says it is waiting for the GM

- Part: Playing
- Why: while the GM settled an enemy's Reaction to a queued move, the sign at the top read "needs review" in the warning colour, though the player had nothing to do, and the reason was folded shut.
- Test: `tests/frontend_shell_layout.browser.cjs`, "queue badge truth and reveal, initial framing, map overview and preview-only language".

The sign now reads "2 queued · waiting for the GM", and "needs review" only once the player has something to press. The sentence with the reason is open in Queued actions (`src-tauri/frontend/shell.js`, `action-queue.js`).
