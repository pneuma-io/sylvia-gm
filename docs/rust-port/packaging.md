# Packaging the Rust owner

How a release build ships the Rust owner and the files it reads. 0.4.1 shipped a PyInstaller
one-file Python owner that carried its data inside the program. From 0.4.2 the desktop ships the
Rust `sylvia-gm-owner` beside a staged `resources` folder.

## The one build step

Tauri's `beforeBuildCommand` (`xtask/src/stage.rs`):

```
cargo xtask stage-owner
```

It writes two things, both ignored by git:

- `src-tauri/binaries/sylvia-gm-owner-<target triple>[.exe]`: `cargo build --release --locked
  -p sylvia-owner --bin sylvia-gm-owner --target <triple>`, with `--features dictation` on
  Windows. Tauri's `externalBin` installs it as `sylvia-gm-owner[.exe]` beside the desktop
  program.
- `src-tauri/owner-resources/`: the files the owner reads, at their repository paths, plus the
  marker file `sylvia-gm-resources.json` (format 1, the sorted file list). `tauri.conf.json` maps
  it to `resources`.

The target triple is `TAURI_ENV_TARGET_TRIPLE`, else `rustc`'s host. `CARGO_TARGET_DIR` is
honoured. The build passes `--remap-path-prefix` for the repository, `CARGO_HOME` and
`RUSTUP_HOME` (through `CARGO_ENCODED_RUSTFLAGS`, so paths with spaces stay whole), so no folder
on the build machine is compiled into the program.

Windows also needs, for the speech runtime, the MSVC Build Tools. The stage runs
`cargo xtask dictation-natives` (`xtask/src/natives.rs`), which recovers the project's LGPL
FFmpeg from the pinned public v0.3.0-alpha.2 release, takes the other six files from the pinned
CPython 3.12 Windows wheels 0.4.1 shipped (NumPy, CTranslate2, ONNX Runtime, faster-whisper's
Silero VAD), checks every SHA-256, and makes the ct2 import libraries the build links against
(`LIBRARY_PATH`) with MSVC's `dumpbin` and `lib`. Its downloads stay in `.owner-build/downloads`
(or `SYLVIA_DICTATION_DOWNLOADS`) for later builds. Linux builds without dictation, as 0.4.1 did.

## What `resources/` holds

| Path | From | Read by |
| --- | --- | --- |
| `rulesets/srd-lite/...`, `rulesets/riichi-mahjong/...`, `campaign-settings/severed-lands/...`, `app-data/campaign/*.json`, `app-data/portraits/*` | `src-tauri/sidecar-data-files.json` (the Builder skill documents in it are compiled in and not staged) | the owner's bundled packages (`util::bundled_root`) |
| `campaign-plans/...` | `bundled_plan_files`: the catalogue, each listed Plan, its Setting snapshot, contribution and declared Character Files | the bundled Campaign Plans |
| `config/config.yaml` | the repository's shipped defaults | `sylvia-provider`'s `default_config_path` |
| `webui/...` | `src-tauri/webui-data-files.json` | `sylvia-gm-owner --webui` |
| `native/...` (Windows) | the eight speech libraries | `dictation::speech::SpeechRuntime::natives` |
| `sylvia-gm-resources.json` | written by the stage | the marker |

A bundled package gains or loses a file only together with its line in
`src-tauri/sidecar-data-files.json`: `every_file_of_a_bundled_package_is_declared_and_no_other` in
`xtask/src/stage.rs` fails on a file the installed app would lack, and on one no package reads.

## Where it is installed, and how the owner finds it

`sylvia_base::resources::packaged_root` looks, in order:

1. the folder `SYLVIA_GM_RESOURCE_ROOT` names, which must hold the marker;
2. `resources` beside the running program: Windows, where Tauri installs resources next to the
   program, and the portable folder, which must keep the same layout;
3. `../lib/<any>/resources`: the Linux AppImage, where Tauri puts resources in
   `usr/lib/<product>` and the programs in `usr/bin`.

A folder counts only if it holds `sylvia-gm-resources.json`. Without one, a development build
reads the source checkout, and a release build expects `resources` beside the program (so a
missing stage fails with missing files there, and no checkout path is compiled in).

The desktop starts `sylvia-gm-owner` from its own folder with no arguments, and starts the
speech worker with a cleared environment. Neither needs a variable: the owner finds its
resources by the marker.

## Launch modes of the shipped owner

| Command | Runs |
| --- | --- |
| `sylvia-gm-owner` | the owner protocol on stdin, which the desktop starts |
| `sylvia-gm-owner --webui --data-root <folder> [...]` | the browser WebUI (`webui::cli`), as the README documents |
| `--desktop-update-helper`, `--desktop-update-identity` | the update helper and identity line |
| `--dictation-worker <model folder>` | the speech worker |
| `--ruleset-test-worker`, `claude-settings` | the Ruleset test worker and headless Claude Code set-up |

The workspace also builds a `sylvia-gm` binary with the same WebUI command line, for the
comparison sessions. Releases don't ship it: in the AppImage its name would collide with the
desktop program's.

## Development builds

A development desktop build starts the workspace's Rust owner (`target/debug/sylvia-gm-owner`;
build it with `cargo build -p sylvia-owner`), and its speech worker is that owner's
`--dictation-worker`. `SYLVIA_GM_OWNER_EXECUTABLE` names another owner program. There is no
Python owner to select any more.
