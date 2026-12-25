# Cleave attacks a second creature, straight after the hit

- Part: Rulesets, packages and other content
- Why: a character who had mastered a weapon with Cleave got nothing from it on any attack.
- Test: `weapon_masteries` `a_hit_goes_on_to_a_second_creature_when_the_weapon_lets_it`; `srd_lite_scenarios` `a_greataxe_tile_goes_on_to_the_second_wolf_once_a_turn`

When a melee attack with such a weapon hits, the same weapon attacks a second creature within 5 feet of the
first and in reach, once a turn. A hit deals the weapon's damage without the ability modifier, unless that is
negative. It works from the Attack button, in words, on an Opportunity Attack and when a spell makes the
weapon attack.

Nobody is asked in the middle of the attack. The attack goes on to the nearest enemy the attacker can see: a
creature that is hostile to them, is fighting them, or is on the side of the creature attacked first (a
recorded ally, or the same stat block). An attack in words can name the second creature instead, or turn
Cleave off (`weapon_mastery_choice`). A creature nobody has recorded as an enemy is left alone unless it's
named. Naming one that can't be attacked refuses the attack before anything is rolled or spent.

The card gets an "Extra attack" row, such as "Cleave hits Grey Wolf, 4 damage", and the roll is under
Calculation. If the first hit moved or removed somebody so that the second attack no longer fits, the card
says why there wasn't one, and it isn't used up.
