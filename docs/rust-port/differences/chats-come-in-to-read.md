# Bring chats in, and read them

- Part: Playing
- Why: a player's chats in SillyTavern or Marinara Engine stayed behind when their characters came over.
- Test: `sylvia-app/tests/chat_file.rs`, `sylvia-app/tests/import_review.rs`,
  `sylvia-owner/tests/import_review.rs`, `tests/frontend_world_import.browser.cjs` and
  `tests/frontend_stories.browser.cjs`, and the browser session `imported-chats`.

"Bring your world into Sylvia" lists chats with everything else, and says how each begins and what
stays behind. Settings keeps the ones brought in under "Your stories", to read or delete. No model is
given a chat, and nothing about a campaign changes.

`docs/reference/character-card-import.md` has the detail.
