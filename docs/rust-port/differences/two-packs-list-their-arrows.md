# The two ready-made archers without arrows in their pack have them listed

- Part: Playing
- Why: their files counted twenty arrows to shoot and listed none among what they carry.
- Test: `a_pack_lists_the_ammunition_a_character_can_shoot` in `crates/sylvia-app/src/ruleset_check/`; `cargo xtask ruleset check` reads every shipped character, and `cargo xtask ratchet` fails when one breaks it.

The player's character of A Debt in Iron and the open adventurer show twenty arrows in Inventory from the start of a new campaign. They could always shoot them.
