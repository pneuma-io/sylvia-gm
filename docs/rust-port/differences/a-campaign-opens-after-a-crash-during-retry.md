# Campaigns open again after a crash during Retry, Stop Session and Resume Session

- Part: Playing
- Why: when Sylvia ended while a Retry was answering, and the player then used Stop Session and Resume Session,
  what was saved did not pass Sylvia's own check at the next start. No campaign opened, not only that one.
- Test: `crates/sylvia-store/tests/resume_after_a_crash.rs`,
  `crates/sylvia-app/tests/import_after_a_crashed_retry.rs` and
  "a_retry_answers_the_latest_input_once_a_crashed_one_is_let_go" in
  `crates/sylvia-agent/src/session_loop/campaign.rs`.

Resume Session moves a stopped turn's unfinished reply to the campaign's open turn. It kept the name of the
Retry that was answering it, though what that Retry had said was saved on the turn before, and the check at
the start wants the two on one turn. Resume Session now lets go of that Retry, as a Retry that fails does.
What it said stays in the story, and the next Retry starts its own answer. When the player had sent new
input in place of the stopped turn, the next Retry answers that input.

Data already saved this way is put right at the start, before the check, and when a campaign exported in that
state is brought in. Only the Retry's name is cleared; nothing else is written.

An unfinished reply that was moved can't go on under its own name either, which would save the same pair.

The code is `move_stopped_interruptions` and `let_go_of_moved_retries` in
`crates/sylvia-store/src/stopped_attempts.rs`, `reserve_retry` in `interruptions.rs`, and
`resolve_interruption_basis` in `crates/sylvia-agent/src/session_loop/campaign.rs`.
