# The Combat Lab waits for the player where the app does

- Part: Playing
- Why: a reply now ends before another turn begins when the player is owed a say
  (`player-has-a-say-before-the-next-turn.md`). The Lab went on into the enemy's turn, so the same choices
  and dice no longer gave the same fight.
- Test: `the_desktop_app_shows_the_same_fight` in `crates/sylvia-lab/tests/sameness.rs`, `tests/lab_play.cjs`
  (whole fights that press **Go on**), `tests/frontend_whats_next.test.cjs` and
  `tests/frontend_whats_next.browser.cjs` (the words and the button without a Game Master).

After a fallen hero's own turn has passed, and before a creature's second turn with no choice of the player's
between the two, the Lab's fight waits and shows **"The next turn waits for you."** with **Go on**. The app
says the same and adds "Say something, or let it begin.": the Lab has no Game Master to read a message, and
takes none at any other time. The card that follows a death isn't shown there, since both of its ways on need
the app.
