# Report a problem from Settings or any error

- Part: Settings and providers
- Why: an error gave the player nothing to share. The report in Settings was a form saved to a
  file, and it held none of the error's technical details.
- Test: `sylvia-owner/tests/problem_report.rs` and `tests/frontend_problem_report.browser.cjs`.

"Report a problem" is in Settings and beside an error or a "Not done" card's words. It shows the
whole report before anything leaves the app. The player copies it, or opens a GitHub issue with
it filled in, in their own browser. The report ends by saying that Sylvia's team never asks anyone
to paste or run a command. The old form, its preview and its saved file are gone from the
page. The error boxes Sylvia shows before its window opens give the issue page's address.
