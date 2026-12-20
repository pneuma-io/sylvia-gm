# The Rust release build

How main builds, checks and stages a Sylvia GM release now that the Rust owner and desktop host
ship (from 0.4.2). Nothing Python ships, and nothing below needs Python: the maintainer tools are
the `xtask` crate, run as `cargo xtask <command>` ([xtask/README.md](../../xtask/README.md) has
the whole flow).

## Commands

| Step | Command | Where |
| --- | --- | --- |
| Source checks | `cargo xtask check-release source [--forbidden-name-file F]` | any machine with cargo; `check.sh` runs it |
| Notices | `cargo xtask notices write` (or `check`) | after any `Cargo.lock` change |
| Windows build | `cargo xtask build-release windows --output <folder> --forbidden-name-file F --dictation-model M` | Windows 11 x64 with the MSVC Build Tools and 7-Zip |
| Linux build | `cargo xtask build-release linux --output <folder> --forbidden-name-file F` | Ubuntu 22.04 x86_64 |
| Artifact checks | `cargo xtask check-release windows|linux <folder> [--forbidden-name-file F] [--dictation-model M]` | the build runs them; repeat them on copies |
| GitHub release folder | `cargo xtask public-release stage|sign|sums|verify ...`, `cargo xtask check-release public <folder>` | the release commit, checked out clean; `sign` on the key owner's PC, the passphrase from the T3 secret prompt ([The update signing key](../operations/update-signing-key.md)) |
| Update signing key | `cargo xtask update-key generate --out FILE --passphrase-file FILE` (once), `update-key show --key FILE` | the key owner's PC, outside the checkout |

`--forbidden-name-file` is the external list of private names (kept outside the repository).
A build refuses to start without it; the checks skip that one check without it and say so.
`--dictation-model` is a folder holding the pinned speech model (`config.json`, `model.bin`,
`tokenizer.json`, `vocabulary.txt` of `Systran/faster-whisper-base` at the revision in
`sylvia-owner/src/dictation/mod.rs`, as the app's model download writes them). The model does not
ship, so a Windows build refuses to start without it; `check-release` skips the dictation check
without it and says so.

The build needs a clean checkout. Tauri's `beforeBuildCommand` (`cargo xtask stage-owner`)
builds the release owner and stages `src-tauri/owner-resources`, which the bundle installs as
`resources` beside the owner (`docs/rust-port/packaging.md`). The build sets `CARGO_TARGET_DIR`
to its own work folder and remaps the checkout, `CARGO_HOME`, rustup and the home folder out of panic locations
for the desktop program as the stage does for the owner; on Windows it also passes
`/PDBALTPATH:%_PDB%`, so the debug record names no build path.

## What it makes

| Platform | Artifacts | Release folder |
| --- | --- | --- |
| Windows x64 | `Sylvia GM_<v>_x64-setup.exe` (NSIS, unsigned), `sylvia-gm-<v>-windows-x86_64-portable.zip` | the artifacts, `LICENSE`, `licenses/dependency-notices.txt` and its seven companions, `UNSIGNED.txt`, `release-manifest.json` (format 4), `SHA256SUMS.txt` |
| Linux x86_64 | `Sylvia GM_<v>_amd64.AppImage` | as Windows, plus `licenses/LINUX-BUNDLED-LIBRARIES.txt` |

Format 4 is 0.4.1's format 3 without the Python toolchain fields (`mcp`, `pyinstaller`,
`python`, `uv`); the Windows layout now requires the portable ZIP as well as the installer.

`cargo xtask public-release stage` turns the two folders into the files of one GitHub release, named as
0.4.1's were: `Sylvia-GM_<v>_x64-setup.exe`, the portable ZIP, `release-manifest.json`,
`UNSIGNED.txt`, `sylvia-gm-<v>-notices.zip`, `sylvia-gm-<v>-source-<commit7>.zip`,
`DICTATION-CODEC-SOURCE.zip` (the pinned FFmpeg source supplement), `INSTALL.md`,
`QUALIFICATION.md`, `RELEASE-NOTES.md` (by hand), `PUBLIC-RELEASE.json`, the two signed in-app
update manifests `sylvia-gm-<v>-windows-x86_64-installed-update.json` and
`...-portable-update.json` (`public-release sign`), `SHA256SUMS.txt`, and the
Linux set `sylvia-gm-<v>-linux-x86_64.AppImage`, `sylvia-gm-<v>-linux-release-manifest.json`,
`sylvia-gm-<v>-linux-UNSIGNED.txt`, `LINUX-BUNDLED-LIBRARIES.txt` and `SHA256SUMS-linux.txt`.
Publish it as a GitHub **Pre-release** with the plain tag `v<version>` while the release channel
in code is `alpha`: the updater treats a plain tag that is not marked Pre-release as stable, and
an alpha build ignores it.

