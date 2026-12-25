# A reply's words stay on the page while they are saved

- Part: Play, the story
- Why: the last paragraph of a reply left the page when the reply ended and came back once the chat's
  history had it, seconds later on a slow computer.
- Test: "the words of a reply stay on the page from the moment they are written until the history has
  them" in `tests/frontend_saved_sessions.test.cjs`.

Words that are coming in are read from the running reply, and saved ones from the chat's history, which is
given them a little later. In between, the page draws the ones the owner has saved, and keeps the ones it
was showing until a saved copy is there. A reply that was stopped or cut off is drawn as it was saved.

The code is `wordsBeingSaved` in `src-tauri/frontend/session-render.js`.
