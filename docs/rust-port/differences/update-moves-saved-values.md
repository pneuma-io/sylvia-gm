# A rules update can move what an earlier version saved on a character

- Part: Rulesets, packages and other content
- Why: a version that kept something in another place had to handle the old place in every rule that reads it, or
  the character lost it.
- Test: `an_update_moves_what_an_earlier_version_saved` in `crates/sylvia-app/tests/character_corrections.rs`.

A Ruleset may name one tool of its own as `after_update` in `character_building`. Taking a rules update runs it once
for each of the campaign's characters, whoever made them, and saves what it changes together with the new rules. The
review names the characters: "The new rules also bring these characters up to date: Tess Rowan, Bram Vale." A character the tool
fails on keeps every value and is named, and the update goes on: "Oda plays on as before. Ask the Builder to fix the
ruleset; taking its next version tries again." For the rules Sylvia ships it says "Use Report a problem." instead.
Taking another update later moves nothing twice.
