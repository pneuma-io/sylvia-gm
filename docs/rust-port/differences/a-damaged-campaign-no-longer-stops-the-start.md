# One damaged campaign no longer stops Sylvia from starting

- Part: Playing
- Why: one damaged campaign refused the start, so the player lost every campaign (#920).
- Test: `tests/damaged_campaign.cjs` (the `damaged-campaign` browser session);
  `crates/sylvia-app/tests/damaged_campaigns.rs`; `crates/sylvia-owner/tests/damaged_campaigns.rs`;
  `tests/frontend_damaged_campaigns.browser.cjs`.

Sylvia starts, and Home shows the damaged campaign on its own card. It can't be opened; the player can
save a copy of it for safekeeping or delete it. The other campaigns play as before.

A damaged package that ships with this Sylvia is put back from the installation at start-up. When any
other package is damaged or missing, the cards of the campaigns that use it name it, and importing
that package again brings them back.

"Back up all data" includes a damaged campaign as it is, and says which one it is. Before, it failed.

While a campaign is damaged, deleting a character or another campaign keeps the imported pictures they
came with, since the damaged campaign may show one.

Damage that belongs to no campaign or package still stops the start, with the same message as before.
