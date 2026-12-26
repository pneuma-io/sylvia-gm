# The page says what the player can do when the story leaves them no turn

- Part: Playing
- Why: a reply now ends before the next turn begins (`player-has-a-say-before-the-next-turn.md`), and nothing
  on the page said that the story waits for the player. After the death of the player's only character the page
  said nothing of it either.
- Test: `crates/sylvia-owner/tests/player_has_a_say.rs` and `a_fallen_character_alone_makes_one_save_a_reply`
  in `crates/sylvia-owner/tests/srd_lite_scenarios.rs` (what is said), `tests/frontend_whats_next.test.cjs`
  (the words), `tests/frontend_whats_next.browser.cjs` (both ways on after a death, and **Go on**), and
  `tests/srd_lite_next_turn_waits.cjs`, which plays a fallen character on the page to stable and to a death.

The end of the story shows one of two cards, and the message box stays free under it:

- **"The next turn waits for you. Say something, or let it begin."** with **Go on**, which sends "Go on." as
  the player's own message.
- **"Ann has died. The story can still go on: tell the Game Master what happens next. Your campaign is saved,
  and you can start another from Home."** with **Write to the Game Master**, which puts the cursor in the
  message box, and **Go to Home**. It shows when every character the player controls is out of play, and then
  the first card doesn't.

Both are read from what is saved, so they are there again when the campaign is opened later. Neither shows
while a reply is on its way, while a choice is open, when an adventure's ending asks something, or while the
message box is closed (a stopped session). **Go on** sends once however often it is pressed, and leaves an
unfinished out-of-character note in its box.

A Ruleset says when a character is out of play, and in what words: `model_decision_boundary.out_of_play`, one
field of the character's state, the value it then has, and what the page says after one name and after several
("has died", "have died"). That is the only place the page learns it from, so a campaign on a Ruleset without it
shows nothing new after a death. The code is
`crates/sylvia-app/src/authority/whats_next.rs`.