## Version

Stamped in `Cargo.toml` (`[workspace.package]`), `Cargo.lock` (the workspace crates),
`src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/tauri.conf.json` and
`config/config.yaml` (`app.version`). The About screen, diagnostics, the update identity and the
`User-Agent` read `CARGO_PKG_VERSION`. The channel is `RELEASE_CHANNEL` in `src-tauri/src/lib.rs`
and `crates/sylvia-owner/src/desktop_update/manifest.rs`. `cargo xtask check-release source`
refuses a release whose stamps disagree. The Python reference the port was recorded from is 0.4.1
(tag `v0.4.1`); it left main during development of 0.4.2.

## Notices

`cargo xtask notices write` writes `dependency-notices.txt` from the locked dependency graphs of the four
shipped programs (owner and desktop host, Windows with `dictation` and Linux): each third-party
crate with its own licence files, each distinct text printed once. Crates whose published package
has no licence file use the upstream copy recorded in `licenses/third-party/crate-licences.json`.
Part 2 adds the code the port translated (`third-party-ports.md`), the Windows speech runtime's
native libraries and the WebView2 loader, from `licenses/third-party/components.json`. It also
writes `licenses/COVERED-SOURCE.zip` with the published source of every MPL-2.0 crate. The Rust
standard library's texts (`licenses/RUST-STDLIB-*`) are the pinned toolchain's; the source check
compares them. A Linux build adds `LINUX-BUNDLED-LIBRARIES.txt`
(`cargo xtask linux-bundled-notices`) for the system libraries the AppImage copies.

Never present Microsoft Edge WebView2 as a requirement: Windows 11 ships with it. The source
check refuses README.md wording that does.

## The release-payload checks

`docs/rust-port/test-audit/lane-5.md` flagged 12 Python files or cases that checked what a release
ships. Each now has a Rust-build equivalent in `cargo xtask check-release` (`xtask/src/check.rs`),
or no longer applies:

