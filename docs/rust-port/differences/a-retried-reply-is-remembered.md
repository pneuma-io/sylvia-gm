# A reply given by Retry is remembered

- Part: Playing
- Why: when a reply failed before it said anything and Retry then gave it, the Game Master was no longer
  sent what the player had said there, nor its own answer and what it did for it. It could contradict
  itself or ask again.
- Test: `the_next_request_holds_what_a_retry_answered` in `crates/sylvia-owner/tests/opening_size.rs`.

A message is saved with the id of its first attempt at a reply, and a Retry has an id of its own. The words
told in answer to a message are now looked up under every attempt that answered it. If the first attempt told
something before it failed, those words come first and the Retry's after them. A message answered at the first
attempt is sent as before.

The code is `answers_by_attempt` and `told_by_message` in
`crates/sylvia-agent/src/provider_session/messages.rs`.
