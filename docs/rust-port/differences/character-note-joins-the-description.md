# Bring in a character's note as part of the description

- Part: Playing
- Why: a character's note from SillyTavern or Marinara Engine was left out, though it often says
  something about the character that the description doesn't.
- Test: `sylvia-app/tests/character_card_sources.rs`
  (`the_characters_note_is_read_and_changed_before_it_is_saved`), `sylvia-agent/tests/kept_settings.rs`
  (`the_characters_note_is_only_ever_description`) and
  `tests/frontend_character_card_import.browser.cjs`.

The import preview shows the note on its own, and the player can change it or clear it. On saving,
what they left is added to the end of the description. It is never an instruction: its depth and
role stay unused, and so do the character's system prompt and post-history instructions.
