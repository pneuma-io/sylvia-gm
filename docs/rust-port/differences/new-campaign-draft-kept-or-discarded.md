# New Campaign's draft can be kept or discarded

- Part: Playing
- Why: **Cancel** went Home and kept the unfinished campaign without saying so, and nothing there threw it away.
- Test: "the party step says what is still missing, and the draft can be kept or discarded" in
  `tests/frontend_new_campaign.browser.cjs`, at three window sizes.

**Cancel** is now two buttons. **Keep for later** goes Home and leaves the draft there. **Discard draft** archives
it, so Home's Archived list can still bring it back; if that fails, the player stays where they are and is told.
