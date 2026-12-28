# A Warlock fights with a pact weapon

- Part: Playing
- Why: These five Eldritch Invocations could not be chosen, because nothing carried them out.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs` (their plays in `plays/warlock.json` and
  `plays/beside_the_book.json`).

A Warlock can now choose five more Eldritch Invocations, and each does what it says:

- **Pact of the Blade.** A button on the character sheet conjures a Melee weapon of the player's choice in the character's
  hand, or bonds with the magic weapon they hold. They are proficient with it and use Charisma for it when that is better. A
  second button chooses its damage: its own type, Necrotic, Psychic or Radiant. A conjured weapon vanishes when another is
  conjured, when it is no longer carried, or when the Warlock dies.
- **Thirsting Blade.** Two attacks with the pact weapon in one Attack action. An attack with anything else leaves one.
- **Eldritch Smite.** A button makes it ready. The next hit with the pact weapon then spends a Pact Magic slot, deals Force
  damage and knocks a Huge or smaller creature Prone. A miss spends nothing, and pressing the button again takes it back.
- **Devil's Sight.** Sight within 120 feet in Dim Light and Darkness, magical Darkness too.
- **Gift of the Depths.** A Swim Speed, and breath underwater.

For a Ruleset's author: a feature can add damage of a type of its own to a hit, name what that costs, and knock the
creature Prone, all in its own data. A feature can also offer another ability for a weapon's attacks, make its holder
proficient with it, and give an Attack action more attacks with one weapon.
