# Names on the combat map stay clear of other creatures' tokens

- Part: Playing
- Why: a name kept clear of other names only, so between creatures on neighbouring squares it was
  drawn across a token or cut off behind one, and could not be read.
- Test: `tests/frontend_map_names.browser.cjs`.

A name goes under its token, over it, or beside it, whichever is clear first; failing those it is
shortened to the room there is. A creature shut in on every side shows its name when it is pointed
at, focused or chosen as the target. The code is `tacticalNameSlots` in
`src-tauri/frontend/tactical-map.js`.
