# A Chromatic Orb with matching dice leaps

- Part: Playing
- Why: #1298. The leap was refused every time, because the choice kept the caster's sheet in place of the caster's id.
- Test: `a_chromatic_orb_with_two_matching_dice_leaps_to_a_creature_within_reach`

When two of Chromatic Orb's damage dice match, it now leaps to the creature chosen, with its own attack roll and damage. In 0.4.2 the choice was refused and the leap could only be given up.
