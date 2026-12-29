# The Game Master goes on after an answer, or the page says it hasn't

- Part: Playing
- Why: after a pressed answer or button the page asked once whether the Game Master may go on. In a long
  campaign Sylvia was still shortening the chat at that moment, the owner said "not now", and nothing more
  happened: "Response complete", no story, and no hint that something was missing.
- Test: the four tests of a saved answer in `tests/frontend_saved_sessions.test.cjs`;
  `the_game_master_goes_on_from_an_answer_while_the_chat_is_tidied` in
  `crates/sylvia-owner/tests/press_during_tidying.rs`; played in `tests/srd_lite_buttons_after_reply.cjs`,
  where every reply ends with a question.

Shortening the chat no longer stands in the way (`buttons-stay-on-after-a-reply.md`). Behind any other work of
Sylvia's the page asks again until the Game Master can go on. After about ten seconds it says "Your action is
saved, but the Game Master hasn't gone on yet." with a **Go on** button, which asks at once, and the panel
buttons work again. A request that was refused before it began gives the same button. A message the player
types takes the place of the reply the page was asking for.
