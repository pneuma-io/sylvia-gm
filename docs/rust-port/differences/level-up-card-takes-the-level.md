# The level-up card takes the level itself

- Part: Playing
- Why: the card sent the player's choices to Sylvia as a message, she passed them to the rules, and the player then confirmed the same level a second time. Her turn could fail or change a choice on the way.
- Test: `srd_lite_scenarios` `a_level_chosen_on_the_card_applies_with_one_press`, `a_refused_press_on_the_level_up_card_says_why_and_changes_nothing`, `a_level_earned_in_a_fight_waits_for_its_end`; `character_building_vectors` `a_level_lists_everything_it_changes`; `frontend_level_up_card.browser.cjs`; `frontend_starting_level.browser.cjs`

The button names the level, such as "Level up to 3", or the class when it's a new one ("Level up to Rogue 1"). One press takes the level, puts its result card in the story, and sends nothing
to Sylvia; her next reply knows the level. Execute stays off, as nothing is queued. Before the press the card lists everything the level gives or changes, with a
range where a die is still to be rolled. A press the rules refuse says why on the card and changes nothing.
Starting levels are taken the same way, one card at a time, before the adventure opens.
