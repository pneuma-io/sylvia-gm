# The Game Master is sent each game call once

- Part: Playing
- Why: when the Game Master answered an action you pressed or queued and made game calls of its own,
  the turns after it were sent those calls twice. Claude Code puts "[Tool use interrupted]" in place of
  the second copy, and that line could end up in the story.
- Test: `the_calls_of_a_response_to_an_action_are_sent_once_afterwards` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`; `a_journal_that_repeats_an_exchange_starts_again`
  in `crates/sylvia-agent/tests/send_once_vectors.rs`; `crates/sylvia-provider/src/tool_history.rs`;
  `the_programs_own_words_are_not_a_reply` and `a_reused_call_id_is_sent_once` in
  `crates/sylvia-provider/tests/claude_reply_calls.rs`.

The calls stay where they were made in the conversation. A saved campaign whose history already holds
a call twice starts that history again once, at its next turn (`exchange_repeated`), with each call in it
once; the story and everything saved stay as they are. A call id that a model server uses again for
another call is sent to Claude Code, the ChatGPT sign-in, Anthropic and the Responses API under an id of
its own. A call saved without its result is sent with the words that no result was saved, and a result
saved without its call as a note, so the model service doesn't refuse the turn. Each repair leaves a
`provider_history_repaired` line in the runtime log and nothing on the page. Words Claude Code writes
itself (its `<synthetic>` model) are never taken as the reply.
