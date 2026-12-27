# A press on a lit button counts even if the panels redraw under it

- Part: Playing
- Why: the panels are drawn again several times just after a reply. A mouse press that began on a button before a redraw and ended after it did nothing, with no message, and the button stayed lit.
- Test: `tests/frontend_shell_layout.browser.cjs`, "a press on a button that is drawn again before the release still counts once, or says why not".

The same button drawn again now takes the press. If it went off in between, or the press is refused, the reason shows under the panels (`keepPressAcrossRedraw` in `src-tauri/frontend/game-panels.js`).
