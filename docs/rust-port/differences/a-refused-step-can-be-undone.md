# A ruleset can try steps and do something else when they are refused

- Part: Rulesets, packages and other content
- Why: a refusal inside a rule refused the whole action, so a rule that runs by itself on a creature's turn could stop the turn.
- Test: `crates/sylvia-engine/tests/attempt_step.rs`.

An `attempt` step runs its `do` steps. When a rule refuses one of them, nothing they did stands and
the `on_refusal` steps run instead. Rulesets without the step run as before.
