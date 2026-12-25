# New Campaign scrolls as a form, not as the Story

- Part: Playing
- Why: the form stands in the Story's place, so "Jump to latest" lay over its text and buttons, and a step
  opened wherever the one before was scrolled to, with its heading out of view.
- Test: "a step taller than the window scrolls as a form, with no Jump to latest over it" in
  `tests/frontend_new_campaign.browser.cjs`, "every page of the form opens at its top in a short window" and
  "a Story opened after the form follows and jumps to its newest reply" there, at desktop, small desktop and
  phone size.

"Jump to latest" shows only over a Story. Each step of New Campaign opens at its heading, and the form moves only
where the player scrolls it.
