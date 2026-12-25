# A failed reply says why, and what to do, on every try

- Part: Play, the story and the line under the message box
- Why: after a Retry that failed, the window said only "Retry interrupted · Retry available", so a player
  who had to sign in again was invited to press Retry for ever. A used-up allowance and a short pause read
  the same, with no word of when play could go on.
- Test: "a rejected sign-in says why and what to do, on the first try and on every Retry" and "a used-up
  allowance says when it resets on the player's clock, or where to look, on every try" in
  `tests/frontend_stop_resume_journeys.browser.cjs`; "every kind of provider failure says why the turn ended
  and what to do" and "a used-up allowance says when it resets, on the player's clock" in
  `tests/frontend_saved_sessions.test.cjs`; `chatgpt_retry` and `claude_retry` in `sylvia-provider`.

A failed Retry shows the provider's failure as a failed message does. The story's Retry card adds the reason
and the way out for each kind of failure, from the category saved with the turn's end, so both are there
after a restart; a rejected sign-in also has an **Open Settings** button. The turn's activity line gives the
same reason.

When the provider says the account's allowance is used up, the window says so and names the reset time the
provider gave: Codex's `account/rateLimits/updated`, or Claude Code's `rate_limit_event`. It is saved with
the turn's end as `allowance_used`. When the provider gives no time, the window says that and points to the
account page.

The code is `failureReason` in `src-tauri/frontend/session-render.js`, `retry` in
`src-tauri/frontend/play-loop.js`, `UsedAllowance` in `crates/sylvia-provider/src/error.rs` and
`terminal_detail` in `crates/sylvia-agent/src/session_loop/campaign.rs`.
