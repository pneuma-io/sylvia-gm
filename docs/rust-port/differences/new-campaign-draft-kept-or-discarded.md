# New Campaign's draft can be kept or discarded

- Part: Playing
- Why: **Cancel** went Home and kept the unfinished campaign without saying so, and nothing there threw it away.
- Test: "the party step says what is still missing, and the draft can be kept or discarded" and "a character made in
  Builder from the party step comes back" in `tests/frontend_new_campaign.browser.cjs`.

**Cancel** is now two buttons. **Keep for later** goes Home and leaves the draft there. **Discard draft** archives
it, so Home's Archived list can still bring it back; if that fails, the player stays where they are and is told that
the draft is still saved and what to do next. Discard draft shows only for a draft: once Ready to Begin has made the
campaign, a start that failed leaves Keep for later, and while Builder makes a campaign from one prompt its own
buttons stand in place of both.
