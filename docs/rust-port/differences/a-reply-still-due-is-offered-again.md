# A reply that is still due is offered when you come back

- Part: Playing
- Why: when Sylvia was closed after an answer or a button press was saved, and before the Game Master was asked to go on, nothing asked again. The campaign opened with no hint that the Game Master still owed a reply.
- Test: "a chat opened with a reply still due shows Go on, and two quick presses ask for one reply", "a chat opened with no reply due shows no Go on", "a chat opened while Sylvia is at work shows Go on only when that is over" and "a session resumed with a reply still due shows Go on" in `tests/frontend_saved_sessions.test.cjs`; played in `tests/open_question.cjs`, where the app is closed right after an answer.

Opening the campaign, or resuming its session, now shows "Your action is saved, but the Game Master hasn't gone on yet." with the **Go on** button (`the-game-master-goes-on-after-an-answer.md`). Nothing is asked for until the player presses it or writes something.
