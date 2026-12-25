# Keep up to 2,000 characters, and always show the ones you have

- Part: Settings and providers
- Why: the 257th character was refused, and with a full library any other file in its folder
  stopped New Campaign and Character chat from listing characters at all.
- Test: `crates/sylvia-app/tests/character_library_size.rs`; `tests/frontend_character_library.browser.cjs`.

`character_profile_catalog` lists whatever is in the folder and reports an entry it can't read, as it
did for one damaged character. Only saving has a limit (`MAX_SAVED_CHARACTERS`), and only saved
characters count towards it. A list of more than twelve characters in New Campaign scrolls and has a
box to find one, and a character's picture is read once it is in view.
