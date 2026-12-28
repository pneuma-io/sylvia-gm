# A rules update may let an action take a fraction where it took a whole number

- Part: Rulesets, packages and other content
- Why: a version whose action takes any number where it took whole ones was refused for every saved campaign, although every earlier call is still valid.
- Test: `a_whole_number_may_become_any_number` in `crates/sylvia-app/src/authority/campaign_rules_update.rs`.

The limits of the input must stay as they were. The other way round, any number that must now be whole,
still stops the update. The preview says "Some actions take fractions where they took whole numbers."
