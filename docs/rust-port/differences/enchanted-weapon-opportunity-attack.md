# A weapon with a spell on it can make an Opportunity Attack

- Part: Playing
- Why: A character whose staff or blade was under Shillelagh or Magic Weapon could choose an Opportunity Attack, and then the attack was refused. The other creature's move stayed unfinished and the fight couldn't go on.
- Test: `a_shillelagh_staff_strikes_a_creature_that_leaves`, `a_companions_magic_weapon_strikes_a_creature_that_leaves`, `a_guards_magic_weapon_strikes_a_creature_that_leaves` and `a_chosen_reaction_can_be_let_go_before_the_roll` (`crates/sylvia-owner/tests/srd_lite_scenarios.rs`)

The Opportunity Attack uses the spell on the weapon, as an attack on the character's own turn does: Shillelagh's die and spellcasting ability, or Magic Weapon's bonus. Until the attack is rolled, the Game Master can also choose another weapon or let the creature go.
