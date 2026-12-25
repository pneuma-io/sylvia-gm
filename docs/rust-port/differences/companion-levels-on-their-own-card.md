# A companion's waiting level has a card, and the player can take it

- Part: Playing
- Why: after a party award only the player's own character had a level-up card. A companion's level waited unseen until Sylvia proposed it, and if she forgot, nothing on the page said so.
- Test: `srd_lite_scenarios` `the_player_takes_a_companions_level_on_its_card`, `a_plan_that_starts_above_level_1_asks_for_each_starting_level`; `frontend_level_up_card.test.cjs`; `frontend_starting_level.browser.cjs`

Everyone in the party with a level waiting has a card in the story, for any ruleset that declares its level-ups. The
player's own come first; a companion's is folded until the player opens it. One press takes the level, one character at
a time, and Sylvia doesn't have to propose anything. She still may, and the player still confirms it. An adventure that
starts above level 1 opens once the player's own starting levels are taken; the companions' can wait.
