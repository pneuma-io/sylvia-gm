# A feature declared as data has its own button

- Part: Rulesets, packages and other content
- Why: a feature that can be used had one tool behind it and no way for the player to press it
  without a control written for each one on the panel.
- Test: `sylvia-owner/tests/feature_controls.rs` and `sylvia-app` `ruleset_check/tests_features.rs`.

One panel control may say `per_feature: true`. The panel then has a button for each feature with a
`use`, named by the feature. A character is shown the ones it has, off with the reason when it can't
be used now, and a use waiting in the player's queue counts as made. An ordinary control can be for
whoever has a feature that makes some change (`granted_when: {answers: {<moment>: <change>}}`). Each feature may also have a
`text`, a sentence that says what it does, and the ruleset check reports one without it. A `use` may
say which older control its own `replaces`, and its control then names that one. No ruleset Sylvia ships
uses any of these yet.

`docs/reference/content-formats.md` (Features that are used) has the format.
