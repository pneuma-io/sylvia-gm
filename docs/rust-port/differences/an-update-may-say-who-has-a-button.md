# A rules update may change who has a button and what it asks for

- Part: Rulesets, packages and other content
- Why: a saved campaign refused an update in which a panel's button gained `granted_when` or `choices`, though no
  saved button, pin or queued step holds either.
- Test: `player_options` `a_saved_campaign_takes_an_update_that_says_who_has_a_button_and_what_it_asks`

Both are read from the rules the campaign is on each time the panels ask, as a button's declared cost is, so the
update check leaves all three out when it compares a panel's old and new buttons. The code is `action_contracts` in
`crates/sylvia-app/src/authority/campaign_rules_update.rs`.
