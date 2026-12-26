# A feature that lasts can remember what was picked for it

- Part: Rulesets, packages and other content
- Why: a feature that asks which shape to take, and then lasts, had nowhere to keep the answer, so
  its effects could not depend on it.
- Test: `sylvia-app/tests/feature_runs.rs`, `sylvia-app` `ruleset_check/tests_features.rs` and
  `sylvia-owner/tests/feature_controls.rs`.

A feature's `use` may name in `keeps` which of its picks it remembers for as long as it lasts, and its
answers read them as `kept`. No ruleset Sylvia ships uses it yet.

`docs/reference/content-formats.md` (Features that are used) has the format.
