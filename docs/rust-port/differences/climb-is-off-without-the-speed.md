# Climb is off when your character has no Climb Speed

- Part: Playing
- Why: the Combat map offered Climb to everyone. Only after a spot was chosen did its button go off, with a
  sentence written for the Game Master.
- Test: "Climb is off before a point is chosen when the acting creature has no Climb Speed" in
  `tests/frontend_spell_controls.test.cjs`, and Neri's fight in `tests/srd_lite_panel_cast.cjs`.

Climb now looks off from the start and says "No Climb Speed.", as Fly does without a Fly Speed. It stays off
when a move is already queued. A character with a Climb Speed, or under Spider Climb, can choose it as before.

The rules for climbing haven't changed. The code is `mapActionMeansReason` in `src-tauri/frontend/game-panels.js`.
