# A ruleset can declare features that are used, limited and lasting

- Part: Rulesets, packages and other content
- Why: a feature declared as data could only change something at a moment the rules reach. One the
  player uses needed a tool of its own, with its own counting and its own record of when it ends.
- Test: `sylvia-app/tests/feature_runs.rs` and `sylvia-app` `ruleset_check/tests_features.rs`.

A feature may have a `use`: what it needs and costs, how often it can be used and what brings it
back, how long it lasts, and what it does. One tool of the ruleset uses them all. The engine refuses
a feature the character doesn't have ("You don't have Flare.") or has spent ("Every use of Hooded
Lamp is spent. They come back when the next night falls."), and keeps what was used and what is in
effect on the character, through closing and reopening the campaign. What lasts so many turns ends when the
fight does, and isn't back in the next one. The ruleset check finds a use
nothing can reach, that never comes back or that has no end. No ruleset Sylvia ships uses it yet.

`docs/reference/content-formats.md` (Features that are used) has the format.
