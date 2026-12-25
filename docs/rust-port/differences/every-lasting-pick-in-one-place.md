# A level's lasting picks are kept in one place on the character sheet

- Part: Playing
- Why: a Cleric's Blessed Strikes, a Druid's Elemental Fury, a Hunter's Prey and Defensive Tactics and a Draconic Sorcerer's Elemental Affinity were written only in the record of the level that chose them, where no rule reads them. When a sheet lacked one, nothing said so.
- Test: `character_building_vectors` `a_lasting_level_choice_is_kept_once_and_asked_for_when_it_is_missing`; `srd_lite_scenarios` `a_042_clerics_missing_divine_order_is_recorded_once`

They now join the Eldritch Invocations and Metamagic options in the sheet's class options. A character
saved by an earlier version has them from the levels it recorded. A Divine or Primal Order stays in the
sheet field it already had. When the sheet says neither, the next level asks for the missing pick,
which may be left unanswered, and the player can also tell Sylvia at any time. That holds for a Druid's
Wild Shape forms and a Wizard's Spell Mastery spells too, which earlier versions never asked for. Only
Beasts Sylvia can run are offered as forms.
