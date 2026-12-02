# Linux development

Linux is a development and test platform for Sylvia GM and, from 0.4.1, a platform players can
install it on. This page is for a developer or agent starting on a new Linux machine. The Linux
app for players is an AppImage, built as described in the
[Linux release checklist](linux-release-checklist.md); the [README](../../README.md#install)
says how a player starts it. The Windows release build, the installer
and the updater stay on Windows; see [What stays on Windows](#what-stays-on-windows).

## What you need

- Linux on x86_64 with apt. Tested on Ubuntu 24.04; the setup script warns on anything else
  and continues. (Release AppImages are built on Ubuntu 22.04; see the release checklist.)
- A normal user account. Tools are installed for that user. Installing apt packages needs
  sudo without a password prompt, or an administrator to run the commands the script prints.
- The checkout on ext4, xfs or btrfs. The saved-file checks refuse other filesystems, including
  network mounts, tmpfs and Windows drives mounted into Linux. Move the checkout if it is
  elsewhere.
- Disk: a complete run's Rust builds (the workspace, three feature builds of the owner and the
  desktop host) need about 25 GB. The script warns below 40 GB free and `--full-run` refuses to
  start below 25 GB.
- Memory: the script warns below 8 GB.

No Python is needed, for the checks or for anything else.

## Set up with one command

From the checkout:

```bash
scripts/setup_linux_dev.sh
```

It checks each requirement first and skips whatever is already in place, so it is safe to run
again. It then verifies the result with a short smoke test (fetch the locked crates, start
headless Chromium once) and prints the commands for the next steps. The pinned Node.js version,
and every address the script downloads from, are declared at the top of the script; the Rust
toolchain is the one `rust-toolchain.toml` pins.

| What | Where |
|---|---|
| git, curl, ca-certificates, xz-utils, build-essential, pkg-config and the WebKitGTK/GTK `-dev` packages the desktop host builds against, if missing | System, with `sudo apt-get install --no-install-recommends` |
| rustup, unless cargo and rustup are on `PATH` | `~/.cargo`, after checking `rustup-init` against its published SHA-256 |
| The pinned Rust toolchain with clippy and rustfmt | rustup's toolchain folder |
| Node.js, unless a new enough Node.js is on `PATH` | `~/.local/share/sylvia-gm-dev`, after checking the archive against the official SHA-256 list |
| The locked Playwright package | `tests/node_modules` (`npm ci`) |
| Chromium for Playwright | Playwright's browser cache in your home |
| Chromium's system libraries, if it cannot start | System, with `sudo` and `playwright install-deps chromium` |

The script never edits shell profiles, git configuration or credentials. When it uses a tool
folder that is not on your `PATH`, it prints the `export PATH=...` line to run in each new shell.

Other modes:

- `--check` changes nothing and prints one line per requirement, `OK` or `MISSING` with what to
  do. It exits non-zero if anything is missing.
- `--dry-run` prints the steps the default mode would take on this machine, without doing them.
- `--full-run` sets up, then runs the complete check run and prints its time and result.

One test, `crates/sylvia-provider/tests/audit_claude_publisher.rs`, also checks a published
Claude Code binary when one is there (`SYLVIA_TEST_CLAUDE_CODE`, else `~/.local/bin/claude`),
and passes without checking it otherwise. The script reports it but does not install it.

## Run the checks

In the checkout, after the `export PATH=...` line if the script printed one:

```bash
# One crate, or one of its test files, or one test by name.
cargo test -p sylvia-domain
cargo test -p sylvia-app --test ready_campaign_vectors

# The complete run: lint, the release inputs, every test, the comparison and browser
# sessions, the desktop host's tests and the frontend tests.
docs/rust-port/check.sh

# One part of it (--list shows the parts).
docs/rust-port/check.sh --part frontend
```

Each part prints `== <part>: passed` or `FAILED` with its time, and the run ends with `PASS` or
`FAIL: <parts>`. [Run the checks](local-checks-and-release.md#run-the-checks) says what to record.

## Split a complete run across machines

`docs/rust-port/check.sh --share I/N` runs only the parts of share `I` of `N`; every part belongs
to exactly one share, balanced by its rough time (`check.sh --list N` shows the split). The run
passed when all `N` shares passed:

1. Prepare one machine with `scripts/setup_linux_dev.sh`, at the commit to be checked, or start
   `N` copies of a saved image and run the script on each.
2. On copy `I`, run `docs/rust-port/check.sh --share I/N` (or
   `scripts/setup_linux_dev.sh --full-run --machine-share I/N`, which also keeps the log in
   `<checkout>-checks/`).
3. Record each share's last line.

The Pneuma IO Rulebook's boat.dev procedure runs exactly this, one sandbox a share. Each share
builds what its parts need, so a share takes at least one workspace build.

On a machine copied from a saved image, the copied disk can be handed out from a
network-backed layer until it has been copied in full; the saved-file checks refuse such a file
system, so wait until the service reports the disk complete.

## What is excluded on Linux

Windows-only tests (`#[cfg(windows)]`: DPAPI, the registry, the desktop update's installer, the
desktop host's owner-shutdown tests, the dictation runtime) are not compiled on Linux. They run in
the Windows complete run; see the [Windows release checklist](windows-release-checklist.md).

## Provider keys on shared or rented machines

The checks need no provider keys. When you run Sylvia itself against a real provider on a machine
you share or rent, pass the key as an environment variable instead of saving it in Settings.
Sylvia reads `SYLVIA_GM_PROVIDERS__<PROVIDER_ID>__API_KEY` (the provider's settings ID in capital
letters, for example `SYLVIA_GM_PROVIDERS__OPENROUTER__API_KEY`), and the environment value takes
precedence over a saved key. The mapping is in `crates/sylvia-provider/src/config/env.rs`.

If you do save a key on Linux, it is protected with a per-user key file kept outside the data
folder. The [architecture contract](../architecture/alpha-architecture-contract.md#131-shared-session-substrate)
describes that protection and its limits: it guards a settings file copied on its own, not a copy
of the whole home folder from an unencrypted disk or another program running as the same user.

The desktop app keeps its data in `~/.local/share/com.pneuma-io.sylvia-gm`. It creates that
folder, and any missing folder above it such as `~/.local/share`, readable by its owner only
(mode 700); a folder that already exists keeps its access. When the app is used through the
browser host, the page describes key storage for the system the owner program runs on, not the
system the browser runs on, because that is where the keys are kept.

## What stays on Windows

Windows remains the platform for the Windows release build, the installer, the updater, the
Windows installed-app checks and the Windows-only test cases. Before each release, work through
the [Windows release checklist](windows-release-checklist.md) and the
[Linux release checklist](linux-release-checklist.md).
