# Windows release checklist

From 0.4.2 the release ships the Rust desktop host and the Rust owner; nothing Python ships. The
Linux app has its own [Linux release checklist](linux-release-checklist.md). The commands, the
release layout and what each check covers are in
[The Rust release build](../rust-port/release-build.md); this page is the order to do them in.
Work through it on Windows 11 x64 for each release candidate, from the clean committed source
selected for the release.

## 1. Checks on the release commit

Run [`docs/rust-port/check.sh`](../rust-port/check.sh) in Git Bash on Windows, and on Linux
(boat.dev). It formats, lints and tests the workspace, plays the recorded sessions, runs the
browser tests and the release source checks. Record its result lines.

## 2. Prerequisites

- Rust: `rust-toolchain.toml` pins the version; on Windows run
  `rustup override set <version>-x86_64-pc-windows-msvc` in the checkout once.
- Microsoft C++ Build Tools with **Desktop development with C++** and a Windows SDK
  ([Tauri Windows prerequisites](https://v2.tauri.app/start/prerequisites/#windows)).
- The Tauri 2 CLI (`cargo install tauri-cli --version "^2.0.0" --locked`).
- Git Bash, for `docs/rust-port/check.sh`. The owner stage (`cargo xtask stage-owner`) downloads
  the speech runtime's eight files from their pinned sources once and checks their hashes
  ([packaging](../rust-port/packaging.md)); no Python is needed.
- The pinned speech model's folder (`MODEL_FOLDER`), for the dictation checks
  ([release-build.md](../rust-port/release-build.md)); it does not ship.
- 7-Zip, so the release check can open the installer and compare its payload.
- The external list of private names (`EXTERNAL_FILE`), kept outside public source.
- The release commit's trust list (`crates/sylvia-owner/trusted-update-keys.json`) holds the
  release key; the build refuses an empty one. The release is signed at step 5, on the key
  owner's PC ([The update signing key](update-signing-key.md)).

## 3. Release build

In an x64 Visual Studio Developer PowerShell, in a clean checkout of the selected commit:

```powershell
git status --short          # must print nothing; the build refuses a dirty tree
git rev-parse HEAD          # record this commit
cargo xtask build-release windows --output ..\release-windows --forbidden-name-file EXTERNAL_FILE --dictation-model MODEL_FOLDER
```

It runs the source checks, builds the owner and stages its resources (Tauri's
`beforeBuildCommand`), builds the NSIS installer, assembles the portable ZIP and the release
folder, and runs `cargo xtask check-release windows` over it, including the two dictation checks. Any failed check fails the build. The
qualification fields stay `pending`; the installed-app evidence goes in `QUALIFICATION.md`.

## 4. Installed-application pass

Never install a candidate on a machine whose own Sylvia is in use: the installer upgrades it. Use
the Windows test VM. Follow
[Installed-app verification](quality-preserving-development-process.md#5-installed-app-verification):
install the exact installer and start the portable copy, check About, open a ready campaign and
play a turn, enable Admin Full Audit before the first tested action, and cover what the active
plan selects (the Friday list in [`test-audit/lane-5.md`](../rust-port/test-audit/lane-5.md)).
Check dictation by hand on the installed build: the speech runtime loads from
`resources\native` beside the owner.

## 5. Stage the GitHub release

With the Linux release folder from the [Linux checklist](linux-release-checklist.md) beside the
Windows one, in the clean checkout of the same commit:

```powershell
cargo xtask public-release stage --windows ..\release-windows --linux ..\release-linux --dictation-supplement DICTATION-CODEC-SOURCE.zip --output ..\public
```

Write `RELEASE-NOTES.md` and fill the `[TO FILL` markers in `QUALIFICATION.md` and
`PUBLIC-RELEASE.json` from the installed passes.

Then sign the in-app update manifests, in the same checkout on the key owner's PC. Build the tool
first (`cargo build -p xtask`), ask for the passphrase with the T3 secret prompt
(`delivery: "file"`), which the owner fills in, and run
([The update signing key](update-signing-key.md#sign-a-release-each-release)):

```powershell
cargo xtask public-release sign --output ..\public --key "$env:USERPROFILE\Sylvia Release Key\sylvia-update-key.pem" --passphrase-file "<the secret prompt's file>"
```

Without `--passphrase-file`, the owner runs it and types the passphrase.

It writes `sylvia-gm-<version>-windows-x86_64-installed-update.json` and `...-portable-update.json`.
Then run `cargo xtask public-release sums --output ..\public`. It refuses a release without both
signed manifests, and its `verify` checks them with the updater's own code against the release's
files.

## 6. Publish

Publishing needs the owner's release approval. Create the GitHub release with the plain tag
`v<version>` at the build commit and tick **Pre-release** (`gh release create ... --prerelease`)
while the channel in code is `alpha`: the updater treats an unmarked plain tag as stable, and alpha
builds ignore it. Upload as a draft first and check the asset list and sizes; after publishing,
download every file without signing in and check it against `SHA256SUMS.txt` and
`SHA256SUMS-linux.txt`.

## 7. Record

Record the checked commit, the `check.sh` result lines on both platforms, the release folders'
`release-manifest.json`, the check output of the build, the installed-app outcomes and remaining
gaps, and the owner's release approval. Source checks and a merge do not grant it.
