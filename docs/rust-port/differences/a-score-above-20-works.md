# A character with an ability score above 20 can use it

- Part: Playing
- Why: From level 19 a score can rise above 20 (an Epic Boon, a Barbarian's Primal Champion, a Monk's Body and Mind). Every check with such a score was refused, and every spell of a caster whose spellcasting ability was above 20.
- Test: `a_strength_of_24_makes_a_check`, `a_strength_of_21_from_a_spell_makes_a_check`, `a_strength_lowered_to_2_makes_a_check`, `a_charisma_of_21_casts_in_two_steps` and `a_charisma_of_21_casts_in_one_step` (`crates/sylvia-owner/tests/srd_lite_scenarios.rs`)

Checks, saving throws and spells take a character's real score, up to 30, as the book allows.

A character in a campaign saved by 0.4.2 who already has such a score, and was refused there, simply
works after the update. Nothing in the save changes.

A score outside 1 to 30, the book's table, is still refused, now with "An ability score must be from 1 to 30."
