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

The rules 0.4.1 and 0.4.2 shipped can't be corrected, and a campaign may keep them. When one of its casts
is begun, six of that rule's own working names are never set. They only reach other working names, so the
card says nothing about them and the cast goes on as it did; only the private record is added.
`crates/sylvia-owner/tests/vectors/shipped_rules_failed_values.json` lists the six, and
`only_a_listed_gap_is_let_through` fails for a seventh.

`value_or(value, otherwise)` says that a value may rightly be missing: it gives `otherwise` when the value
is null, was never set, or is under a key that isn't there.

The code is `crates/sylvia-engine/src/exec/failed_values.rs`.
