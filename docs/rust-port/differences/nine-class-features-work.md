# Nine more class features do what their text says

- Part: Playing
- Why: these features were on the character sheet and did nothing.
- Test: `sylvia-owner/tests/srd_lite_features/cases.rs`, which plays every case the book has of them
  (`tests/book_numbers`).

A feature the player uses has its own button on the character sheet, with its cost, how often it can
be used and why it can't be used now.

- Superior Inspiration (Bard 18): rolling Initiative with fewer than two uses of Bardic Inspiration
  brings them back to two.
- Heroic Warrior (Champion Fighter 10): in a fight, a turn that starts without Heroic Inspiration gives
  it.
- Survivor (Champion Fighter 18): Advantage on Death Saving Throws, where 18 and 19 count as a 20, and
  5 plus the Constitution modifier in Hit Points at the start of a turn while Bloodied.
- Tireless (Ranger 10): a Magic action for 1d8 plus the Wisdom modifier in Temporary Hit Points. A Short
  Rest takes a level of Exhaustion away.
- Nature's Veil (Ranger 14): a Bonus Action to be Invisible until the end of the next turn.
- Magical Cunning (Warlock 2): a minute's rite for up to half of the Pact Magic spell slots.
- Eldritch Master (Warlock 20): Magical Cunning brings all of them back.
- Sorcerous Restoration (Sorcerer 5): Sorcery Points back after a Short Rest, up to half the Sorcerer
  level.
- Dragon Wings (Draconic Sorcerer 14): a Fly Speed of 60 feet for an hour, dismissed at any time. 3
  Sorcery Points restore the use before a Long Rest.
