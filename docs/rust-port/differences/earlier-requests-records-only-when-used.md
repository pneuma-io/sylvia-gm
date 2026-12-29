# A request to the Game Master reads the records of earlier requests only when it uses them

- Part: Playing
- Why: a chat saves what each request sent, so late in a long campaign those records are most of the chat,
  and every request read and parsed all of them. Only a request that starts a journal uses them, so the
  wait between a reply's steps grew all through a campaign for nothing.
- Test: `a_reply_never_loads_the_whole_history_and_loads_its_chat_once` in
  `crates/sylvia-owner/tests/reply_reads.rs`, `traced_ledger_calls_match_python` in
  `crates/sylvia-agent/tests/context_ledger_vectors.rs`, and the tests in
  `crates/sylvia-agent/src/provider_session/saved_records.rs`.

A chat's first request after Sylvia starts, a request in another model context, and one that starts its
journal again and carries back the mechanics already read still read the records, as the chat held them when
the request's round began. A record that can't be read is left to the request's own history, whenever it is
asked for. What the provider is sent is unchanged.
