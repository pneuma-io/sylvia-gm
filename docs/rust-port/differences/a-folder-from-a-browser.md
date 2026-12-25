# Choose a whole folder in the browser version

- Part: Playing
- Why: "Bring your world into Sylvia" took a folder on the desktop only.
- Test: `sylvia-app/tests/import_review.rs` (a folder gives the same list from the disk and from a
  browser), `sylvia-owner/tests/import_review.rs`, `tests/frontend_webui_bridge.test.cjs` and the
  browser session `imported-lorebooks`.

The browser sends the names in the folder first. Sylvia answers with the files it wants to read, and
only those are sent, some at a time. `secrets.json`, `settings.json` and every file that isn't JSON,
PNG or ZIP stay in the browser.
