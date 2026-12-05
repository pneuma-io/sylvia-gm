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
   `PUBLIC-RELEASE.json`. Then the key's owner signs the two in-app update manifests
   ([The update signing key](../docs/operations/update-signing-key.md)):

   ```sh
   cargo xtask public-release sign --output ../public --key KEY_FILE
   ```

   It builds both manifests from the installer's and the portable ZIP's files and
   `RELEASE-NOTES.md`, prints what it will sign, asks for the passphrase at the terminal, signs,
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

The release library (`layout.rs`) and its tests replace `release_lib.py` and
`test_release_tools.py`; `cargo test -p xtask` runs them, and `check.sh` runs that. The outputs
are the 0.4.1 tooling's byte for byte where they are committed or compared: the notices and
`COVERED-SOURCE.zip`, the canonical manifests, `SHA256SUMS`, and the deterministic ZIPs (written
with `sylvia-domain`'s port of CPython's `zipfile` and the same zlib).
