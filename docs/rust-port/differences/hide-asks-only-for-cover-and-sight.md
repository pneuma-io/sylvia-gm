# Hiding close to an enemy isn't refused

- Part: Rulesets, packages and other content
- Why: behind a wall, Hide was refused when an enemy was within 5 feet, with a line about Mind Spike.
- Test: `a_failed_search_leaves_a_creature_hidden`, `hide_in_an_enemys_sight_says_so` and
  `a_bonus_action_hide_needs_no_word_on_close_enemies` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`.

SRD 5.2.1 asks for cover or obscurement and to be out of every enemy's line of sight; it has no
rule about distance. The Hide action, and a Bonus Action that hides, no longer look at
`enemy_within_5_feet`, which they still accept. The Bonus Action no longer has to be given it. When an enemy can see the creature, the refusal says
that.
