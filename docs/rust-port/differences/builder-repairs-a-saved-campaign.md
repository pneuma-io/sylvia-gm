# Builder can repair a damaged saved campaign, and the original is kept

- Part: Builder
- Why: a saved campaign that a bug damaged could only be given up or replaced from a database backup.
- Test: `crates/sylvia-app/tests/campaign_repair_apply.rs`;
  `crates/sylvia-app/tests/campaign_repair_backups.rs`; `crates/sylvia-store/tests/newer_version.rs`.

Builder edits a copy, Sylvia checks it, and nothing changes until the player applies it. The original
export is kept as a backup. Cancelling leaves the campaign as it was; cancelling a repair that had
already been applied only unlocks the campaign, and keeps the backup.

A campaign's backups are listed, can be deleted, and can be put back if they open; the version put back
replaces the current one, which becomes a backup itself. A backup that was damaged when it was saved is
never put back. Builder can repair it again, on a copy.

A profile's first repair adds the `f5_campaign_repair_v1` schema extension, with a new lifecycle kind,
`repair_campaign`: a repair advances the campaign's revision as a recorded operation, and the store's
lists of lifecycle kinds are fixed in its schema. An export from a repaired profile lists the
extension. 0.4.2 refuses that profile and those exports, and says a newer Sylvia GM made them. A
profile that has never been repaired, and its exports, are unchanged.
