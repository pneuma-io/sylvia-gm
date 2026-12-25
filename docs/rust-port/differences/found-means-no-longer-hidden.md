# A hidden creature that is found is no longer hidden

- Part: Rulesets, packages and other content
- Why: an enemy's Search could beat the hider's total, and the hider stayed hidden and Invisible.
- Test: `an_enemy_that_finds_a_hidden_creature_ends_its_hiding` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

SRD 5.2.1 ends the hiding when an enemy finds you. The Search action (`search_srd_action`) only
wrote down what the searcher knew. Now a Search that succeeds against a hidden creature ends its
hiding, and the card says who was found. A failed Search, or one by a fellow character or a
recorded ally, changes nothing.
