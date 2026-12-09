# Accepted dependency advisories

`cargo xtask audit` lists every RustSec advisory that applies to `Cargo.lock` and
`src-tauri/Cargo.lock` ([xtask/README.md](../../xtask/README.md#dependency-advisories)). A finding
either gets fixed or is accepted here. Each accepted finding gives the reason and what would make
us look at it again. These are all "unmaintained" notices: no known bug, but no future fixes.
When a revisit trigger happens, or the audit shows a finding that isn't listed here, it gets a
GitHub issue.

| Advisory | Crate | Lockfile | Why it is accepted | Revisit when |
| --- | --- | --- | --- | --- |
| [RUSTSEC-2024-0436](https://rustsec.org/advisories/RUSTSEC-2024-0436) | `paste` 1.0.15 | `Cargo.lock` | A procedural macro, so it runs only at compile time, never in the shipped program. It comes in through `tokenizers` 0.23.2 (`sylvia-owner`'s `dictation` feature), pinned to match the `tokenizers` wheel, and the latest `tokenizers` still uses it. | `tokenizers` moves off `paste`, or `paste` gets an advisory for its output. |
| [RUSTSEC-2026-0192](https://rustsec.org/advisories/RUSTSEC-2026-0192) | `ttf-parser` 0.25.1 | `Cargo.lock` | It reads fonts embedded in PDFs that Builder takes as sources, through `lopdf` 0.42 and `pdf-extract`. `pdf-extract` 0.12.1 and `lopdf` 0.42.0 are pinned because Builder's refusals and text comparison were measured on them, and no `pdf-extract` release takes a newer `lopdf`. `lopdf` 0.47 and later use `skrifa` instead. | `pdf-extract` releases a version on `lopdf` 0.47 or later, or `ttf-parser` gets a vulnerability advisory. |
| [RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543) | `chrono` 0.4.45 | `src-tauri/Cargo.lock` | It is locked but never compiled. `serde_with` names it as an optional feature that nothing turns on, and `cargo tree -i chrono --target all` finds no path to it. | `cargo tree` finds a path to it, or `serde_with` drops it from the lockfile. |
| [RUSTSEC-2026-0371](https://rustsec.org/advisories/RUSTSEC-2026-0371), [RUSTSEC-2026-0370](https://rustsec.org/advisories/RUSTSEC-2026-0370), [RUSTSEC-2026-0372](https://rustsec.org/advisories/RUSTSEC-2026-0372) | `zbus_names` 4.3.4, `zvariant` and `zvariant_derive` 5.13.1 | `src-tauri/Cargo.lock` | On Linux, `tauri-plugin-single-instance` uses D-Bus through `zbus` 5, which uses these crates. They were not abandoned: `zbus` 6 took them in as its `names` and `wire` modules. The latest `tauri-plugin-single-instance` (2.5.5) is still on `zbus` 5. | `tauri-plugin-single-instance` moves to `zbus` 6. |
