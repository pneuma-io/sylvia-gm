# Campaigns saved by 0.4.2

`campaigns.sqlite3.gz` is the saved data the published 0.4.2 left (`sylvia-gm-0.4.2-windows-x86_64-portable.zip`, SHA-256 `5e28319881451f820e8aba5cbafa4083b53704eba27359fe62956637e74334ca`) after the steps in `session.json`:

- "A Debt and a Sequel", with the Plan's own hero Tavin Bell, played to the ending, and another adventure added;
- "Mara and Neri", with the ready-made Mara Flint as the player's character and Neri Vale as a companion, and one Game Master turn played;
- "Our Own Party", with a copy of a ready campaign's character, a character made in the Builder and one made from an imported card.

It was recorded with

```
sylvia-compare record --session session.json --out <folder> --owner <0.4.2>/sylvia-gm-owner.exe
```

Two things are left out to keep it small. Neither changes a campaign, and the test puts both back:

- the installer's own copy of every package file (`package_staging_chunks`);
- the contents of package files that `tests/fixtures/shipped-0.4.2` holds. They go back by their SHA-256.

Read by `crates/sylvia-app/tests/saved_by_042.rs`. **Never edit it:** it stands for the campaigns players have.
