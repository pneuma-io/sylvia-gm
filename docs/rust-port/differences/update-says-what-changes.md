# A rules update can say what it changes for the player

- Part: Rulesets, packages and other content
- Why: the preview listed files and actions, never what the new version means in play.
- Test: `a_version_says_what_it_changes_for_the_player` in `crates/sylvia-app/tests/rules_update.rs`.

A Ruleset source may list, in its author's words, what each version changes for the player
(`player_changes`). It compiles to `ui/player-changes.json`. The preview of a rules update carries the
lines of every version the campaign hasn't had, newest first, as `player_changes`. A version without
lines gives the preview it always gave. A version may add, change or drop the file: that never stops an
update.

The code is `crates/sylvia-domain/src/player_changes.rs`, and `player_changes` in
`crates/sylvia-app/src/authority/campaign_rules_update.rs`.
