# An action can say that it must be right or not happen

- Part: Rulesets, packages and other content
- Why: a character's new level is kept for good, so a gap in it is worse than no level.
- Test: `an_action_that_must_be_right_is_refused_whole` in `crates/sylvia-owner/tests/failed_values.rs`.

A tool may declare `failed_values: refuse`. When a value in it, or in anything it calls, can't be worked
out, the whole action is refused and nothing is saved. The player and the Game Master read "This rule
couldn't be worked out, so nothing has changed.", and a private diagnostic names the rule, the value and
the reason. Any step or formula that reads the value counts, under whichever name it has reached. A value
that nothing reads refuses nothing, and neither does a name given a good value since, or a blank in a
sentence. Every other tool goes on with that value empty.
