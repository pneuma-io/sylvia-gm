# One damaged campaign no longer stops Sylvia from starting

- Part: Playing
- Why: one damaged campaign refused the start, so the player lost every campaign and couldn't reach
  the repair (#920).
- Test: `crates/sylvia-app/tests/damaged_campaigns.rs`; `crates/sylvia-owner/tests/damaged_campaigns.rs`;
  `crates/sylvia-app/tests/campaign_repair_damage.rs`.

Sylvia starts with the damaged campaign in the list, marked as damaged. It can't be opened; it can be
repaired, kept as a file or deleted. The other campaigns play as before. Damage found while Sylvia runs
is handled the same way, without a restart.

A damaged package that ships with this Sylvia is put back from the installation at start-up. When any
other package is damaged or missing, the campaigns that use it are marked with its name, and importing
that package again brings them back.

"Back up all data" includes a damaged campaign as it is, and says which one it is. Before, it failed.

Damage that belongs to no campaign or package still stops the start, with the same message as before.
