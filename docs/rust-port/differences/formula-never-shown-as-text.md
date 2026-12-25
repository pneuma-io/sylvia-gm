# A value a rule can't work out is empty, never the text of its formula

- Part: Rulesets, packages and other content
- Why: a formula that failed left its own text as the value, so a spell could last until
  "lasting_state.lasting_tick + 2 * _rider_duration", and nobody was told.
- Test: `crates/sylvia-engine/tests/expression_failure.rs` and `crates/sylvia-owner/tests/failed_values.rs`.

A value is a formula when it reads a name its rule has, and plain text otherwise
(`docs/reference/content-formats.md` has the rule). A formula that fails, or that names something never
set, now gives nothing. The action goes on, as before. The result card says "Part of this rule couldn’t be
worked out. The action went ahead.", the Game Master's result says the same with "Narrate only what the
result shows.", and the action's private record names the rule, the value and the reason. A Ruleset test
that meets one fails and names it.

`value_or(value, otherwise)` says that a value may rightly be missing: it gives `otherwise` when the value
is null, was never set, or is under a key that isn't there.

The code is `crates/sylvia-engine/src/exec/failed_values.rs`.
