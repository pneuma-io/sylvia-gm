# A level offers only the options that work

- Part: Rulesets, packages and other content
- Why: a level offered Metamagic, Wild Shape forms, most Eldritch Invocations, Epic Boons and other options that no
  rule carried out, so a player could spend a pick on something that did nothing.
- Test: `a_level_offers_only_options_the_rules_carry_out`, `a_pick_no_option_was_there_for_is_asked_once_one_is_built`,
  `a_weapon_mastery_missed_on_a_level_is_asked_later` and `the_list_of_working_options_is_whole`
  (`character_building_vectors.rs`), and `a_042_fighter_chooses_their_weapon_masteries_on_the_card`.

The level-up card and the "Choices to make" card offer the options the rules carry out, and a choice with none isn't
asked. Nothing is lost by it: once a later version makes an option work, the "Choices to make" card asks for the pick.
It now also asks for weapon masteries a character's levels gave and their sheet doesn't have. An option a character
already has stays on the sheet.
