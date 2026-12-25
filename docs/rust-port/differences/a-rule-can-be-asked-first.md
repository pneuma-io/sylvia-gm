# A ruleset can ask a rule partway through an action, and do something else when it refuses

- Part: Rulesets, packages and other content
- Why: a refusal inside a rule refused the whole action, so a rule that runs by itself on a creature's turn could stop the turn.
- Test: `crates/sylvia-engine/tests/dry_run_step.rs`.

A `dry_run` step runs its `do` steps, which may only look: no rolls, damage, questions or moves.
Nothing saved that they change stays changed; the rule's own names they set do. When a rule refuses one
of them, those names go back too and the `on_refusal` steps run instead. Rulesets
without the step run as before. The Builder's guide to rulesets says when to use it. A
package with the step says it needs `dry_run.v1`, so a Sylvia without the step names what it lacks at import.
