# A long wait says until when

- Part: Playing
- Why: while a busy service had asked for a long wait, the line read the same for five seconds and for fifty
  minutes; and when the wait was too long to sit through, the message ended "Retry delay: 7200 seconds."
- Test: `a_pause_is_as_long_as_the_service_asks_up_to_an_hour` in
  `crates/sylvia-provider/tests/refused_requests.rs`, on every way a request is sent;
  `a_wait_the_service_asked_for_is_told_by_the_connections_name` in
  `crates/sylvia-owner/tests/refused_sign_ins.rs`; "a request waiting to be retried names the provider and why,
  while the attempt stays live" in `tests/frontend_activity_lifecycle.test.cjs`; "a turn that a service asked to
  wait for names the service and how long, not its ID" in `tests/frontend_saved_sessions.test.cjs`

For a wait of a minute or more the line is "[Service] asked Sylvia to slow down. Trying again at 3:42 pm.", in
the player's own clock format. It is written once, with no countdown, and Stop works throughout. A shorter
wait keeps "[Service] asked Sylvia to slow down, retrying…". Campaigns, Builder and character chat read alike
(`retryWaitText` in `src-tauri/frontend/dom.js`).

When Sylvia gives up on a service that asked for a minute or more, the player reads "[Service] asked for a
wait of about 2 hours. Try again later, or choose another model.": minutes under two hours, then hours, and
never what the service wrote. The turn's end keeps the connection's id and the length as `asked_to_wait`, not
the connection's name. A wait of a week or more isn't told: the usual words for a limit stand.
