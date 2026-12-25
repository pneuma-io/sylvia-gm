# How Sylvia is checked before release

CI means repeatable checks of a change. Sylvia runs them locally, on this machine or on Linux
sandboxes; there is no GitHub Actions workflow, and a push or PR starts nothing. This guide
explains the commands. The [Development Process](quality-preserving-development-process.md)
remains policy. No check needs Python.

A branch is a work version. A PR asks for review; a merge combines its changes into
`main`. Check the branch, then check the combined source before building a release.
Record the exact checked commit so the build can use those same bytes.

## Choose the work that needs checking

| Check | When to use it |
|---|---|
| Focused | Test the changed behavior at its owning boundary: one crate, one test file or one test. |
| Part | One part of the complete run that covers the change (`docs/rust-port/check.sh --part NAME`). |
| Complete | Every part, for combined-source qualification and before a release. |

The parts are listed in [`docs/rust-port/check.sh`](../rust-port/check.sh) (`--list` prints them):
lint, the release inputs, each crate's tests, the desktop update's fault vectors, the desktop
host's tests, the comparison sessions (the Rust owner against the recorded 0.4.1 behaviour), the
browser sessions and the frontend tests. A change to frontend files needs the `frontend` and
`browser` parts; a change to an owner command needs its crate's tests and the `sessions` part;
documentation-only changes need none.

A failing test file doesn't stop the ones after it. The script goes on to the end and lists every
test file that failed, with its part, above the last line. When one failure is expected, read the
list for others. Running `cargo test` yourself stops at the first failing file: add
`--no-fail-fast` to see them all.

Some tests run on one platform only (`#[cfg(windows)]` or `#[cfg(target_os = "linux")]`). They
are not compiled elsewhere, so a complete run on each platform is what covers them: Windows
(DPAPI, the registry, the installer and update helper, the desktop host's owner-shutdown tests)
and Linux (the safe-file checks on Linux file systems, the AppImage checks).

## Run the checks

In Git Bash in the checkout, on Windows with the pinned MSVC toolchain
(`rustup override set <version>-x86_64-pc-windows-msvc` once), with Node.js on `PATH` and the
locked Playwright installed once with `npm ci --prefix tests --ignore-scripts`:

```bash
# One crate, one of its test files, or one test by name.
cargo test -p sylvia-app
cargo test -p sylvia-app --test ready_campaign_vectors
cargo test -p sylvia-app --test ready_campaign_vectors -- some_test_name

# One part, or several.
docs/rust-port/check.sh --part frontend browser

# The complete run.
docs/rust-port/check.sh
```

A few checks need something the machine provides:

- Node.js and `tests/node_modules` (Playwright), for the `browser` and `frontend` parts; they
  fail without them. On Windows the browser tests use the installed Microsoft Edge.
- A published Claude Code binary, for one case of
  `crates/sylvia-provider/tests/audit_claude_publisher.rs`: set `SYLVIA_TEST_CLAUDE_CODE` to the
  executable's path, or install it at `~/.local/bin/claude.exe` (`~/.local/bin/claude` on
  Linux). Without it the case passes without checking it.
- The MSVC Build Tools on Windows (C code in the crates), and on Linux build-essential,
  pkg-config and the WebKitGTK/GTK `-dev` packages ([Linux development](linux-development.md)).

Three frontend tests also need the Rust host: `frontend_campaign_rules_update.browser.cjs` and
the two "real host EOF envelope" cases of `frontend_settings_layout.browser.cjs`. Run on their own
they skip; the `browser` part runs them against the host (the `campaign-rules-update` and
`webui-owner-eof` sessions).

The dictation feature's own tests need the pinned speech libraries and model; they are run by
hand on Windows ([docs/rust-port/README.md](../rust-port/README.md), Dictation), and a Windows
release build transcribes a clip with the shipped owner.

For authority-document edits, also run `bash scripts/check-docs-index.sh --worktree`.
[`docs/testing/feature-map.json`](../testing/feature-map.json) links each mapped player feature to
its contract sections.

## Run the checks on Linux

Linux runs the same `check.sh`. [Linux development](linux-development.md) covers setting up a
machine with `scripts/setup_linux_dev.sh`. A complete run can be split across several machines
with `--share I/N` ([Split a complete run across
machines](linux-development.md#split-a-complete-run-across-machines)); the run passed when every
share passed. Windows remains the platform for the Windows release build and for installer and
updater qualification; the Linux AppImage is built and checked on Linux with the
[Linux release checklist](linux-release-checklist.md).

## Read and retain the result

Use a clean committed head for final qualification. Record its commit, where it ran, the command,
each part's result line and time, the last line (`PASS` or `FAIL: ...`), and the checks not run
in the PR. The `sessions` part prints how many sessions matched their recordings; any difference
fails the part.

Timing-sensitive tests should synchronize on events or use controlled clocks. A test that fails
under load and passes alone is still a defect to record, with its reproduction; rerun it alone
before treating it as a product fault.

## From checked source to a release

After the selected PRs are combined, qualify that exact source and build its Windows installer
and portable package ([Windows release checklist](windows-release-checklist.md)) and its Linux
AppImage ([Linux release checklist](linux-release-checklist.md)) from that same commit, with
`cargo xtask build-release` ([xtask/README.md](../../xtask/README.md)). Retain source, owner and
artifact identities and required notices.

Scripted tests cover deterministic behavior. Real-provider replies, packaged builds and native
interaction on each system have separate acceptance checks: for Windows in the
[Development Process](quality-preserving-development-process.md#5-installed-app-verification),
and for Linux in the [installed-application pass](linux-release-checklist.md#5-installed-application-pass).
Use the selected test environment and data, record actual outcomes and remaining gaps, and obtain
owner release approval. Source checks and a PR merge do not grant release approval.

## Versions, tags and channel

- A release version is plain `X.Y.Z`, for example `0.4.2`. Its tag is `vX.Y.Z`, and its files
  use the same version, such as `sylvia-gm-0.4.2-windows-x86_64-portable.zip`.
- The release channel is declared in code, not read from the version: `RELEASE_CHANNEL` in
  `src-tauri/src/lib.rs` and in `crates/sylvia-owner/src/desktop_update/manifest.rs`. Both say
  `alpha` today. `cargo xtask check-release source` fails if they differ.
- While the channel is `alpha`, mark the GitHub release as a Pre-release. The updater treats a
  plain tag marked Pre-release as part of the alpha channel, and an unmarked one as stable.
- The Windows installer version equals the release version.
- The earlier form `X.Y.Z-alpha.N` is still accepted so that past releases such as
  `0.4.0-alpha.1` stay valid. For that form only, the installer version is `X.Y.Z-N`.
- Change the version in every pinned place together: `Cargo.toml` (`[workspace.package]`),
  `Cargo.lock`, `config/config.yaml`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock` and
  `src-tauri/tauri.conf.json` ([release-build.md](../rust-port/release-build.md#version)).
