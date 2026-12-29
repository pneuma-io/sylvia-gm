# Sylvia GM

**Play tabletop RPGs on your PC, with an AI as your Game Master.**

![A fight in Sylvia GM. The battle map is in the middle, with the hero Bram Alder and his ally facing two hounds. The story on the right shows a critical hit for 10 damage.](docs/images/sylvia-fight.png)

*Round 5 of a fight in Last Cart Through, one of the included adventures.*

Move your hero on the map and use buttons for attacks and spells, or just type what you want to do.
Sylvia tells the story and plays everyone else. The app rolls the dice and keeps track of hit
points, spells and gear. Play the included adventures, or make your own rules, worlds and stories.

Sylvia is free and open source, for Windows and Linux. You connect the AI: a Claude or ChatGPT
account, an API key, or a model on your own PC. Online AI services may charge.

**[Download Sylvia](https://github.com/pneuma-io/sylvia-gm/releases)** | [Website](https://pneuma-io.dev/sylvia-gm/) | [Report a bug](https://github.com/pneuma-io/sylvia-gm/issues)

## What you can do

- **Jump straight in.** Pick one of four ready campaigns, each with a party already made.
- **Play by real rules.** The included fantasy rules are 5E-compatible, with 117 spells and fights on a battle map.
- **Pick up where you left off.** Your characters, story and progress are saved.
- **Skip the rules.** Play a story with no stats or dice.

## Make your own game

Sylvia isn't tied to one game. Every campaign is made of three parts, and you can make your own of
each:

- **Rules:** how the game works, from dice and stats to the panels on screen.
- **World:** the places, people and history.
- **Adventure:** the story, its secrets and where it might go.

Tell the Builder what you want, and it helps you write it and checks that it works. You can export
your rules as a file to share. Or give it one sentence, and it writes a whole story campaign with no
rules to learn.

<img src="docs/images/sylvia-mahjong.png" width="480" alt="A Riichi Mahjong table in Sylvia GM: your hand along the bottom, three opponents, and the discarded tiles in the middle.">

*This is Sylvia too. Riichi Mahjong comes included, and it's just another ruleset: no classes, no hit
points, no d20.*

[Technical reference for custom content](docs/reference/content-formats.md)

## Start playing

1. Download Sylvia and open it. Windows may warn you, because the downloads aren't signed yet.
2. Connect your AI in Settings.
3. On Home, pick a ready campaign and press **Start**.

## Install

Sylvia runs on Windows x64 and, from 0.4.1, on x86_64 Linux. Download the files for your system
from the [releases page](https://github.com/pneuma-io/sylvia-gm/releases) and check them against
the release's `SHA256SUMS.txt`. Alpha builds are unsigned.

- **Windows:** run the installer, or extract the whole portable ZIP and open `Sylvia GM.exe`.
- **Linux:** download the `.AppImage` file, make it executable (`chmod +x` on the file), then run
  it. It needs glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 or later) and FUSE 2
  (`libfuse2` on Ubuntu and Debian); without FUSE 2, run it with `--appimage-extract-and-run`.
  Sylvia keeps its data in `~/.local/share/com.pneuma-io.sylvia-gm`, readable only by you. Saved
  API keys are encrypted with a key file in `~/.local/state/sylvia-gm/`; there is no desktop
  keyring support yet. Dictation and in-app updates are not in the Linux app yet: a new version
  is a new AppImage. Sound effects need PulseAudio or PipeWire.

## Choose your AI

Connect a supported hosted provider or an already-running local model server. Manage connections
and model choices in the app's Models settings. Hosted services may charge for usage; local models
depend on your hardware and their ability to follow instructions and use tools.

For ChatGPT account connections, Sylvia requires the supported
[Codex runtime](https://developers.openai.com/codex/cli/) to be installed separately. Available models
and account access depend on your provider; a connection option does not guarantee compatibility
with every account or model. On Linux, Sylvia looks for the `codex` program on its `PATH`. If
Sylvia started from the application menu cannot find a Codex that works in your terminal, start
Sylvia from that terminal, or link `codex` into a folder such as `~/.local/bin`.

The Claude account connection needs no separate install. In Settings > Accounts > Claude, Sylvia
downloads its own copy of Claude Code from Anthropic, unmodified, and keeps that copy, its
settings and its sign-in in Sylvia's own data folder. A Claude Code you already use is never
changed. Sign in there and add a model; the sign-in opens your browser. Usage follows the account
you sign in with; the Anthropic API-key connection stays separate. Automatic setup works on
Windows and Linux. On Linux, Sylvia checks Anthropic's signature on the download with `gpgv`, part
of GnuPG; if it is missing, install GnuPG and try again. See
[how setup works, Anthropic's terms and the current verification limits](docs/research/claude-dedicated-instance-2026-11-12.md),
including headless setup for SylviaBench.

Sylvia keeps one Claude Code process running for each Game Master session, so a turn's steps
do not each wait for Claude Code to start. To start a new process for every step instead, as
before 0.4.1, set the environment variable `SYLVIA_CLAUDE_PROCESS=per-step` before starting
Sylvia.

## Included content

SRD Lite is based on the D&D SRD 5.2.1, with 117 supported spells and a deliberately limited launch
scope. Consumables are outside this Lite release. The bundled version is SRD Lite 0.3.41. An
existing campaign keeps its own version until you choose **Update campaign rules** in Settings >
Campaign data. That update is one-way, so export the campaign first if you might want the earlier
rules back. Severed Lands supplies the included setting and adventures.

Home's **Ready campaigns** previews four existing adventures with complete prepared parties:
A Debt in Iron, Last Cart Through, The Cartographer's Wake and The Rift Awakening.
Start creates an independent campaign without character creation or starting level-ups.
Choose **Customize** to save editable party copies and use the ordinary Campaign Interview.
Provider setup and the Game Master's first response remain separate from local preparation.

Custom content uses three building blocks: Rulesets define mechanics, Campaign Settings define
the world, and Campaign Plans define an adventure. Builder helps you create and refine that content
for use in a compatible campaign.

## Browser access

The Windows package includes `sylvia-gm-owner.exe` beside the desktop application. To host
Sylvia in a browser, open PowerShell in that folder and choose a data directory explicitly:

```powershell
.\sylvia-gm-owner.exe --webui --data-root "D:\Sylvia-browser-data"
```

Open the loopback address printed after the owner is ready. No Python or source checkout is
needed. The host binds to `127.0.0.1` only. Closing a browser tab keeps the host running;
use **Stop local WebUI** in the browser or Ctrl+C in the host terminal to stop it. It ends once the
save it is finishing is done. Wait for the process to exit before reopening the same data directory.
A desktop or another host already using that directory is rejected by the owner's writer lock.

From a source checkout, run the same command through cargo:
`cargo run -p sylvia-owner --bin sylvia-gm-owner -- --webui --data-root "D:\Sylvia-browser-data"`.
On Linux, use that command with a Linux data folder.

For a private user-managed Tailscale HTTPS proxy, choose a fixed loopback port and supply
the exact lowercase HTTPS origin and your access-key file:

```powershell
.\sylvia-gm-owner.exe --webui --data-root "D:\Sylvia-browser-data" --port 8765 --webui-remote-origin https://node.tailnet.ts.net --webui-access-key-file "D:\Private\sylvia-webui-key.txt"
```

The file must contain 43–128 random URL-safe characters. Keep it private. Configure your
private proxy to forward to the printed loopback target while retaining the exact Host and
Origin. This mode requires sign-in, rejects other hosts/origins and disables direct localhost
bootstrap. Sylvia does not configure Tailscale, certificates, access policies or hosting.
Browser dictation and detached panel windows are unavailable in this version.

## Local problem reports

Settings → About lets you describe an app problem or give model feedback, preview the exact JSON
and save it using the normal file chooser. Cancel discards the preview before saving. While Save
is pending, Settings stays open; Close, Escape, backdrop dismissal and Settings tabs cannot hide
the result. The completion message remains when Settings is reopened. If saving cannot be
confirmed, check the chosen file before retrying; discarding a preview does not undo a saved file.
The report stays on your PC;
Sylvia does not upload it. Only the reproduction steps and feedback you enter can contain prose.
Campaigns, saved chats and Full Audit records are excluded. Full Audit remains a separate,
off-by-default developer control in Settings → Admin.

Automatic diagnostics contain fixed action/error categories, generated correlation IDs, version
and numeric platform metadata, counts and timing. They omit messages, stacks, input, prompts,
replies, tool arguments, credentials, personal paths and custom names. When an error used one of
Sylvia's own fixed sentences, the record names that sentence, with `[...]` wherever the error said
something of its own. The owner keeps at most
512 aggregated records for seven days in `diagnostics/runtime.jsonl`. A snapshot is limited to
512 KiB; its temporary atomic replacement has the same limit, for at most 1 MiB total. The
previous journal format is retired during the first successful write. These limits apply only to
the owned diagnostic files, never campaigns or deliberate exports.

Matching events aggregate by minute with counts, first/last occurrence and maximum duration.
One background writer flushes and atomically replaces the snapshot at most once per second;
an interruption can lose the newest unflushed second. The next start labels a previously
unfinished owner run as interrupted, without claiming its cause. Failed writes retry after
30 seconds, retain only the bounded memory buffer and never print a fallback log. An unwritable
disk cannot be pruned; the report marks local diagnostic storage unavailable. App upgrades discard
incompatible journal versions. Export previews are held only in memory and include their storage
status; explicitly saved report files are yours to keep or delete.

Renderer failures use two fixed counters, each capped at 65,535, with one timer and at most one
unresolved local IPC request. They drain no faster than once per second, alternating categories.
The owner validates each delta as an integer from 1 to 65,535, rejecting booleans and malformed
values. While a request is stalled, only the counters change; no event objects or further requests
are queued. Once it settles, pending counts can drain. Counter overflow is discarded. A rejected
or synchronously failed batch has uncertain delivery and is discarded without retry; any new
pending batch waits 30 seconds. A permanently unresolved request holds the lane until it settles
or Sylvia restarts. Pending counts are lost on restart. Renderer timestamps describe owner receipt,
not individual event occurrence. These are best-effort diagnostics, not an exhaustive event log.

## What's next

The next areas of development are:

- **Multiplayer** — shared adventures with other players.
- **SRD Full** — broader rules coverage beyond the Lite release.
- **User experience and interface improvements** — clearer controls, better gameplay panels and smoother everyday use.
- **Sylvia Foundry integration** — access to community-created content from within the app.
- **DM Assistant mode** — support for human Game Masters preparing and running their games.

These are future directions, not features included in the current Alpha. Priorities and release timing will be set as development progresses.

## Build from source

Sylvia is written in Rust: the owner program (`crates/`, built as `sylvia-gm-owner`) holds the
campaigns and talks to the models, and the desktop host (`src-tauri/`) shows the web frontend
(`src-tauri/frontend/`). Playing an existing build does not need any of this. On Linux, one
script sets up a development machine; see [Linux development](docs/operations/linux-development.md).

Install these prerequisites:

- Git, and on Windows Git Bash.
- Rust through [rustup](https://rustup.rs). `rust-toolchain.toml` pins the version; on Windows
  run `rustup override set <that version>-x86_64-pc-windows-msvc` in the checkout once.
- On Windows, Microsoft C++ Build Tools with the **Desktop development with C++** workload and a
  Windows SDK ([Tauri Windows prerequisites](https://v2.tauri.app/start/prerequisites/#windows)).
  On Linux, the libraries in the [Linux release checklist](docs/operations/linux-release-checklist.md#1-the-build-machine).
- The Tauri 2 CLI: `cargo install tauri-cli --version "^2.0.0" --locked`.

Build the owner, then start the desktop app from the checkout:

```bash
git clone https://github.com/pneuma-io/sylvia-gm.git
cd sylvia-gm
cargo build -p sylvia-owner
cd src-tauri
cargo tauri dev
```

A development desktop starts the workspace's owner (`target/debug/sylvia-gm-owner`) and reads
Rulesets and campaigns from the checkout. Release builds are made with
`cargo xtask build-release`, which also builds the owner with its speech runtime and the
installer or AppImage; see [xtask/README.md](xtask/README.md) and
[The Rust release build](docs/rust-port/release-build.md). Nothing in the build, the checks or
the release needs Python.

Keep the checked-in lockfiles: builds use `--locked`, and the release build refuses a checkout
with uncommitted changes.

### Developer tests

[`docs/rust-port/check.sh`](docs/rust-port/check.sh) is the check, in Git Bash on Windows or a
shell on Linux, from the repository root:

```bash
bash docs/rust-port/check.sh
```

It checks formatting and lints, runs the workspace and desktop-host tests, plays every recorded
session against the Rust owner and compares it with the behaviour recorded from 0.4.1, checks
what a release would ship (`cargo xtask check-release source`) and runs the browser and frontend
tests. Those need [Node.js LTS](https://nodejs.org/en/download) and `npm --prefix tests ci`
once. `--part NAME` runs one part and `--share I/N` one of N shares (`--list` shows both). Run it on Windows and on Linux
before a change is merged; a Linux run can go to a cloud sandbox
([Linux development](docs/operations/linux-development.md)). [`docs/rust-port/README.md`](docs/rust-port/README.md)
explains the checks, the comparison sessions and the extra speech-runtime checks on Windows.

For a focused check while working, run the tests of one crate, for example
`cargo test -p sylvia-owner`.

The Python reference the Rust port was compared with left the repository during development of 0.4.2; tag
`v0.4.1` keeps it. Its recorded behaviour stays as the comparison sessions and test vectors.

## Documentation

- [Documentation index](docs/INDEX.md)
- [Builder content reference](docs/reference/content-formats.md)
- [Included content, compatibility and verification status](docs/launch-compatibility.md)
- [Linux development](docs/operations/linux-development.md), and the
  [Windows](docs/operations/windows-release-checklist.md) and
  [Linux](docs/operations/linux-release-checklist.md) release checklists
- [Alpha readiness and remaining release work](docs/plans/alpha-rebuild-readiness-plan.md)
- [Website](https://pneuma-io.dev/sylvia-gm/)

Sylvia GM is open source under the [GNU Affero General Public License version 3 only](LICENSE)
(AGPL-3.0-only), with [one additional permission](SYLVIA-ADDITIONAL-PERMISSIONS.md) under its
section 7 for the Windows dictation libraries; see
[licensing scope and preserved grants](LICENSING-STATUS.md). Included content retains its
[SRD 5.2.1 attribution](rulesets/srd-lite/ATTRIBUTION.md) and
[Severed Lands attribution](campaign-settings/severed-lands/ATTRIBUTION.md).
