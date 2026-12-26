# An adventure can offer itself to new players, and Home shows it

- Part: Playing
- Why: nothing told a new player which adventure to begin with, and the Home guide led only to the
  four Ready campaigns.
- Test: `tests/frontend_new_campaign.browser.cjs` (`a new player starts the adventure Home offers
  without writing anything` and the five after it); `tests/frontend_tutorials.browser.cjs`;
  `crates/sylvia-app/tests/starter_plans.rs`; `tests/starter_line_stays_with_the_player.cjs`, which plays a
  marked adventure and searches every model request for its line.

A Campaign Plan may declare `"starter": {"pitch": "..."}`, one line of up to 160 characters. With no
campaign yet, Home shows up to three such adventures, Sylvia's own before the player's. A draft the player discarded, or
another archived campaign, doesn't count as one. Start opens
New Campaign with the rules, world, adventure and name chosen. The adventure list puts them first,
marked "Good first adventure", and "Help me start playing" leads to them. With no such Plan, Home and
the guide are as before. Once a campaign is open, the guided start goes on to the first scene, whichever
way the player started it.

In New Campaign, a line above the character list says how many ready-made characters are in it. A
No Ruleset Plan opened from its card now opens with No Ruleset chosen.

The line is the author's text: pages show it as plain text, and the Game Master neither finds nor
reads it. **Sylvia GM 0.4.2 and older refuse a Plan that has the field.** Plans without it are
unaffected.
