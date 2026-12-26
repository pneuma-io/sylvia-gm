# A weapon's mastery works on every attack, and the attack's card says what it did

- Part: Rulesets, packages and other content
- Why: Graze was dealt only when the Game Master asked for it, so a missed swing from the Attack button did nothing. Push, Sap, Slow, Topple and Vex did nothing on any attack.
- Test: `weapon_masteries`; `srd_lite_scenarios` `a_missed_greatsword_tile_grazes_and_the_card_says_so`, `a_flail_in_words_spoils_the_wolfs_next_bite_only`, `a_companion_and_the_player_each_have_their_own_mastery_choice`, `a_mastery_says_nothing_of_a_wolf_the_player_cannot_see`

A character who has the mastery of the weapon they attack with gets what it does from the Attack button,
an attack in words, the extra attack with a second light weapon, and an Opportunity Attack:

- Graze: a miss deals the ability modifier used for the attack.
- Vex: Advantage on their next attack against that creature, until the end of their next turn.
- Sap: Disadvantage on the creature's next attack, until their next turn starts.
- Slow: the creature's Speed is 10 feet lower until their next turn starts.
- Push: a Large or smaller creature is moved 10 feet straight away.
- Topple: the creature makes a Constitution saving throw or falls Prone.

The card has a "Weapon Mastery" row, such as "3 damage on a miss (Graze)". On True Strike's card that row,
or the one for a Cleave, takes the place of the weapon's name, which moves to the details.
The row calls a creature the map doesn't show the player "an unseen creature" and leaves out its saving throw.

Push and Topple are the wielder's choice. The attack carries it (`weapon_mastery_choice`, `on` or `off`),
and each character keeps their last choice for the attacks that say nothing. It starts on.
