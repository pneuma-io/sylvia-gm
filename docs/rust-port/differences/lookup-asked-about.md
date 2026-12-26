# A rule can ask whether a row is there

- Part: Rulesets, packages and other content
- Why: A condition such as `resources[slot] != null` asks whether the row is there. When it wasn't, the condition couldn't be worked out and the whole action was refused, so the question could only ever be answered with yes.
- Test: `a_lookup_compared_with_null_asks_whether_it_is_there` and `any_other_use_of_a_missing_lookup_is_still_an_error` (`crates/sylvia-engine/src/expr/eval.rs`), `a_rule_may_ask_whether_a_row_is_there` (`crates/sylvia-owner/tests/failed_values.rs`)

A lookup compared with `null` by `==` or `!=` counts a key or position that isn't there as null, in that comparison only. Any other use of a missing lookup is still a mistake in the Ruleset.
