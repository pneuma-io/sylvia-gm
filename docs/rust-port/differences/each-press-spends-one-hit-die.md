# Spend a Hit Die runs on its press

- Part: Rulesets, packages and other content
- Why: the rule lets a player decide on the next die after seeing the last roll.
- Test: `each_press_on_spend_a_hit_die_spends_one` in `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

*Spend a Hit Die* on the Character panel now spends one die on the press and shows its roll, as *Short Rest* beside it
runs on its press. In 0.4.2 it waits in the queue for *Execute*.
