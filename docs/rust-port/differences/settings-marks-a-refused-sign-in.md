# Settings marks a connection that needs signing in

- Part: Settings and providers
- Why: a connection whose sign-in the service refused, or that nobody is signed in to, was listed as "Saved" like a working one, so a player told to sign in again in Settings could not see where.
- Test: `crates/sylvia-owner/tests/refused_sign_ins.rs`, `crates/sylvia-provider/tests/chatgpt_retry.rs`, `tests/frontend_stop_resume_journeys.browser.cjs`

`provider_settings` has `sign_in_refused` for a connection whose sign-in or key the service refused:
what happened (`says`) and the words of its mark (`mark`); the key is absent otherwise. An account
also has `signed_out_mark`, the words for when it says nobody is signed in. The refusal is saved as `refused_sign_ins` in the settings file, so it
outlives a restart, and goes when the connection answers, a new key is saved, the account is signed
out or the connection is removed. The connection test does the same for a saved key.

One request the service refused while the key is good marks nothing, and leaves a mark that is there. The
connection test and the list of models tell the two apart in the same way ([a failed reply says why](a-failed-reply-says-why.md)),
so a 403 without a reason doesn't fail the test's key check, and a key that may not list the models is
still tested with the model.

Models shows the mark with one button that leads to the sign-in or the key. Opening Models also asks
each saved subscription's own program whether anyone is signed in, and marks one that says no.
Signing in again after a refusal signs the refused account out first.

A ChatGPT turn that Codex ends with `unauthorized` is an authentication failure, so the player is
told to sign in again; it was "did not complete this response".
