# A failed reply says why, and what to do, on every try

- Part: Playing
- Why: after a Retry that failed, the window said only "Retry interrupted · Retry available", so a player
  who had to sign in again was invited to press Retry for ever. A used-up allowance and a short pause read
  the same, with no word of when play could go on.
- Test: "a rejected sign-in says why and what to do on every try, and Settings marks the account until it is
  signed in", "a refused key says so on every try, and its button opens that connection to enter a new one" and "a used-up
  allowance says when it resets on the player's clock, or where to look, on every try" in
  `tests/frontend_stop_resume_journeys.browser.cjs`; "every kind of provider failure says why the turn ended
  and what to do" and "a used-up allowance says when it resets, on the player's clock" in
  `tests/frontend_saved_sessions.test.cjs`; `refused_requests`, `chatgpt_retry` and `claude_retry` in
  `sylvia-provider`; `a_refused_opening_says_what_can_be_done_and_not_that_work_is_kept` in
  `crates/sylvia-owner/tests/failed_step.rs`.

A failed Retry shows the provider's failure as a failed message does. The story's Retry card adds the reason
and the way out for each kind of failure, from the category saved with the turn's end, so both are there
after a restart. For a turn that no longer fits the model it adds nothing: those words are the owner's. The turn's activity line gives the same reason.

A refused sign-in, a refused key and an account nobody is signed in to each have their own words, saved with
the turn's end as `sign_in` together with the connection's id, and the box's **Open Settings** button opens
that connection. The words are only in `crates/sylvia-provider/src/sign_in.rs`, which Settings reads too. A
turn saved without them keeps the general sentence.

Only an answer that means the key or the sign-in itself isn't accepted says so. A service may also refuse one
request while the key is good: its content check, a model the key may not use, a spending limit, a place it
isn't offered. That turn says "The service refused this request" with the kind of reason, saved as
`request_refused`; it has no **Open Settings** button, and nothing is marked in Settings. What the service
wrote is never shown. A campaign's opening that the content check stops isn't told to be reworded, because
the player wrote nothing: it says where another model is chosen and which button then tries again, or to start
another campaign. No refusal of an opening says that saved work is kept, because the line before it says that
the campaign is saved. `Refusal::of` in `sign_in.rs` tells the two apart:

- a name the service gives the reason (`error.code`, `error.type`, Google's `reason`, OpenRouter's
  `metadata`) decides first;
- without one, 401 is the key's fault and 402 is about money;
- OpenRouter's 402 for money held back by requests that have just run is a short pause: the request waits as
  long as the service asks, and goes again. No request waits longer than an hour in all because a service
  asks it to: past that it ends at once, the player reads how long the service asked for, and can go on another way;
- 429 is a pause, and the request waits and goes again, unless its `code` names credits or a spending limit
  that has run out (OpenAI's `credit_balance_exhausted`, `project_spend_limit_exceeded` and the like).
  `insufficient_quota` alone stays a pause, because Alibaba uses that name for too many tokens in a minute.
  When waiting didn't help, the player is also told to check the plan and credits on the account (saved with
  the turn's end as `also_check`);
- 403 without a name Sylvia knows is not taken for the key's fault: the words are "it gave no reason that
  Sylvia knows", and that the connection can be checked in Settings if every request is refused.

When the provider says the account's allowance is used up, the window says so and names the reset time the
provider gave: Codex's `account/rateLimits/updated`, or Claude Code's `rate_limit_event`. It is saved with
the turn's end as `allowance_used`. When the provider gives no time, the window says that and points to the
account page.

The code is `failureReason` in `src-tauri/frontend/session-render.js`, `retry` in
`src-tauri/frontend/play-loop.js`, `UsedAllowance` in `crates/sylvia-provider/src/error.rs` and
`terminal_detail` in `crates/sylvia-agent/src/session_loop/campaign.rs`.
