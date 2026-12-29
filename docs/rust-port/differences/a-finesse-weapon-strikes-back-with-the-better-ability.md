# An Opportunity Attack with a Finesse weapon uses the better ability

- Part: Rulesets, packages and other content
- Why: when the Game Master named no ability, a character's Opportunity Attack used Strength, also with a
  dagger in a nimble character's hand. It hit less often and for less.
- Test: `a_finesse_weapon_strikes_back_with_the_better_ability` in
  `crates/sylvia-owner/tests/srd_lite_scenarios/attack_cards.rs`

A Finesse weapon now uses the higher of Strength and Dexterity. Any other weapon still uses Strength, and an
ability that was chosen is kept.
