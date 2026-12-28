# Picks an earlier version never asked for are offered on a card

- Part: Playing
- Why: a Druid made in 0.4.2 was never asked which Wild Shape forms they know, a level 18 Wizard which spells they mastered, an elf, gnome or tiefling which lineage they belong to, and some characters' sheets lack an Eldritch Invocation or a Divine Order their level gave. Until now the player had to know to tell Sylvia.
- Test: `srd_lite_scenarios` `a_042_fighter_chooses_their_weapon_masteries_on_the_card`, `a_042_companions_missing_picks_have_a_card`, `a_042_elf_chooses_their_lineage_on_the_card`; `character_building_vectors` `a_druid_is_asked_only_for_the_forms_no_level_names`; `character_building_tests` `a_choice_outside_a_level_is_recorded_by_its_own_action`, `a_choice_the_rules_would_not_save_is_refused_and_named`; `srd_lite_scenarios` `a_pick_on_the_card_that_would_not_be_saved_is_refused`; `tests/frontend_level_up_card.browser.cjs`

After the rules update a small card "Choices to make" stands at the end of the story for each party member
with a pick missing, the player's own or a companion's. It lists only what that character could have taken,
and leaves out a Wild Shape form the record of their levels names. Nothing on it is filled in. The player
can save some picks now and the rest later, or play on and leave it. The card is where these picks are
made: Sylvia can point to it, not fill it in. It is gone once nothing is missing, and a level that is due
goes first, since it asks for the missing pick too.

A pick that a mistake in the rules wouldn't save is refused with "These rules have a mistake, so this can't be
chosen now.", and the character stays as it was.