| Python test | What it checked | Now |
| --- | --- | --- |
| `test_alpha_09_release_artifact.py` | layout (canonical, hash-exact, self-verifying), version forms and sources, the builder selecting exact bundles, NSIS and MSI qualification, installed owner backup, notice inputs and Rust notice companions | `release layout, hashes and SHA256SUMS` (`verify_layout`: canonical manifest, every byte, no undeclared file, sorted records, required kinds, disclosure); `version sources agree`; `notices and covered source are current`; `Rust standard library notice matches the toolchain`; `installer payload` (the NSIS payload, opened with 7-Zip, equals the portable's). MSI: not applicable, no MSI ships. The installed-owner backup and the NSIS isolated install and clean-up qualification: the Friday installed-app check in the VM (`qualify_windows_nsis.py` drove the Python owner's protocol and is retired with it) |
| `test_covered_source_delivery.py` | the covered-source supplement | `notices and covered source are current` and every layout check (`check_notice_files`: archive, both maps and README agree byte for byte) |
| `test_fc01_release_exclusions.py` | what the owner sidecar may package: selected Plans, character files, the data inventory, no private siblings | `portable payload matches the source` / `AppImage payload matches the source`: every shipped resource equals the staged source file, and nothing outside the Tauri resource map ships; the inventory itself is the manager's resource stage |
| `test_linux_bundled_notices.py` | Linux bundled-library notices | the writer's own tests (`xtask/src/bundled.rs`, in `cargo test -p xtask`), plus `every bundled library has its notice` on the real AppImage |
| `test_linux_release_artifact.py` | the AppImage layout, its notices and builder | `release layout ...` with the Linux platform (one executable AppImage, bundled notices required, Windows records refused), `AppImage opens`, `AppImage payload matches the source` |
| `test_nsis_owned_cleanup.py` | installer qualification clean-up | not applicable: the clean-up belonged to `qualify_windows_nsis.py`, retired with the Python owner; the installed pass runs in the VM |
| `test_portable_release_recipe.py` | deterministic portable, overlay keeps local data, marker and payload manifest verify | `portable ZIP recipe` (rebuilt from its own members byte for byte, ENTRY-HASHES, BUILD-IDENTITY, SOURCE-INPUTS equal to the checkout, marker) and no `isolated-data` or other personal data in any member, so extracting over a copy keeps its data |
| `test_release_identity_gate.py` | no private names in the source or release archives | `no private names in the source` and `... in the release` (`cargo xtask release-identity`, `xtask/src/identity.rs`, archives opened recursively, the installer's payload included), plus `no build-machine paths in the programs` |
| `test_tutorial_assets.py` | tutorial artwork and crops keep their bytes | `tutorial artwork and crops keep their bytes` |
| `test_webui_packaging.py` (two cases) | the packaged WebUI uses the bundled frontend; its asset inventory is explicit | `WebUI asset inventory is explicit and complete` (every file a page or stylesheet uses is listed; it found `character-chat.js` and `.css` missing, fixed) and the payload checks (`resources/webui` is exactly the inventory) |
| `test_local_dictation.py` (one case) | the packaged speech runtime and its notices | `speech runtime files are pinned alike` and, on Windows, the payload check (`resources/native` holds exactly the eight pinned files); the notices are in `dependency-notices.txt` part 2 |
| `test_linux_desktop_build.py` (three cases) | PyInstaller exclusions, the sidecar command, codec inputs | not applicable (no PyInstaller); the Linux payload check refuses the Windows speech runtime in an AppImage |

## The dictation check

`portable dictation transcribes` and `installed dictation transcribes` (#611) write the shipped
owner and its `resources` folder from the portable ZIP, and from the installer's payload, into a
fresh folder. Windows' own speech synthesiser (System.Speech, never a recording of a person) reads
one sentence into a 16 kHz WAV, and the owner transcribes it with `--dictation-check <model> <wav>`:
the speech worker's own runtime and transcription, with a freshly loaded model and the language
detected. The owner runs with the environment the desktop gives its speech worker, except that
`PATH` holds only Windows' own folders and no `SYLVIA_*` override is set, so it must find
`resources\native` itself, as an installed copy does. The check passes only when the owner exits 0
and the transcript holds the sentence's key words. It catches a native library that loads only
through `PATH` (0.4.2's first candidates delay-loaded `ctranslate2.dll` by name and the worker
died with `0xC06D007E`). The development dictation tests (`docs/rust-port/README.md`) also run
without the native folder on `PATH`. Linux ships no speech runtime (the desktop reports dictation
as not available in the Linux app), so the Linux checks have no dictation step.

## Dropped with Python

With the Rust owner (0.4.2's first candidates): the PyInstaller owner
(`src-tauri/scripts/sylvia_gm_owner_entry.py`, `hooks/`, `stage_pyav_lgpl.py`), the PyAV rebinding of seven FFmpeg DLLs (Rust loads only `swresample-6.dll` and `avutil-60.dll`),
the Python release modules the old scripts imported (`release_artifact`, `portable_artifact`,
`covered_source_delivery`), `scripts/build_windows_prerelease.py`,
`scripts/build_linux_prerelease.py`, `scripts/qualify_windows_nsis.py` and
`scripts/qualify_windows_msi.py`, and the notices of Python packages, PyInstaller, PortAudio and
the stock PyAV wheel's GPL texts (the FFmpeg LGPLv3 and GPLv3 files stay in `licenses/dictation`,
where `cargo xtask dictation-natives` checks them against the alpha.2 release it recovers the
FFmpeg libraries from, but no longer ship). The portable ZIP no longer carries the two bundled
package archives at its top level; Python built them while packaging. The old notice document and
its evidence files are kept in `historical/python-release-notices/`.

With the Python tree (0.4.2, before release): the Python reference app (`src/sylvia_gm`), its
tests, the vector and fixture generators, `pyproject.toml` and `uv.lock`; the Python release
scripts and the scripts they used (`scripts/release`, `scripts/qa`, `build_owner_sidecar.py`,
`provision_ffmpeg_lgpl.py`, `stage_dictation_natives.sh` and `ct2_import_lib.sh`, which read the
speech files out of the uv environment), each replaced by an `xtask` command
([xtask/README.md](../../xtask/README.md)). The speech files now come from the same pinned wheels,
downloaded and hash-checked by `cargo xtask dictation-natives`. The FFmpeg build recipe
(`src-tauri/scripts/codec-build`) ships, unchanged, inside `DICTATION-CODEC-SOURCE.zip`
(`recipes/`). Tag `v0.4.1` and the git history keep everything removed.
