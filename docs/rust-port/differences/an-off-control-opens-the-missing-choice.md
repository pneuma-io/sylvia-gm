# A control that waits for a choice can open its card

- Part: Rulesets, packages and other content
- Why: a control that was off because the character still had something to choose only said so, and the player had to find where to choose it.
- Test: `crates/sylvia-app/tests/spending_runs.rs` `an_options_check_still_refuses_on_what_it_can_read_now`; `ruleset_check` `a_precondition_that_opens_a_card_the_ruleset_hasnt_got_is_found`; `tests/frontend_party_panel_actions.test.cjs`; `tests/frontend_level_up_card.browser.cjs`

A precondition may carry `opens: between_levels` beside its `reason`. The control still shows the reason,
and pressing it opens the character's "Choices to make" card, folded away or not. It never runs the
control's action. No control in SRD Lite uses it yet.
See `docs/reference/content-formats.md`, "Who has a control, and where its choices come from".
