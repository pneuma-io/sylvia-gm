# The Game Master's guide says how long a Rage lasts

- Part: Rulesets, packages and other content
- Why: the guide ended a Rage at the end of any turn without an attack or a forced saving throw,
  the turn it began included. The rules never did.
- Test: `sylvia-owner/tests/srd_lite_scenarios.rs`
  (`rage_outlasts_the_turn_it_starts_and_a_bonus_action_extends_it`).

SRD Lite's guide now says what the rules do: a Rage lasts until the end of the Barbarian's next
turn, and an attack roll against an enemy, an enemy's forced saving throw or the same Bonus Action
extends it by another round.
