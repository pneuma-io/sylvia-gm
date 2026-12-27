# A campaign on older rules says a level is due and points to the update

- Part: Playing
- Why: the card now comes from the rules' own level action, which a campaign's older rules don't have.
- Test: `srd_lite_scenarios` `a_042_character_with_a_level_due_takes_the_update_then_the_level`; `frontend_level_up_card.browser.cjs`

Such a campaign showed the card before. It now shows a short note that the level is due, with a button to
the rules update. After the update the card is there. Until then the player can still tell Sylvia their
choices, and she takes the level as those rules have it.
