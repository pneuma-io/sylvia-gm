# A companion's waiting level has a card, and the player can take it

- Part: Playing
- Why: after a party award only the player's own character had a level-up card. A companion's level waited unseen until Sylvia proposed it, and if she forgot, nothing on the page said so.
- Test: `srd_lite_scenarios` `the_player_takes_a_companions_level_on_its_card`, `a_plan_that_starts_above_level_1_asks_for_each_starting_level`, `a_starting_level_that_cannot_be_taken_does_not_hold_the_story_up`, `a_level_whose_every_answer_meets_a_mistake_says_so`, `a_party_levels_on_the_recommended_choices`; `character_building_vectors` `every_class_reaches_level_20_on_the_recommended_choices`; `recommended_spells`; `srd_lite_scenarios` `every_recommended_option_is_used`; `character_building_tests` `the_recommended_answers_are_the_first_ones_left`; `frontend_level_up_card.test.cjs`; `frontend_level_up_card.browser.cjs`; `frontend_starting_level.browser.cjs`

Everyone in the party with a level waiting has a card in the story, for any ruleset that declares its
level-ups. The player's own come first; a companion's is folded until the player opens it. It then lists every
level waiting for that companion with the choices the ruleset recommends, each pick by name, and one press
takes them all. A pick the ruleset recommends nothing for is asked on the same card. "Choose myself" gives the
player's own card instead, one level at a time. Sylvia doesn't have to propose anything. She still may, and
the player still confirms it. An adventure that starts above level 1 opens once nobody in the party has
a starting level left, and the message box names whose are. A starting level the rules can't give, because
they don't allow it now or a mistake in them closes it, holds nothing up: its card says why, and the
adventure opens without it. The same goes for any level when a mistake in the rules refuses every answer to one
of its choices: the card says "These rules have a mistake, so this level can't be taken." instead of asking, and
the private record names the choice and the rule. When one answer goes through, the card stays open for it.
