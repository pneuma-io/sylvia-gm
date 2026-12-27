# New Campaign says what the party step still needs

- Part: Playing
- Why: **Continue** stayed grey on the party step with no reason beside it. The only clue was a count at the top
  of the companion list, out of view when a player reaches the button.
- Test: "the party step says what is still missing, and the draft can be kept or discarded" in
  `tests/frontend_new_campaign.browser.cjs`, at three window sizes.

A line right above the buttons now says, for example, "Choose a Player Character and at least one companion to
continue.", and goes when nothing is missing. The numbers are the adventure's own. An adventure whose own companion
isn't finished says so there and names the button that finishes it in Builder.
