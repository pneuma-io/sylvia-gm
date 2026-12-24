# A campaign says when newer rules are available for it

- Part: Rulesets, packages and other content
- Why: the update was offered only by a card in Settings, so a player had to know to look there.
- Test: `tests/frontend_rules_update_line.browser.cjs`

One line above the play area, "Newer rules are available for this campaign.", opens the rules
update card in Settings on the newest version. It shows while this copy of the app has a later
version of the campaign's Ruleset, installed or shipped with it, that the campaign hasn't adopted.
A player who dismisses it isn't shown it again for that version. The Combat Lab, which can't update
a campaign, never shows it.
