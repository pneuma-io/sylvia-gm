# A feature asks for its picks on its button

- Part: Rulesets, packages and other content
- Why: a feature declared as data could not ask the player anything, so one that needs a choice made
  before it is used, such as how much to spend, could only be told to the Game Master.
- Test: `sylvia-owner/tests/feature_controls.rs`, `sylvia-app/tests/feature_runs.rs` and `sylvia-app`
  `ruleset_check/tests_features.rs`.

A feature's `use` may name up to eight `picks`, each written as a control's own choices are. Its button
asks for them and offers only what the rules allow, and stays off until they are made. No ruleset Sylvia
ships uses it yet.

`docs/reference/content-formats.md` (Features that are used) has the format.
