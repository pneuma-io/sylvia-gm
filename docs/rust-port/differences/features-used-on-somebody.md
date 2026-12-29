# A feature can be used on somebody chosen on the map

- Part: Rulesets, packages and other content
- Why: a feature declared as data could only be used by a character on itself or on whoever its rules
  found, so one aimed at a creature had no button.
- Test: `sylvia-owner/tests/feature_controls.rs` and `sylvia-app` `ruleset_check/tests_features.rs`.

A feature's `use` may say what the panel gives it (`chosen`), with the player's words for when nothing
is chosen. Its button is then on the panel where the player chooses, such as the map, and the others
stay where they were. The ruleset check reports a used feature that no panel has a button for. No
ruleset Sylvia ships uses it yet.

`docs/reference/content-formats.md` (Features that are used) has the format.
