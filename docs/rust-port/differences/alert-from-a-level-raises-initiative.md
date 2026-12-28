# Alert taken on a level-up raises Initiative

- Part: Playing
- Why: a character who took the Alert feat at a level had it on the sheet, but the Initiative modifier stayed as it was.
- Test: `character_building_vectors` `hand_checked_levels_give_the_printed_rules_character` ("Alert taken as a level 4 feat adds the Proficiency Bonus to Initiative")

The Proficiency Bonus is now added when the feat is taken. A character who took it earlier keeps the
saved modifier.
