# xtask: Sylvia GM's maintainer tooling

`cargo xtask <command>` runs this crate from anywhere in the checkout (`.cargo/config.toml`
defines the alias). It builds and checks releases, stages the owner for Tauri, writes the
third-party notices and drives the Linux installed check. Nothing here ships, and nothing here
needs Python. `cargo xtask help` lists every command with its options.

## The release flow

One release is built on two machines from the same commit, then staged as one GitHub release.
The order to do things in, with the installed-app passes, is in the
[Windows](../docs/operations/windows-release-checklist.md) and
[Linux](../docs/operations/linux-release-checklist.md) release checklists; what each check covers
is in [The Rust release build](../docs/rust-port/release-build.md).

1. **Check the commit.** `docs/rust-port/check.sh` on Windows and on Linux (boat.dev, split with
   `--share I/N`). It includes `cargo xtask check-release source`.
2. **Build Windows** (Windows 11 x64, MSVC Build Tools, the Tauri 2 CLI, 7-Zip; a clean
   checkout):

   ```sh
   cargo xtask build-release windows --output ../release-windows \
     --forbidden-name-file EXTERNAL_FILE --dictation-model MODEL_FOLDER
   ```

   `MODEL_FOLDER` holds the pinned speech model (`config.json`, `model.bin`, `tokenizer.json`,
   `vocabulary.txt` of `Systran/faster-whisper-base` at the revision in
   `crates/sylvia-owner/src/dictation/mod.rs`); it does not ship, and the build refuses to start
   without it. Tauri's `beforeBuildCommand` is `cargo xtask stage-owner`: it builds the release
   owner with the `dictation` feature and stages `src-tauri/owner-resources`, including the
   eight speech files (`cargo xtask dictation-natives`, which downloads its pinned inputs once
   into `.owner-build/downloads`).
3. **Build Linux** (Ubuntu 22.04 x86_64, so the AppImage runs on systems that old; the packages
   of the Linux checklist; a clean checkout):

   ```sh
   cargo xtask build-release linux --output ../release-linux --forbidden-name-file EXTERNAL_FILE
   ```

   It also writes `LINUX-BUNDLED-LIBRARIES.txt` (`cargo xtask linux-bundled-notices`). Then run
   the installed check on the AppImage:

   ```sh
   cargo xtask linux-installed-check --appimage ../release-linux/*.AppImage --output ../installed-check
   ```

4. **Stage the GitHub release** (the clean checkout of the same commit, with both folders):

   ```sh
   cargo xtask public-release stage --windows ../release-windows --linux ../release-linux \
     --dictation-supplement DICTATION-CODEC-SOURCE.zip --output ../public
   ```

   Write `RELEASE-NOTES.md`, fill the `[TO FILL` markers in `QUALIFICATION.md` and
   `PUBLIC-RELEASE.json`. Then sign the two in-app update manifests on the key owner's PC, with
   the passphrase from the T3 secret prompt the owner fills in
   ([The update signing key](../docs/operations/update-signing-key.md)):

   ```sh
   cargo xtask public-release sign --output ../public --key KEY_FILE --passphrase-file SECRET_FILE
   ```

   It builds both manifests from the installer's and the portable ZIP's files and
   `RELEASE-NOTES.md`, prints what it will sign, reads the passphrase (from the file, or at the
   terminal without `--passphrase-file`), signs,
   and checks each manifest with the updater's own parser before writing it. Then
   `cargo xtask public-release sums --output ../public` (it ends with `verify`, which refuses a
   release without both signed manifests). `cargo xtask public-release verify --output ../public`,
   or `cargo xtask check-release public ../public`, checks the folder again at any time.

Each build runs the source checks first, keeps its work folder (`.<output>-work`) only when it
fails (or with `--keep-work`), and ends with the release checks over the folder it wrote; any
failed check fails the build. `cargo xtask check-release windows|linux <folder>` repeats them
on a copy (`--dictation-model` on Windows adds the two dictation checks). Without
`--forbidden-name-file` the checks skip the private-name scan and say so.

## Commands

