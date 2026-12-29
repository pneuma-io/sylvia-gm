# A character made at level 1 has the Hit Points the rules give

- Part: Rulesets, packages and other content
- Why: the maximum was whatever the character's maker wrote, so a new character could start with too few or too many.
- Test: `a_character_made_at_level_1_has_the_printed_hit_points` in
  `crates/sylvia-app/tests/character_building_vectors.rs`, and `crates/sylvia-app/tests/rules_values.rs`.

SRD Lite works out a new level 1 character's maximum Hit Points: the class's highest Hit Die roll, the Constitution
modifier, and what a trait such as Dwarven Toughness adds. Its number takes the place of a written one that differs.
Interview is told both, so the character's story names the right one, and New Campaign says what the number is made of:
"HP 13 (10 + Con 2 + Dwarven Toughness 1)". Saved characters, and characters written above level 1, keep what they have.

Any Ruleset can list such values, under `replaces` in `initial_state_validation`.
