# A busy computer no longer costs you the reply

- Part: Playing
- Why: while Sylvia ran a slow command of its own, it didn't hear the page, took it for closed and threw
  the reply away, sometimes after its last word. The Story then said "Disconnected narration cannot
  flush" and that no narration was written, above the paragraphs that were.
- Test: the session `slow-own-call` (a command held for 20 seconds in the middle of a reply);
  `a_reply_goes_on_while_its_page_is_away` and `a_page_is_heard_while_a_slow_call_holds_the_narration`
  in `crates/sylvia-owner/src/leases.rs`; `a reply cut off after some of its words is never said to
  have written nothing` and `Stop answers at once and holds the story still until the stop is saved` in
  `tests/frontend_saved_sessions.test.cjs`.

Sylvia now hears the page and Stop at once, whatever else it is doing. If the page does go away, for
example while it reloads, the reply goes on without it for 30 seconds: the page that comes back finds
the reply still coming in, or finished. Only a page that stays away longer has its reply cut off, with
everything up to there saved.

Stop answers your press at once, even while Sylvia is busy saving: the button goes out, the page says
"Stopping…", and no more of the reply appears. When the stop is saved, the card under the story says "You
stopped this reply. Everything up to here is saved."