| Command | Does | Replaces (0.4.1 tooling) |
| --- | --- | --- |
| `stage-owner` | Build the release owner and stage `src-tauri/owner-resources` and `src-tauri/binaries` | `src-tauri/scripts/build_owner_sidecar.py` |
| `dictation-natives DIR [--downloads DIR]` | Stage the eight speech files and the ct2rs import libraries (Windows) | `docs/rust-port/tools/stage_dictation_natives.sh`, `ct2_import_lib.sh`, `src-tauri/scripts/provision_ffmpeg_lgpl.py` |
| `build-release windows\|linux` | Build, assemble and check one release folder | `scripts/release/build_release.py` |
| `check-release source\|windows\|linux\|public` | The release checks | `scripts/release/check_release.py` |
| `public-release stage\|sign\|sums\|verify` | The GitHub release's files, and signing its in-app update manifests | `scripts/release/public_release.py` |
| `update-key generate\|show` | Make the update signing key (its owner only), or open a copy | (new, #615) |
| `notices write\|check` | `dependency-notices.txt` and the covered-source supplement | `scripts/release/build_notices.py` |
| `release-identity --forbidden-name-file F` | Scan the source for private names | `scripts/check_release_identity.py` |
| `linux-bundled-notices` | The AppImage's system-library notices | `scripts/build_linux_bundled_notices.py` |
| `linux-installed-check` | The Linux installed-app pass on a hidden display | `scripts/qa/linux_installed_check.py` |
| `standin` | A stand-in model service for that check | `scripts/qa/standin_model_endpoint.py` |
| `srd-lite record\|tools\|version\|rebind\|check` | SRD Lite's package records, tool schemas, version and the bundled Plans bound to it (below) | `scripts/update_srd_lite_spell_repairs.py`, `_tool_schema` in `scripts/build_srd_5_2_1_mechanics.py`, `scripts/refresh_public_lite_plans.py` |
| `cycles [--list]` | No new import cycle of more than three files | (new, #633) |
| `whole-reads` | Every place that loads a whole campaign or chat is in `xtask/whole-reads.txt`, under why; the list only shrinks | (new) |
| `ratchet [--update \| --show MEASURE AREA]` | The counts in `xtask/ratchet.txt` may only fall, but for the changes in [`xtask/ratchet-changes/`](ratchet-changes/README.md); every harness limit is in `docs/architecture/harness-limits.md`; every difference is a file in `docs/rust-port/differences/` | (new, #789) |
| `owner-features` | The shipped owner enables no test-only features or crates | the `cargo tree` checks in `check.sh` |
| `deps` | The dependencies between workspace crates are the ones `xtask/crate-deps.txt` allows | (new) |
| `browser-check` | `sylvia-commands` and the crates below it compile for a browser page (`wasm32-wasip1`); needs no C compiler | (new, #1170) |
| `affected [BASE]` | The `check.sh` parts a change since BASE (default `origin/main`) needs, from the crates it touches and those built on them | (new) |
| `audit` | The RustSec advisories for both lockfiles, a report that never fails on a finding (below) | (new) |

The release library (`layout.rs`) and its tests replace `release_lib.py` and
`test_release_tools.py`; `cargo test -p xtask` runs them, and `check.sh` runs that. The outputs
are the 0.4.1 tooling's byte for byte where they are committed or compared: the notices and
`COVERED-SOURCE.zip`, the canonical manifests, `SHA256SUMS`, and the deterministic ZIPs (written
with `sylvia-domain`'s port of CPython's `zipfile` and the same zlib).

## Dependency advisories

`cargo xtask audit` runs [cargo-audit](https://github.com/rustsec/rustsec/tree/main/cargo-audit)
0.22.2 over `Cargo.lock` and `src-tauri/Cargo.lock` and prints every vulnerability and every
unmaintained, unsound or yanked package, with its advisory and fixed release. It exits 0 whatever
it finds, and 1 only when cargo-audit is missing, is another version, or can't fetch the advisory
database. Install the tool once with `cargo install --locked --version 0.22.2 cargo-audit`; it is
a local tool, not a dependency of any crate.

`check.sh` doesn't run it: the advisory database changes every day, and a check must give one
answer for one commit. It is a step of the
[Linux release checklist](../docs/operations/linux-release-checklist.md): for each release
candidate, it runs as its own boat.dev job on the candidate's commit, in a fresh Linux sandbox set
up with `scripts/setup_linux_dev.sh`. Nothing runs it on a schedule.

```sh
cargo install --locked --version 0.22.2 cargo-audit && cargo xtask audit
```

Each new finding becomes a GitHub issue for the release coordinator, one per advisory (one per
crate when a crate has several), with the advisory link and the fixed release.

## Changing SRD Lite

`rulesets/srd-lite/runtime/ruleset.yaml` is the source now; there is no generator behind it.
After editing it:

1. `cargo xtask srd-lite tools NAME...` for each public tool whose parameters changed. It
   rebuilds that tool's `input_schema` in `package-record.json` from its runtime parameters and
   keeps the authored keys the runtime doesn't own: argument contracts, exposure and
   constraints. Add a new public tool's entry to the record by hand first: its capability,
   state predicates, turn statuses and writers.
   Do this in the same change as the edit. On a branch whose version isn't set yet, check with
   `cargo xtask srd-lite record` only and don't keep the hashes it writes: `srd-lite tools --all`
   would hide a tool whose inputs the record still states the old way. Use `--all` when the
   version is set.
2. `cargo xtask srd-lite version X.Y.Z`. This sets the version in `package-identity.json`, the
   record and the spell catalogue's `variant_version`. It then regenerates both SRD records
   (files, hashes, `content_sha256`) through the package materializer. It also writes the owner's
   pin of the bundled SRD archive (`crates/sylvia-owner/bundled-srd-validated.json`), but only
   after that archive passes the full runtime validation a pinned launch skips.
3. `cargo xtask srd-lite rebind`. This rebinds every bundled Lite Plan to the new SRD Lite
   through the Builder's snapshot path (each Plan's revision goes up by one; its authored
   content and owned Setting must come out unchanged). A Plan whose owned Setting is behind
   its sources is rebuilt too, with only those files updated first: a Character File under the
   Plan's `setting-files/` replaces the Setting's copy, and in a Rift party template an
   archetype with no weapon chosen takes its weapon sets, an archetype without item counts takes
   its pack and counts, and an encounter creature without a `size_rank` takes its size, from
   `app-data/campaign/the-rift-awakening.json`. An archetype's page comes with its pack, from
   the bundled Setting's source. It then re-pins the two things that follow the shipped
   Plans:
   - the ready campaigns;
   - the Builder's worked examples and their compiled-in copies.

   It doesn't edit test vectors, fixtures or comparison recordings. Where they quote an old
   identity, they record saved data or an old outcome. A test whose expected outcome really
   changes with the package is re-recorded and its diff reviewed; recordings follow
   [the comparison tool's procedure](../docs/rust-port/comparison-tool.md).
4. Run the tests.
5. Re-record the affected sessions, and update the version in the README,
   `docs/launch-compatibility.md` and the architecture contract.

`cargo xtask srd-lite check` (part of `check-release source`) fails if:
- the records or the owner's SRD pin don't match their sources;
- the spell catalogue names another SRD Lite version;
- a Plan or Builder example is bound to an older SRD Lite;
- a tool's schema has drifted from its runtime parameters.
