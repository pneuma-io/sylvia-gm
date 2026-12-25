# Changes to the counts

`cargo xtask ratchet` keeps counts that may only fall (`../ratchet.txt`). No pull request edits
that file. One that has to raise a count adds a `.txt` file of its own here. Any short name no
other file has will do, such as `poison-cast-scenario.txt`:

```
# A new scenario casts Cure Wounds after a rules update.
ruleset-names crates/sylvia-owner +8
```

- `<measure> <area> +<n>`: how much the count rises, not what it becomes. A count's limit is its
  value in `ratchet.txt` plus every change here, so two pull requests that raise the same count
  add up.
- A `#` line above says why. For `ruleset-names`, the pull request also lists the lines.
- A count with no line in `ratchet.txt` yet, such as a new crate's or a new check rule's, needs a file
  too: `--update` records only counts that have a limit.
- A count that falls needs no file. The rules-data branch, whose rules have fewer findings than
  `main`'s, holds its counts down with `-<n>`.

The coordinator runs `cargo xtask ratchet --update` on `main` at a rules bump and before a
release. It writes the counts into `ratchet.txt` and deletes the files here.
