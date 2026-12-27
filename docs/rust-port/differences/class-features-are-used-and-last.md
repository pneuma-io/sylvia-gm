# Class features that are used, last or guard do what their text says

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
- Nature's Veil (Ranger 14): a Bonus Action to be Invisible until the end of the next turn. Being found
  while hiding doesn't end it, and the hiding doesn't make it last longer.
- Magical Cunning (Warlock 2): a minute's rite for up to half of the Pact Magic spell slots.
- Eldritch Master (Warlock 20): Magical Cunning brings all of them back.
- Sorcerous Restoration (Sorcerer 5): Sorcery Points back after a Short Rest, up to half the Sorcerer
  level.
- Dragon Wings (Draconic Sorcerer 14): a Fly Speed of 60 feet for an hour, dismissed at any time. 3
  Sorcery Points restore the use before a Long Rest.
- Font of Inspiration (Bard 5): a spell slot for a use of Bardic Inspiration.
- Font of Magic (Sorcerer 2): a spell slot for Sorcery Points, or Sorcery Points for a spell slot of
  level 5 or lower as a Bonus Action. A slot made this way is gone after a Long Rest.
- Wild Resurgence (Druid 5): a spell slot for a use of Wild Shape once on each turn, or a use of Wild
  Shape for a level 1 slot once before each Long Rest.
- Archdruid (Druid 20): rolling Initiative with no use of Wild Shape brings one back, and uses turn
  into one spell slot.
- Arcane Recovery (Wizard 1) and Natural Recovery (Circle of the Land Druid 6): the player picks the
  slots that come back after a Short Rest, up to half the level together. Natural Recovery's Circle spell
  cast without a slot isn't in the game yet.
- Divine Spark (Cleric 2): used on a creature chosen on the map, to heal it or to harm it.
- Turn Undead (Cleric 2) and Sear Undead (Cleric 5): each Undead enemy within 30 feet saves, and one
  that fails is turned for a minute or until it takes damage: it can't act, and on each of its turns
  the rules run it as far from the Cleric as it can get. The turn's card says how far, or that it can't,
  for a creature the player can see. Sear Undead harms it.
- Divine Sense (Paladin 3): where each Celestial, Fiend and Undead within 60 feet is, for ten minutes. One the
  player can't see is "An unseen creature".
- Intimidating Presence (Berserker Barbarian 14): enemies within 30 feet save or are Frightened for a
  minute, with a new save at the end of each of their turns. A use of Rage restores it.
- Mindless Rage (Berserker Barbarian 6): no Charmed or Frightened while raging, and a Rage ends either.
- Nature's Ward (Circle of the Land Druid 10): no Poisoned, and Resistance by the chosen land.
- Fiendish Resilience (Fiend Warlock 10): Resistance to a damage type picked after a rest.
- Disciple of Life (Life Cleric 3), Blessed Healer (6) and Supreme Healing (17): a healing spell cast
  with a slot restores 2 plus the slot's level more, gives the Cleric Hit Points for healing somebody
  else, and at level 17 every healing die counts as its highest number.
- Second-Story Work (Thief Rogue 3): a Climb Speed equal to Speed, and jumps by Dexterity where that
  is better.

What reaches the enemies around a character leaves bystanders alone, and tells the player nothing of a
creature they can't see: not its name, its save, or that anything was reached. The Game Master is told how
many were.
