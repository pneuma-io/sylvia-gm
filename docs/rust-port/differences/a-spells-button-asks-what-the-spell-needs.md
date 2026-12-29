# A spell's button asks for what the spell needs

- Part: Playing
- Why: Chromatic Orb, Protection from Energy and Lesser Restoration were on the Combat map with nowhere to say
  which damage type or condition, so every cast was refused. Hex always cursed Strength, True Strike always dealt
  the weapon's own damage, and Guidance was left off the map.
- Test: `srd_lite_controls` `a_cast_button_asks_for_what_its_spell_leaves_open`, `srd_lite_scenarios`
  `the_map_casts_a_spell_with_what_the_player_picked_for_it`,
  `the_map_casts_nothing_until_the_spells_question_is_answered`, and `tests/frontend_character_sheet.test.cjs`

Once the spell is readied, its choice stands beside the button that casts it: Chromatic Orb and Protection from
Energy ask for the damage type, Lesser Restoration for the condition it ends, Guidance for the skill, Hex for the
ability and True Strike for its damage. The lists are SRD Lite's own `choices` on its **Cast a spell** control, and the page
holds no list of spells to hide.

A step that was queued before the update without its choice is refused when it runs, with "Choose the damage type
first."; nothing is spent.
