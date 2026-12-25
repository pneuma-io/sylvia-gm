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

The rules 0.4.1 and 0.4.2 shipped can't be corrected, and a campaign may keep them. Their 68 known gaps
are listed in `crates/sylvia-app/src/shipped_rules_gaps.json` with the exact packages, by the hash of their
contents. On those packages the card and the Game Master's result don't mention a listed gap, because the
player can do nothing about it but take the rules update; only the private record is added. Any other gap,
and every gap in a corrected or edited package, is told. `crates/sylvia-app/tests/shipped_rules.rs` holds
the list to those packages and that length.

One of the 68 isn't empty on those packages: whether a creature is hostile to the one moving away from it,
when its recorded feelings name only somebody else. It counted as hostile, and still does there, so a
creature in the middle of a fight keeps its Opportunity Attack.

`value_or(value, otherwise)` says that a value may rightly be missing: it gives `otherwise` when the value
is null, was never set, or is under a key that isn't there.

The code is `crates/sylvia-engine/src/exec/failed_values.rs`.
