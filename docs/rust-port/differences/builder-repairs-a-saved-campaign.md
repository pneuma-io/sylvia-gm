# Builder can repair a damaged saved campaign, and the original is kept

- Part: Builder
- Why: a saved campaign that a bug damaged could only be given up or replaced from a database backup.
- Test: `crates/sylvia-app/tests/campaign_repair_apply.rs`;
  `crates/sylvia-app/tests/campaign_repair_backups.rs`; `crates/sylvia-store/tests/newer_version.rs`;
  `crates/sylvia-owner/tests/campaign_repair_lock.rs`; `tests/campaign_repair.cjs`;
  `tests/frontend_campaign_repair.browser.cjs`.

Builder edits a copy, Sylvia checks it, and nothing changes until the player applies it. The original
export is kept as a backup. Cancelling leaves the campaign as it was; cancelling a repair that had
already been applied only unlocks the campaign, and keeps the backup.

**Fix with Builder** is on a damaged campaign's card on Home, in the menu of a campaign that opens,
below a rules update that refuses a campaign, and below a campaign file that won't import. Each says
that the repair chat may show the campaign's secrets, and nothing is sent to a model before the player
starts the repair. The repair chat shows Builder's summary and Sylvia's own list of what changes above
the message box, with **Repair campaign**, **Not yet** and **Cancel repair**. The list shows values only
for the campaign's settings and the party's characters; for anything else it says how many places change.

A campaign's backups are listed under **Repair backups** in its menu, can be deleted, and can be put back if they open; the version put back
replaces the current one, which becomes a backup itself. A backup that was damaged when it was saved is
never put back. Builder can repair it again, on a copy.

A profile's first repair adds the `f5_campaign_repair_v1` schema extension, with a new lifecycle kind,
`repair_campaign`: a repair advances the campaign's revision as a recorded operation, and the store's
lists of lifecycle kinds are fixed in its schema. An export from a repaired profile lists the
extension. 0.4.2 refuses that profile and those exports, and says a newer Sylvia GM made them. A
profile that has never been repaired, and its exports, are unchanged.
