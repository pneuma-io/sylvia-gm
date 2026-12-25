# The Game Master is sent each game call once

- Part: Playing
- Why: when the Game Master answered an action you pressed or queued and made game calls of its own,
  the turns after it were sent those calls twice. Claude Code puts "[Tool use interrupted]" in place of
  the second copy, and that line could end up in the story.
- Test: `the_calls_of_a_response_to_an_action_are_sent_once_afterwards` in
  `crates/sylvia-owner/tests/srd_lite_scenarios.rs`; `a_journal_that_repeats_an_exchange_starts_again`
  in `crates/sylvia-agent/tests/send_once_vectors.rs`; `crates/sylvia-provider/src/tool_history.rs`;
  `the_programs_own_words_are_not_a_reply` and `a_reused_call_id_is_sent_once` in
  `crates/sylvia-provider/tests/claude_reply_calls.rs`; `calls_of_one_reply_that_share_an_id_are_told_apart`
  in `crates/sylvia-agent/tests/later_calls.rs`; `a_result_is_named_by_the_call_before_it` in
  `crates/sylvia-provider/tests/ollama_native.rs`.

The calls stay where they were made in the conversation. A saved campaign whose history already holds a
call twice starts that history again once, at its next turn (`exchange_repeated`), with each call in it
once; the story and everything saved stay as they are. A call id that a model server uses again for
another call is sent to Claude Code, the ChatGPT sign-in, Anthropic and the Responses API under an id of
its own. Two calls of one reply with the same id each get their own when the reply is read, and on Ollama
a result is named by the call before it, not by the last call to use its id. A call saved without its
result is sent with the words that no result was saved, and a result saved without its call as a note that
it is no longer there, without the result's words, so the model service doesn't refuse the turn. A history
put right leaves one `provider_history_repaired` line in the runtime log for its campaign each time Sylvia
runs, and nothing on the page. Words Claude Code writes itself (its `<synthetic>` model) are never taken
as the reply.
