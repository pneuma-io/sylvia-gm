# What an SRD Lite level asks

Every lasting choice the SRD 5.2.1 gives a character on gaining a level, for the twelve classes and
their SRD subclasses, and the choice of `character_building` that asks it. `character_building_vectors.rs`
reads these tables and holds the rules to them: a level that asks something else, or leaves something
out, fails.

The tables are the printed rules. A level offers only the options Sylvia carries out: the ones named in
`definitions.srd_built_options` in `runtime/ruleset.yaml`. A choice with fewer of them than the level gives asks
for as many as there are, and one with none isn't asked. A change that makes an option work adds its id to that
list; the "Choices to make" card then asks for every pick an earlier level couldn't offer.

Each option says in a line what it does, and its cost where it has one: `note` in the option's own row, or
`srd_fighting_style_notes`, `srd_weapon_mastery_notes` (by the option's `mastery`) and `srd_lineage_notes`. The line says only what Sylvia
carries out, so a change that builds the rest of an option rewrites its line. Skills, tools, languages and ability
scores are names, and the page takes a spell's line from the Character panel. A level that offers an option
without a line fails `every_option_a_level_offers_says_what_it_does`.

Every level also asks for the class (`class`) and how Hit Points are gained (`hit_points`). Levels are
levels in that class. A replacement is always optional.

## In a class the character has

| Class | Levels | The choice | Asked as |
|---|---|---|---|
| barbarian | 2-20 | Swap one weapon mastery | `option_replacement.weapon_mastery` |
| barbarian | 3 | Subclass | `subclass` |
| barbarian | 3 | Primal Knowledge: a Barbarian skill | `choice.primal_knowledge` |
| barbarian | 4, 10 | One more weapon mastery | `choice.weapon_mastery` |
| barbarian | 4, 8, 12, 16, 19 | Ability Score Improvement or another feat; an Epic Boon or another feat at 19 | `feat` |
| bard | 2-20 | Replace a cantrip | `spell_replacement.bard_cantrip` |
| bard | 2-20 | Replace a spell | `spell_replacement.bard_spell` |
| bard | 2-11, 13, 15, 17-20 | New spells, from level 10 also from the Cleric, Druid and Wizard lists | `spell_learning.bard_spells` |
| bard | 4, 10 | A cantrip | `spell_learning.bard_cantrips` |
| bard | 2, 9 | Expertise in two skills | `choice.expertise` |
| bard | 3 | Subclass | `subclass` |
| bard | 3 | College of Lore, Bonus Proficiencies: three skills | `subclass_choice.bonus_proficiencies` |
| bard | 6 | College of Lore, Magical Discoveries: two spells | `spell_learning.magical_discoveries` |
| bard | 7-20 | College of Lore: replace a Magical Discoveries spell | `spell_replacement.magical_discoveries` |
| bard | 4, 8, 12, 16, 19 | Ability Score Improvement or another feat; an Epic Boon or another feat at 19 | `feat` |
| cleric | 2-20 | Replace a cantrip | `spell_replacement.cleric_cantrip` |
| cleric | 2-11, 13, 15, 17-20 | More prepared spells | `spell_learning.cleric_spells` |
| cleric | 4, 10 | A cantrip | `spell_learning.cleric_cantrips` |
| cleric | 3 | Subclass | `subclass` |
| cleric | 7 | Blessed Strikes: Divine Strike or Potent Spellcasting | `choice.blessed_strikes` |
| cleric | 4, 8, 12, 16, 19 | Ability Score Improvement or another feat; an Epic Boon or another feat at 19 | `feat` |
| druid | 2-20 | Replace a cantrip | `spell_replacement.druid_cantrip` |
| druid | 2-11, 13, 15, 17-20 | More prepared spells | `spell_learning.druid_spells` |
| druid | 4, 10 | A cantrip | `spell_learning.druid_cantrips` |
| druid | 2, 4, 8 | Wild Shape: known forms (four, six, eight) | `option_learning.wild_shape_forms` |
| druid | 3 | Subclass | `subclass` |
| druid | 3 | Circle of the Land: the land | `subclass_choice.land` |
| druid | 7 | Elemental Fury: Potent Spellcasting or Primal Strike | `choice.elemental_fury` |
| druid | 4, 8, 12, 16, 19 | Ability Score Improvement or another feat; an Epic Boon or another feat at 19 | `feat` |
| fighter | 2-20 | Replace the Fighting Style feat | `style_replacement` |
| fighter | 2-20 | Swap one weapon mastery | `option_replacement.weapon_mastery` |
| fighter | 3 | Subclass | `subclass` |
| fighter | 4, 10, 16 | One more weapon mastery | `choice.weapon_mastery` |
| fighter | 7 | Champion, Additional Fighting Style | `fighting_style` |
| fighter | 4, 6, 8, 12, 14, 16, 19 | Ability Score Improvement or another feat; an Epic Boon or another feat at 19 | `feat` |
| monk | 3 | Subclass | `subclass` |
| monk | 4, 8, 12, 16, 19 | Ability Score Improvement or another feat; an Epic Boon or another feat at 19 | `feat` |
| paladin | 2-20 | Swap one weapon mastery | `option_replacement.weapon_mastery` |
| paladin | 2-5, 7, 9, 11, 13, 15, 17, 19 | More prepared spells | `spell_learning.paladin_spells` |
| paladin | 2 | A Fighting Style feat or Blessed Warrior | `fighting_style` |
| paladin | 3 | Subclass | `subclass` |
| paladin | 4, 8, 12, 16, 19 | Ability Score Improvement or another feat; an Epic Boon or another feat at 19 | `feat` |
| ranger | 2-20 | Swap one weapon mastery | `option_replacement.weapon_mastery` |
| ranger | 2-5, 7, 9, 11, 13, 15, 17, 19 | More prepared spells | `spell_learning.ranger_spells` |
| ranger | 2 | A Fighting Style feat or Druidic Warrior | `fighting_style` |
| ranger | 2 | Deft Explorer: Expertise in one skill | `choice.expertise` |
| ranger | 2 | Deft Explorer: two languages | `choice.languages` |
| ranger | 3 | Subclass | `subclass` |
| ranger | 3 | Hunter's Prey: Colossus Slayer or Horde Breaker | `subclass_choice.hunters_prey` |
| ranger | 7 | Hunter, Defensive Tactics: Escape the Horde or Multiattack Defense | `choice.defensive_tactics` |
| ranger | 9 | Expertise in two skills | `choice.expertise` |
| ranger | 4, 8, 12, 16, 19 | Ability Score Improvement or another feat; an Epic Boon or another feat at 19 | `feat` |
| rogue | 2-20 | Swap one weapon mastery | `option_replacement.weapon_mastery` |
| rogue | 3 | Subclass | `subclass` |
| rogue | 6 | Expertise in two skills | `choice.expertise` |
| rogue | 4, 8, 10, 12, 16, 19 | Ability Score Improvement or another feat; an Epic Boon or another feat at 19 | `feat` |
| sorcerer | 2-20 | Replace a cantrip | `spell_replacement.sorcerer_cantrip` |
| sorcerer | 2-20 | Replace a spell | `spell_replacement.sorcerer_spell` |
| sorcerer | 2-11, 13, 15, 17-20 | New spells | `spell_learning.sorcerer_spells` |
| sorcerer | 4, 10 | A cantrip | `spell_learning.sorcerer_cantrips` |
| sorcerer | 2, 10, 17 | Two Metamagic options | `option_learning.metamagic` |
| sorcerer | 3-20 | Replace a Metamagic option | `option_replacement.metamagic` |
| sorcerer | 3 | Subclass | `subclass` |
| sorcerer | 6 | Draconic Sorcery, Elemental Affinity: a damage type | `choice.elemental_affinity` |
| sorcerer | 4, 8, 12, 16, 19 | Ability Score Improvement or another feat; an Epic Boon or another feat at 19 | `feat` |
| warlock | 2-20 | Replace a cantrip | `spell_replacement.warlock_cantrip` |
| warlock | 2-20 | Replace a spell | `spell_replacement.warlock_spell` |
| warlock | 2-9, 11, 13, 15, 17, 19 | New spells | `spell_learning.warlock_spells` |
| warlock | 4, 10 | A cantrip | `spell_learning.warlock_cantrips` |
| warlock | 2, 5, 7, 9, 12, 15, 18 | Eldritch Invocations | `option_learning.eldritch_invocations` |
| warlock | 2-20 | Replace an Eldritch Invocation | `option_replacement.eldritch_invocations` |
| warlock | 3 | Subclass | `subclass` |
| warlock | 11 | Mystic Arcanum: a level 6 spell | `spell_learning.mystic_arcanum_6_spells` |
| warlock | 13 | Mystic Arcanum: a level 7 spell | `spell_learning.mystic_arcanum_7_spells` |
| warlock | 14-20 | Replace a Mystic Arcanum spell (SRD Lite has one level 6 Warlock spell, so there is nothing to replace it with sooner) | `spell_replacement.mystic_arcanum` |
| warlock | 15 | Mystic Arcanum: a level 8 spell | `spell_learning.mystic_arcanum_8_spells` |
| warlock | 17 | Mystic Arcanum: a level 9 spell | `spell_learning.mystic_arcanum_9_spells` |
| warlock | 4, 8, 12, 16, 19 | Ability Score Improvement or another feat; an Epic Boon or another feat at 19 | `feat` |
| wizard | 2-20 | Two spells for the spellbook | `spellbook` |
| wizard | 3, 5, 7, 9, 11, 13, 15, 17 | Evoker, Evocation Savant: Evocation spells for the spellbook | `spellbook_bonus` |
| wizard | 2-11, 13-20 | More prepared spells | `spell_learning.wizard_spells` |
| wizard | 4, 10 | A cantrip | `spell_learning.wizard_cantrips` |
| wizard | 2 | Scholar: Expertise in one skill | `choice.scholar` |
| wizard | 3 | Subclass | `subclass` |
| wizard | 18 | Spell Mastery: a level 1 spell | `option_learning.spell_mastery_level_1` |
| wizard | 18 | Spell Mastery: a level 2 spell | `option_learning.spell_mastery_level_2` |
| wizard | 20 | Signature Spells: two level 3 spells | `option_learning.signature_spells` |
| wizard | 4, 8, 12, 16, 19 | Ability Score Improvement or another feat; an Epic Boon or another feat at 19 | `feat` |

The Berserker, Life Domain, Champion, Warrior of the Open Hand, Oath of Devotion, Thief and Fiend
Patron give no lasting choice besides the ones listed.

## In a class new to the character

| Class | The choice | Asked as |
|---|---|---|
| barbarian | Two weapon masteries | `choice.weapon_mastery` |
| bard | A skill | `choice.multiclass_skill` |
| bard | A musical instrument | `choice.multiclass_instrument` |
| bard | Two cantrips | `spell_learning.bard_cantrips` |
| bard | Four spells | `spell_learning.bard_spells` |
| cleric | Divine Order | `choice.divine_order` |
| cleric | Three cantrips | `spell_learning.cleric_cantrips` |
| cleric | Four spells | `spell_learning.cleric_spells` |
| druid | Primal Order | `choice.primal_order` |
| druid | Two cantrips | `spell_learning.druid_cantrips` |
| druid | Four spells | `spell_learning.druid_spells` |
| fighter | A Fighting Style feat | `fighting_style` |
| fighter | Three weapon masteries | `choice.weapon_mastery` |
| paladin | Two weapon masteries | `choice.weapon_mastery` |
| paladin | Two spells | `spell_learning.paladin_spells` |
| ranger | A skill | `choice.multiclass_skill` |
| ranger | Two weapon masteries | `choice.weapon_mastery` |
| ranger | Two spells | `spell_learning.ranger_spells` |
| rogue | A skill | `choice.multiclass_skill` |
| rogue | Expertise in two skills | `choice.expertise` |
| rogue | A language | `choice.languages` |
| rogue | Two weapon masteries | `choice.weapon_mastery` |
| sorcerer | Four cantrips | `spell_learning.sorcerer_cantrips` |
| sorcerer | Two spells | `spell_learning.sorcerer_spells` |
| warlock | An Eldritch Invocation | `option_learning.eldritch_invocations` |
| warlock | Two cantrips | `spell_learning.warlock_cantrips` |
| warlock | Two spells | `spell_learning.warlock_spells` |
| wizard | Six spells for the spellbook | `spellbook` |
| wizard | Three cantrips | `spell_learning.wizard_cantrips` |
| wizard | Four prepared spells | `spell_learning.wizard_spells` |

A Monk's first level as a second class gives nothing to choose.

## Brought by another choice

| Class | Level | With | The choice | Asked as |
|---|---|---|---|---|
| fighter | 4 | `{"feat": "ability_score_improvement"}` | Which abilities rise | `increase` |
| fighter | 4 | `{"feat": "grappler"}` | Strength or Dexterity | `increase` |
| fighter | 19 | `{"feat": "boon_of_fate"}` | The ability an Epic Boon raises | `increase` |
| fighter | 4 | `{"feat": "skilled"}` | Three skills or tools | `feat_choice.skilled` |
| fighter | 4 | `{"feat": "magic_initiate"}` | The spell list | `feat_choice.spell_list` |
| fighter | 4 | `{"feat": "magic_initiate"}` | Two cantrips | `feat_cantrips` |
| fighter | 4 | `{"feat": "magic_initiate"}` | A level 1 spell | `feat_spells` |
| fighter | 4 | `{"feat": "magic_initiate"}` | The spellcasting ability | `feat_ability` |
| paladin | 2 | `{"fighting_style": "blessed_warrior"}` | Two Cleric cantrips | `spell_learning.blessed_warrior_cantrips` |
| ranger | 2 | `{"fighting_style": "druidic_warrior"}` | Two Druid cantrips | `spell_learning.druidic_warrior_cantrips` |
| warlock | 2 | `{"option_learning": {"eldritch_invocations": ["armor_of_shadows", "lessons_of_the_first_ones_skilled"]}}` | Lessons of the First Ones, Skilled: three skills or tools | `option_feat_choice.skilled` |
| warlock | 2 | `{"option_learning": {"eldritch_invocations": ["armor_of_shadows", "lessons_of_the_first_ones_magic_initiate"]}}` | Lessons of the First Ones, Magic Initiate: the spell list | `option_feat_choice.spell_list` |
| warlock | 2 | `{"option_learning": {"eldritch_invocations": ["armor_of_shadows", "lessons_of_the_first_ones_magic_initiate"]}}` | Its two cantrips | `option_feat_cantrips` |
| warlock | 2 | `{"option_learning": {"eldritch_invocations": ["armor_of_shadows", "lessons_of_the_first_ones_magic_initiate"]}}` | Its level 1 spell | `option_feat_spells` |
| warlock | 2 | `{"option_learning": {"eldritch_invocations": ["armor_of_shadows", "lessons_of_the_first_ones_magic_initiate"]}}` | Its spellcasting ability | `option_feat_ability` |

- Agonizing Blast, Eldritch Spear and Repelling Blast are one option per cantrip, and Lessons of the
  First Ones is one per Origin feat, so taking one is also choosing its cantrip or feat.
- Thaumaturge and Magician bring a cantrip on entering the class: `spell_learning.thaumaturge_cantrips`
  and `spell_learning.magician_cantrips`. A cantrip from Blessed Warrior, Druidic Warrior, Thaumaturge
  or Magician can be replaced at each level of its class, and a Magic Initiate spell at every level:
  `spell_replacement`, in that class's or feat's own row.
- An Elf, Gnome or Tiefling whose sheet doesn't say its lineage is asked once, at the next level:
  `lineage`, `lineage_cantrips` and `lineage_ability`.
- A Sorcerer or Warlock whose sheet lists fewer options than their level gives may add the missing
  ones: `option_recorded`.

## Not a level's choice

These choices are made on a rest or each time a feature is used, not on gaining a level:

- **On a Long Rest:** changing prepared spells, a Wizard's cantrip, weapon masteries, a known Wild
  Shape form, Spell Mastery; on either rest, Hunter's Prey, Defensive Tactics, Fiendish Resilience and
  the Circle's land (Long Rest).
- **On each use:** Channel Divinity's effect, Brutal and Cunning Strike effects, Elemental Fury's damage
  type, the Book of Shadows' spells, a Pact familiar or weapon.
