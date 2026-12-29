# A request to the Game Master reads its earlier exchanges' saved replies in one read

- Part: Playing
- Why: for each earlier exchange with a tool call, a request searched all the chat's saved provider
  replies for one, and loaded the campaign's whole current state to check which model context the chat
  belongs to, so the wait between a reply's steps grew all through a campaign.
- Test: `a_requests_earlier_exchanges_take_the_same_reads_however_many_there_are` in
  `crates/sylvia-owner/tests/saved_replies.rs`, and
  `a_long_requests_saved_replies_and_context_are_each_read_once` and
  `replies_read_at_once_give_the_recorded_requests` in `crates/sylvia-agent/tests/request_vectors.rs`.

The one read loads only the replies the request refers to. The context is read once for a request, when
the first saved reply is found, and again for the next request. What the provider is sent is unchanged,
as are the refusals when a reply it needs is missing or belongs to another context.
