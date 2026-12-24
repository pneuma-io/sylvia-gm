# Delete a saved character

- Part: Settings and providers
- Why: a saved or imported character couldn't be removed.
- Test: `crates/sylvia-app/tests/character_deletion.rs`; `crates/sylvia-owner/tests/imported_portraits.rs`;
  `tests/imported_characters.cjs`.

Settings lists "Your characters", each with a Delete button. `delete_reusable_library_entry` takes the kind
`character_profile`. The file a character came from goes with it, unless another saved character came from
the same file, or a campaign or a Character File shows the character's picture, which is read from that
file. It then goes with the last of those (`character_deletion::release_import_original`).

A campaign keeps its own copy of the character. A chat can still be read, not continued. A campaign that is
still being set up with the character asks for its party again.
