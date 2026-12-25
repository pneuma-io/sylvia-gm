# Stop in the browser waits for the save, and nothing is left running

- Part: Playing
- Why: Stop in the browser version ended Sylvia's own process part-way through a save that took longer than fifteen seconds. After a close that went wrong, the page kept answering every further Stop with the same error, and the program stayed running with nothing behind it.
- Test: `crates/sylvia-owner/tests/webui_stop.rs`, and "Stop says how the close went, says so while Sylvia is still saving, and keeps the drafts" in `tests/frontend_webui_navigation.browser.cjs`.

Pressing Stop now says "Sylvia is closing…" at once, and the button takes no second press. When the
save takes longer than a few seconds, the page says "Sylvia is still saving. It closes by itself when
that is done." and asks again until it is; no length of save is ended. When Sylvia has closed, the page
says so, and says what went wrong if it did not close cleanly. The program ends in both cases, also when
the page has been closed in the meantime. If Sylvia refuses to close, the page shows why and the button
can be pressed again.

Ctrl+C in the terminal waits for the save in the same way. A second Ctrl+C ends it without waiting.
