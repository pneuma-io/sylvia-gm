# A hit, a miss or a fallen enemy brings what a feature adds

- Part: Playing
- Why: Frenzy, Hunter's Prey, Cunning Strike, Potent Cantrip and Dark One's Blessing were names on the character
  sheet that did nothing.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (their plays in `plays/barbarian.json`,
  `plays/ranger.json`, `plays/rogue.json`, `plays/wizard.json`, `plays/warlock.json` and
  `plays/beside_the_book.json`).

Frenzy adds d6s, as many as the Rage Damage bonus, to the first hit using Strength on a turn a raging Berserker
attacks recklessly.

At Ranger level 3 the player picks Colossus Slayer or Horde Breaker. Colossus Slayer adds 1d8 once a turn to a hit
on a creature that has lost Hit Points. Horde Breaker makes one more attack with the same weapon at another enemy
within 5 feet of the first. Where several are, the player is asked which one, before any dice.
A companion the Game Master plays takes the nearest, without a question.

"Cunning Strike: Trip" and "Cunning Strike: Poison" are buttons on the character sheet. One pressed is ready for the
next Sneak Attack of that turn, and pressed again it is taken back. The Sneak Attack rolls one die fewer and its
target makes a save. From Rogue level 11 both can be ready.

An Evoker's cantrip that misses, or whose target succeeds on its save, deals half its damage and nothing else.

A Warlock of the Fiend gains Temporary Hit Points when they bring an enemy to 0 Hit Points, or anybody does within
10 feet of them. If they have more already, they keep those.

The attack's card says what was added, with the dice, the save and what came of it. The card of a turn that ends
says who gained Temporary Hit Points during it.
