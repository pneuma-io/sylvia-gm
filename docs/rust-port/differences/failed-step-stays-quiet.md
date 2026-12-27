# The Game Master's own failed step stays out of the story

- Part: Playing
- Why: a step the Game Master puts right by itself read as "Sylvia could not complete this action. Try
  again.", with nothing for the player to try.
- Test: `crates/sylvia-owner/tests/failed_step.rs`, and "a step that was not carried out speaks only when
  the player pressed for it, and cards stay" and "an action the player pressed and the rules could not
  carry out is named by its button, and nothing changed" in `tests/frontend_saved_sessions.test.cjs`.

An action that was not carried out and has no card of its own is drawn in the story only when the player
pressed for it. The owner says so on the story's entry (`player_action`), from the origin it saves with
every pressed action. When the rules broke while they carried it out, the line names the button
that was pressed ("Your action" when its label isn't saved) and says that nothing has changed. A refusal
keeps its words.

The code is `project` in `crates/sylvia-app/src/authority/player_projection.rs` and `storyResultMarkup` in
`src-tauri/frontend/result-cards.js`.
