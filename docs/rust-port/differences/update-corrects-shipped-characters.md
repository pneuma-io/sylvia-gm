# A rules update can correct a value on the game's own characters

- Part: Rulesets, packages and other content
- Why: a wrong value in a shipped character stayed wrong in every campaign already started with it.
- Test: `only_shipped_characters_are_corrected` in `crates/sylvia-app/tests/character_corrections.rs`.

A Ruleset source may list, beside the lines about what a version changes, values it corrects on the
characters that came with the game (`corrections`). They compile to `ui/character-corrections.json`. The
review of a rules update lists each one by the character's name, with the author's reason, and says so when
a character is left as it was. A character is corrected everywhere its value is kept or not at all: one in a
state the correction doesn't describe is left alone and named. Taking the update writes the corrected values and the new rules together. A
character the player made, imported or copied is never changed.

A correction can also add something the character should have had as well, such as six candles, to whatever they
have left by then (`add`).

A version that leaves out a correction the campaign's own version has can't be taken as an update.

A campaign remembers what an update corrected, so its history still adds up. A saved value that differs from
the history for any other reason still keeps the campaign from opening.
