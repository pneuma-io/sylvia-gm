# Sylvia levels a character from the choices, and the rules build the level

- Part: Playing
- Why: Sylvia wrote each level's whole result herself: every proficiency, spell, slot, Armor Class and Hit Point. A mistake in any of them either refused the level or was saved.
- Test: `srd_lite_scenarios` `a_companion_levels_from_the_refusal_alone`, `a_level_chosen_in_chat_applies_after_the_players_confirmation`; `character_building_tests` `action::a_level_taken_with_the_right_picks_is_the_one_the_path_builds`

SRD Lite's new `level_up_character` takes the character and their choices. What is missing or not
allowed is refused before anything changes, with every choice still open and its options. The player
still confirms a level Sylvia takes for the character they play. A companion's level applies at once, where Sylvia
used to ask the player to confirm that too. `level_up_srd_character`, which took the finished level, is
kept so that saved campaigns can update, but it isn't offered and changes nothing.
