# A model test that learned nothing says what happened

- Part: Settings and providers
- Why: when the service was at its usage limit or had an error, "Test model" said "This model can chat, but it could not use agent tools", though the model had never answered, and a refused key was told as "Could not connect" beside "Server connected".
- Test: `crates/sylvia-provider/tests/model_test_verdicts.rs`, `tests/frontend_model_test_verdict.browser.cjs`

`validate_provider_model` has `untested` when the service never let the model answer: a `title` and
what happened with what to do next (`says`), for a usage limit, an error of the service's own, a
refused or missing key, a model or address it doesn't know, a refused request and an answer that
broke off. The answer is sorted as a failed reply's is, so a request refused while the key is good
says why, and the key isn't blamed. The page shows these words in
place of a verdict on the model.

The checks agree with them: a limit or an error leaves the reply format "not checked" and the server
"connected" (`reachability` is `passed` for any answer), and a service that asks for a key when none
was given has `authentication` `needed`.
