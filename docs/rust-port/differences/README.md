# Differences, one file each

A change players or authors can notice gets a file here, in the pull request that makes it. The
file's name is its id: two or more lower-case words that say what changed, joined by hyphens,
such as `saved-elf-keeps-her-level.md`. Cite it by that name. No numbers are handed out.

```
# The change, as a player or an author would say it

- Part: Playing
- Why: what was wrong or missing before.
- Test: the test that fails without the change.

The detail, if it needs more than the title: how Sylvia behaved, how it behaves now, and the
code that does it.
```

`Part` is one of the headings of `../differences.md`: Playing; Rulesets, packages and other
content; Settings and providers; Builder.

`../differences.md` and `../ledger/port-differences.md` keep the differences written before this
folder and take no new rows. `cargo xtask ratchet` checks all three.
