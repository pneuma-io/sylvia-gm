# On a very slow disk, the window says "finishing up" while it closes

- Part: Playing
- Why: Sylvia gave the last write of its diagnostics log one second. On a busy disk the log lost its last lines, and the next start recorded an interrupted run after a normal close.
- Test: `a_last_write_slower_than_a_second_keeps_every_line` in `crates/sylvia-owner/src/diagnostics.rs`.

On a normal disk nothing changes: the window closes after a moment. On a stuck disk the window now stays
for up to about 20 seconds with the title "Sylvia GM: finishing up", then closes. Before, it stayed for
about 11 seconds with the title "Sylvia GM - waiting for owner cleanup". The 20 seconds are up to 5 for
running work, up to 5 for the campaign store and up to 10 for the log.

The code is `CLOSE_WAIT` in `crates/sylvia-owner/src/diagnostics.rs` and `FINISHING_TITLE` in
`src-tauri/src/exports.rs`.
