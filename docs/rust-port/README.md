# Sylvia GM in Rust

Sylvia GM was ported from Python to Rust for 0.4.2. This folder holds how Sylvia's Rust code is
changed and checked, and the record of the port. The Python source left the repository before
0.4.2 shipped: tag `v0.4.1` (`c19eee455b35679703a574a4db51767d32f1af1b`) keeps it and the vector
generators. Nothing that builds, checks or releases Sylvia GM needs Python.

- **What defines correct behaviour:** Sylvia's own tests, and 0.4.1's recorded behaviour as the
  compatibility net: the comparison sessions (`comparison-tool.md`) and the vectors recorded
  from 0.4.1, which stay in the repository. Saves, rules and dice behave as in 0.4.1 except where
  `differences.md` says otherwise.
- **The architecture clean-up (#624 to #636)** replaced the port's copies of Python internals
  with standard Rust libraries and named the remaining modules for what Sylvia does.
  `third-party-ports.md` lists what is still translated from another project, and why.
- **Reference interpreters of the recordings.** 0.4.1 ran CPython 3.12.11 with SQLite 3.49.1 on
  Windows; on Linux the comparison reference is Ubuntu 24.04's CPython 3.12.3 with SQLite 3.45.1
  (the shipped AppImage bundled CPython 3.12.13; the two agree where checked). The Rust build
  bundles SQLite 3.54.1 on both platforms and opens databases written by either.

The sections from "Lanes" to "Where Python and Rust differ" describe how the port was organised
and are kept as its record; the lanes and the rewrite manager have finished. The full plan is in
the deliverable `Sylvia-GM/Rust Rewrite/Rewrite plan.md`.

## Rules for changing Sylvia's Rust code

1. **A change players or authors could notice is a reviewed difference.** It goes in
   `differences.md` with its reason and its test, in the pull request that makes it. Nothing
   differs from 0.4.1 silently.
2. **Text the model or the player reads is data.** Prompts, tool names, tool descriptions, tool
   schemas and error messages are kept byte for byte unless a change is agreed. Long texts live
   in data files that Rust loads. A reworded error changes model behaviour and breaks prompt
   caching.
3. **Bytes that are hashed or stored must match exactly.** Use `sylvia_base::json` for every JSON
   encoding, never `serde_json::to_string`. "Parses to the same value" is not enough.
4. **Prove it with tests of what Sylvia does.** Library code gets unit or vector tests; owner
   commands keep their comparison sessions valid. A session that must change is re-recorded under
   the procedure in `comparison-tool.md`, with its reviewed diff in the pull request.
5. **Prefer a maintained crate to a translation.** Do not copy another project's internals to
   reproduce an accident of its implementation. Where Sylvia must keep another project's exact
   results (hashed archive bytes, distances, seeded dice), the translation gets a row in
   `third-party-ports.md` with its licence.
6. **New dependencies go in the workspace `Cargo.toml`** in the pull request that needs them,
   with one line on why, and `cargo xtask notices write` is rerun on current main before merge.
   One library per job across the workspace.
7. **`unsafe` only where Sylvia calls the operating system or a native library directly**, as
   listed under the port's rule 9 below, and only with the coordinator's approval for that module.

## Lanes (the port, finished)

Five lanes, one worker thread each. A lane owns its crates and its ledger file. Nobody edits
another lane's crate; ask that lane's worker or the manager.

| Lane | Crates | Python it retires | Ledger |
| --- | --- | --- | --- |
| 1. Formats and content | `sylvia-domain`, content modules of `sylvia-app` | `domain`, `state`, `campaign`, `planning`, `builder`, content and library services | `ledger/lane-1-formats-and-content.md` |
| 2. Game engine | `sylvia-engine`, mechanics modules of `sylvia-app` | `runtime`, `ruleset`, `spatial`, `dice.py`, mechanics-facing services | `ledger/lane-2-game-engine.md` |
| 3. Storage and authority | `sylvia-store`, lifecycle modules of `sylvia-app` | `infrastructure`, `application/authority.py`, lifecycle services | `ledger/lane-3-storage-and-authority.md` |
| 4. Providers and agents | `sylvia-provider`, `sylvia-agent` | `provider`, `config`, `session`, `tools`, `agent`, character chat | `ledger/lane-4-providers-and-agents.md` |
| 5. Owner, clients and release | `sylvia-owner`, `sylvia-compare` upkeep | `interfaces`, desktop update, package root, packaging | `ledger/lane-5-owner-clients-and-release.md` |

Dependencies run one way: `sylvia-base` ← `sylvia-domain` ← `sylvia-engine` ← `sylvia-store`
← `sylvia-app` ← `sylvia-agent` ← `sylvia-owner`; `sylvia-provider` depends on `sylvia-base`
and `sylvia-domain` only. `sylvia-app` has one module per Python service file, and the ledger
row names the lane that owns it.

### Command handlers

Python's command handlers are `interfaces/commands/<topic>.py`: thin functions that read the
request's parameters and call a service. The Rust handlers mirror them one to one in
`crates/sylvia-owner/src/commands/<topic>.rs` and take the owner's dispatch context, which
lives in `sylvia-owner` and holds a handle to each service (the store, the provider
resolver, the session loop, the storage root).

- A lower crate cannot name a type from `sylvia-owner`, so service crates do not export
  command handlers. They export **typed service operations** (the Rust counterparts of the
  Python functions a handler calls) and the handle type the dispatch context holds.
- Lane 5 owns the handler files, the parameter parsing with Python's exact messages, and the
  dispatch. When a lane lands a service operation it tells the manager which commands that
  makes answerable.
- The one shared area: the lane that ports a service **may** add the handler for its own
  command in `crates/sylvia-owner/src/commands/<topic>.rs` in the same pull request, touching
  only that handler, its status in `commands/table.rs` and its tick in `commands.md`. Say so in
  the pull request; lane 5 is told and may adjust it afterwards.

`src-tauri` (the desktop shell) stays outside the Cargo workspace until lane 5 moves
packaging off PyInstaller. The release scripts pin its own lock file and target folder.

## The port's rules (record)

These governed the port until 0.4.2; the rules above replace them.

1. **Port behaviour as it is.** No redesign, no new features, no clean-ups that change
   behaviour. Restructure only where Python's shape cannot be expressed in Rust.
2. **A Python bug is ported, then reported.** Tell the manager. If a fix is agreed, the
   difference goes in `differences.md` with its reason and its test. Nothing differs silently.
3. **Text the model or the player reads is data.** Prompts, tool names, tool descriptions,
   tool schemas and error messages are copied from the snapshot byte for byte. Long texts go
   in data files that Rust loads; short messages are string literals copied exactly. Never
   reword one. A reworded error changes model behaviour and breaks prompt caching.
4. **Bytes that are hashed or stored must match exactly.** Use `sylvia_base::json` for
   every JSON encoding, never `serde_json::to_string`. `sites/json-encodings.md` names the
   options for each Python call. "Parses to the same value" is not enough.
5. **Prove it against Python.** Library code gets reference vectors generated from the
   snapshot (see `crates/sylvia-base/tests/vectors` for the pattern). Owner commands get a
   comparison session (see `comparison-tool.md`). A port without one of the two is not done.
6. **Every pull request says** which ledger rows it retires, which commands it ticks in
   `commands.md`, which rows it ticks in `sites/`, and which vectors or sessions now pass.
   Once it is open, do not rebase it or push to it unless the manager sends it back. The
   manager resolves conflicts with the moving branch at merge time.
7. **New dependencies go in the workspace `Cargo.toml`** in the pull request that needs them,
   with one line on why. One library per job across the workspace.
8. **Python was reference tooling only.** The generator scripts that read the snapshot to write
   vectors were Python and lived beside their output; they left with the Python source (tag
   `v0.4.1` keeps them). Nothing the product, its tests or its checks run may call Python.
9. **`unsafe` only where Python itself calls the operating system directly**, and only with the
   manager's approval for that module. The code goes in one named module per platform with
   `#![allow(unsafe_code)]` scoped to it. Each foreign call is wrapped in a small safe function
   with a `SAFETY:` comment, and has a test on the platform it runs on. Everything else stays
   under the workspace's `unsafe_code = "deny"`. Windows calls use `windows-sys` 0.61 (the
   desktop shell's version); Linux calls use `rustix`. Approved so far:
   `sylvia-store/src/safe_file/windows.rs` (`GetDriveTypeW`, `SetFileInformationByHandle`
   with `FileDispositionInfo`, and `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING |
   MOVEFILE_WRITE_THROUGH`), mirroring `infrastructure/safe_file.py`'s ctypes calls;
   `sylvia-provider/src/config/protection/windows.rs` (`CryptProtectData`,
   `CryptUnprotectData`, `LocalFree`), mirroring `config/_credential_protection.py`'s DPAPI calls;
   and `sylvia-provider/src/config/host_browser/windows.rs` (`ShellExecuteW` with no verb,
   parameters or folder, `SW_SHOWNORMAL`), mirroring `os.startfile` as `webbrowser` calls it. It
   only ever receives a shipped preset's setup address.
   `sylvia-owner/src/desktop_update/windows.rs` (`GetDiskFreeSpaceExW` for
   `shutil.disk_usage`; the process barrier's `GetProcessId`, `GetProcessTimes` and
   `WaitForSingleObject` on handles adopted into `OwnedHandle` only after they verify;
   `SetHandleInformation` clearing inheritance on the helper's standard and adopted handles;
   `TaskDialogIndirect` found at run time with `LoadLibraryExW` and `GetProcAddress`, never
   freed, plus `SendMessageW` for the dialog's fixed messages), mirroring `desktop_update`'s
   ctypes calls; and `sylvia-base/src/winreg.rs` (`RegOpenKeyExW`, `RegQueryValueExW`,
   `RegCloseKey`; read-only, HKCU, closed on drop), CPython's `winreg.QueryValueEx` with
   `Reg2Py`'s string rules, shared by the desktop update and the HTTP client's proxy read.
   Native libraries the Python build ships, loaded so that results are theirs (each behind
   sylvia-owner's `dictation` feature, Windows only, loaded by full path with
   `LoadLibraryExW(..., LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)`,
   never freed, each `GetProcAddress` cast to its typed function pointer beside its lookup with
   the C prototype quoted; listed with file hashes in `third-party-ports.md`):
   `sylvia-owner/src/dictation/swresample/windows.rs` (libswresample 6.x as PyAV uses it:
   `swresample_version` gate, `swr_alloc_set_opts2`, `swr_init`, `swr_get_out_samples`,
   `swr_convert`, `swr_free` on an owned context, a `#[repr(C)]` `AVChannelLayout` with size and
   alignment assertions) and `sylvia-owner/src/dictation/openblas/windows.rs` (NumPy's
   scipy-openblas: `scipy_openblas_get_config64_` version gate, `scipy_cblas_sgemm64_`,
   `scipy_cblas_sgemv64_`; no thread-count call, the library reads `OMP_NUM_THREADS` itself
   as it does under Python), and `sylvia-owner/src/dictation/ctranslate2/windows.rs` (the one
   `LoadLibraryExW` of the shipped `ctranslate2.dll`, no `GetProcAddress`: the owner links it
   delay-loaded, and loading it first by full path is how the delay-load finds it in a packaged
   build's `resources
ative`; requested by the 0.4.2 coordinator for #611).
   `sylvia-provider/src/runtime_process/linux.rs`: one `CommandExt::pre_exec` closure for the
   account runtimes' children (Claude Code, Codex), mirroring `_dies_with_owner`'s
   `prctl(PR_SET_PDEATHSIG, SIGKILL)` through rustix's safe
   `process::set_parent_process_death_signal`, then Python's `os.getppid() != owner` race check
   (the child ends before exec). The closure allocates nothing and is async-signal-safe. Every
   such child is started from one long-lived spawner thread, because the signal follows the
   starting thread.

## Concurrency

One model for the whole port; do not introduce another without the manager.

- One tokio runtime in the owner, for provider streams, child processes, the command loop
  and timers.
- SQLite runs on one dedicated thread that owns the connection and takes requests over a
  channel. That keeps the single-writer behaviour the Python store relies on.
- `sylvia-domain` and `sylvia-engine` are synchronous and have no runtime dependency, so
  tools and SylviaBench can call them directly.
- Python's worker threads become tasks. Python's locks become ownership by one task, or a
  `tokio::sync::Mutex` held across an await only when Python held the lock across the same
  work.

## Where Python and Rust differ without telling you (the port's traps)

The lists in `sites/` give every occurrence by lane. A row's Done cell names the vector or
session that proves it. Otherwise it says why no proof is needed:
- `retired` when the code holding the site is retired;
- `not reached: <reason>` when the site is in kept code that no live path reaches;
- `not needed: <reason>` when the site is reached but has no observable effect.

The traps behind them:

| Trap | Python | Rust | What to do |
| --- | --- | --- | --- |
| Float text | `repr`: `1e+16`, `1e-05`, half-to-even on ties | `Display`: `10000000000000000`, half-up | `json::float_repr` |
| Integer versus float | `1` and `1.0` are different and encode differently | same in `serde_json`, lost by `as f64` | keep `Json` numbers as they arrive |
| Big integers | unlimited | 64-bit | `json::loads` refuses them; see `differences.md` |
| Integer overflow | cannot happen | `+`, `-`, `*` panic in debug builds and wrap in release | on any value from content, the model or the player, use `checked_*` and refuse on overflow with a declared message; never store a clamped value |
| Dict order | insertion order | `HashMap` is random | `JsonMap` (ordered) or `IndexMap`; `BTreeMap` only where Python sorted |
| String length | `len(str)` counts code points | `str::len` counts bytes | `chars().count()` |
| Slicing | by code point | by byte | slice by `char_indices` |
| `str.strip()` | strips `\x1c`–`\x1f` too | `trim` does not | port the exact set where input is untrusted |
| Case and identity | `casefold`, `unicodedata` on Unicode 15.0 | crate tables | pin crates to Unicode 15.0 |
| Regular expressions | lookaround, backreferences, `$` before final newline | `regex` has none of these | `fancy-regex`; test each pattern |
| Sorting | stable; tuples compare element-wise | `sort` is stable, `sort_unstable` is not | `sort_by` with the same key |
| Rounding | `round()` is half-to-even | `f64::round` is half-away-from-zero | port `round` explicitly |
| Float powers | `x ** y` on floats calls the C library's `pow` (the Microsoft runtime on Windows, glibc on Linux), which can differ in the last bit | `f64::powf` calls the same platform `pow`, so it agrees with Python on each platform | port CPython's special cases around `pow` (`float_pow`); where a result depends on `pow`, record reference vectors per platform (`expression_recorded_vectors.<platform>.json`) |
| Integer division | `//` and `%` floor toward negative infinity | `/` and `%` truncate toward zero | `div_euclid` / `rem_euclid`, checking the sign cases |
| Random numbers | `random.Random(seed)`: MT19937, seeded by `init_by_array`, `randrange` by rejection | `rand_mt` is MT19937 | `dice_stream`: CPython's seeding and draws over `rand_mt`; compare whole roll sequences |
| YAML | PyYAML, YAML 1.1 (`yes`, `no`, dates, octal) | YAML 1.2 crates | `sylvia_base::yaml`: libyaml's parser (`libyaml-safer`) with YAML 1.1 typing; `yaml_corpus` reads every shipped file |
| Exceptions | `str(error)` is the message; `ValueError` is caught by the owner | no exceptions | `CodedError` with the same code and message |

## Checks

Run these before opening a pull request, on Linux first (boat.dev) and on Windows for
anything platform-specific.

**Toolchain.** `rust-toolchain.toml` pins Rust 1.100.0 with clippy and rustfmt, so format and
lint give the same verdict on every machine. `rustup` installs it on first use. On Windows,
rustup on this PC resolves a bare version to the GNU toolchain, which cannot build the bundled
SQLite. The MSVC toolchain is already installed on this PC, so in each Windows checkout run
only:

```
rustup override set 1.100.0-x86_64-pc-windows-msvc
```

The override applies to that folder only. Do not run `rustup toolchain install`, `rustup
update` or anything else that changes the shared rustup installation: several sessions share
`~/.cargo/bin`, and on 21 Nov 2026 two concurrent installs broke its proxies for a while. If
a toolchain is missing, ask the manager, who installs it once for everyone. A toolchain change
is its own pull request, with the fixes for any new lints in the same change.

The complete run is `docs/rust-port/check.sh` (`--list` shows its parts; `--share I/N` runs one
of N for a split run on boat.dev). Its core, one step at a time:

```
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build -p sylvia-owner -p sylvia-compare
target/debug/sylvia-compare check --session crates/sylvia-compare/sessions/<name>.session.json \
    --reference crates/sylvia-compare/recordings/<platform>/<name>.recording.json \
    --owner target/debug/sylvia-gm-owner
```

`sylvia-compare check` exits 1 when the Rust owner differs from a session's recording, and
prints where. Every session must pass; a reviewed change re-records the session
(`comparison-tool.md`).

**Large package archives (release build).** `cargo test --workspace` installs only two of the
26 repository archives that carry an SRD Lite runtime. Each takes about 40 s to validate in a
debug build. An ignored test installs the other 24 against 0.4.1's outcomes. Run it before any
pull request that touches package admission (`sylvia-domain::package_archive`,
`sylvia-app::package_library`) or the runtime validator (`sylvia-app::package_runtime`), and
state the result in the pull request:

```
cargo test --release -p sylvia-app --test package_library_vectors -- --ignored
```

No GitHub Actions run for this branch. State in the pull request what you ran and where.

**Dictation (Windows, the `dictation` feature).** `check.sh` never builds the `dictation`
feature or loads its native libraries. Changes to `sylvia-owner/src/dictation` are checked
separately on Windows. Stage the libraries the product ships once, then run the dictation tests
with an absolute path:

```
cargo xtask dictation-natives <empty folder outside the checkout>
powershell -NoProfile -ExecutionPolicy Bypass -File docs/rust-port/tools/sapi_speech.ps1 <speech folder>
export LIBRARY_PATH=<that folder>/ct2-lib SYLVIA_DICTATION_NATIVE_DIR=<that folder>/native
export SYLVIA_DICTATION_MODEL_DIR=<the pinned model, as prepare_model downloads it>
export SYLVIA_DICTATION_SPEECH_DIR=<speech folder>
cargo test -p sylvia-owner --features dictation --test dictation_native
cargo test -p sylvia-owner --features dictation --test dictation_engine
cargo test -p sylvia-owner --features dictation --test dictation_transcribe
cargo test -p sylvia-owner --features dictation --test dictation_recording
cargo test -p sylvia-owner --features dictation --lib dictation -- --include-ignored
cargo clippy -p sylvia-owner --features dictation --all-targets -- -D warnings
```

`dictation_native` runs itself again under `OMP_NUM_THREADS=2` (the desktop's setting for the
speech worker) and `OMP_NUM_THREADS=1`; `dictation_engine`, `dictation_transcribe` and
`dictation_recording` under `OMP_NUM_THREADS=2` with only Windows' own folders on `PATH`, so the
delay-loaded `ctranslate2.dll` must load from the native folder by full path, as in a packaged
build (#611). A release build also transcribes a clip with the shipped owner in its packaged
layouts (`release-build.md`, the dictation check). OpenBLAS reads the variable when it
loads and its threads decide the bits, so do not set `OPENBLAS_NUM_THREADS` in the shell.
`dictation_transcribe` compares whole transcriptions with faster-whisper's, segment by segment,
and the worker's final text; the SAPI clips' hashes are in its vectors, so a different Windows
voice build fails as a clip mismatch. It takes about ten minutes. `dictation_recording` plays the
same speech into the worker's `Recording` as capture blocks and checks its WAV and final text.
`dictation_devices` checked the device-id migration (difference row 38) on a machine's own
microphones: every id the Python worker listed (`SYLVIA_DICTATION_PORTAUDIO_DEVICES`, a list the
0.4.1 tooling wrote outside the checkout) against the cpal list. It needs such a list, so it runs
only where one was kept.
No check opens a microphone: capture itself (a real stream on cpal) is confirmed by hand.

## Files in this folder

| File | What it is |
| --- | --- |
| `ledger/lane-N-*.md` | The port's record: one row per Python file with its Rust target |
| `commands.md` | The 137 owner commands and which the Rust owner answers |
| `comparison-tool.md` | How to record and check sessions, and how to write one |
| `differences.md` | The intended differences from 0.4.1, which the release notes link to |
| `third-party-ports.md` | Third-party code Sylvia translates, with its licence, and the crates that replaced the port's translations |
| `sites/*.md` | Hash, JSON encoding, regex, Unicode, length-limit and YAML call sites by lane |
| `tools/sapi_speech.ps1` | Windows' speech synthesiser reading the dictation tests' clips |
