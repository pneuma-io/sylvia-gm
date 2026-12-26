# An open question from the rules can be set aside

- Part: Playing
- Why: a question whose every answer the rules refused held the campaign for good. No other action, rules
  update or sequel could go on, and the player had no way past it.
- Test: `crates/sylvia-owner/tests/question_set_aside.rs`, and `tests/open_question.cjs` in the real app.

The "Choice required" card has a "Set aside" button beside its answers, at any time and not only after a
refusal, and says what it will do. Asking the Game Master to skip the question does the same.

A roll the player has seen is never taken back. On a question asked after dice were rolled, whose Ruleset
declares no "no", the card has no such button and says that the roll stands; asking the Game Master is
refused for the same reason. The answers are the way on. If the rules refuse an answer the button appears,
and it drops the action only when they refuse them all.

- A question about the action that asked it: that action did not happen. Nothing was spent.
- An offer raised inside an action that goes on either way: the action goes on with the offer's "no". A
  Ruleset says so with `decline` on the question.

The Story gains an entry, "Question set aside", with the question, what became of the action and any dice
that were rolled and no longer count. It is never worded as an answer. An automatic step whose question
was set aside is left to the Game Master instead of being asked again at once.

The code is `crates/sylvia-app/src/authority/actions/set_aside.rs`.
