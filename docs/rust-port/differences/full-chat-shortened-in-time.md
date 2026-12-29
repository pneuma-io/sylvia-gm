# A long chat is shortened before a request outgrows the model

- Part: Playing
- Why: Sylvia learns how a model counts tokens by holding the model's own count of a request against the
  size Sylvia planned it at. That size had every offered tool in it, though most are only named to the model
  until it asks for them. So the model seemed to count far less than it does, the chat was shortened too
  late, and a request could go out larger than the model's window.
- Test: "no_request_goes_over_the_window_however_many_compactions_presses_stop" in
  `crates/sylvia-agent/tests/compaction_between_turns.rs`; played in
  `tests/srd_lite_buttons_after_reply.cjs`, which reads the size of every request the model got.

The size a request is held against now has only the tools sent with it. With a model that names most tools
instead of sending them, a long chat is therefore shortened somewhat earlier. A model that is sent every
tool counts as before.

The code is `inner_request` in `crates/sylvia-agent/src/working_context.rs`.
