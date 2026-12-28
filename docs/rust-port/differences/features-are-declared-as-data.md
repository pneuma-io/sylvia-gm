# A ruleset declares what a character has as data

- Part: Rulesets, packages and other content
- Why: a feature that changes a roll had to be written into every tool that makes the roll, by
  name, so each new class or trade needed changes all over the ruleset.
- Test: `sylvia-app/tests/feature_runs.rs` and `sylvia-app` `ruleset_check/tests_features.rs`.

A runtime, and a Builder source, may declare `character_features`: the lists that say what a
character has, the moments in the rules where a feature may speak, and each feature with who holds
it and what it changes. A tool reaches a moment with the new `moment` step and reads one combined
result. The ruleset check finds a feature that could never speak and names the likely intended
spelling. A feature that can't be worked out in play says nothing: the action goes ahead without it,
and the player, the Game Master and the action's private record are told, as for any value a rule can't
work out (`formula-never-shown-as-text.md`). A ruleset without the section works as before.

`docs/reference/content-formats.md` (What a character has: features and moments) has the format.
