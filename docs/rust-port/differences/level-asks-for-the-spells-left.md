# A level never asks for more spells than there are

- Part: Rulesets, packages and other content
- Why: a level counted the spells its class gives without looking at how many the list still had. A Paladin of
  the Oath of Devotion, whose oath gives half of the list, or a Ranger of level 4 could then not take the level.
- Test: `character_building_vectors` `a_level_with_too_few_spells_left_asks_for_those_and_owes_the_rest`,
  `an_evoker_short_of_evocations_takes_those_that_are_left`, `every_subclass_reaches_level_20_on_the_last_choices`,
  `every_class_reaches_level_20_on_the_recommended_choices`; `character_building` unit test
  `a_list_with_fewer_left_than_the_level_gives_asks_for_those`; `frontend_level_up_card`
  `a list with fewer left than the level gives says so`

When fewer spells are left on a class's list than the level gives, the card says how many the rules give and
how many are left, and the level goes ahead with those. The rest are asked for at the class's next level,
once there are spells to take. Spells of other classes are never offered to fill the places. A spell can't be
replaced when nothing is left to take its place. The same count works for any ruleset's list of picks.
