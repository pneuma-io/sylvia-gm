# The update signing key

From 0.4.2, Sylvia GM on Windows can find, check and install a newer release from inside the app
(Settings, **Application updates**). It installs only a release whose update manifest is signed
by a key the running build trusts. This page covers that key: making it, keeping it, signing a
release with it, and replacing it. The design is in issue #615.

- **The private key** lives in one passphrase-protected file on the key owner's PC. It never
  goes into the repository, a release, a sandbox or a log, and no agent ever sees it or its
  passphrase: the passphrase reaches the commands through the T3 secret prompt, or the owner
  types it.
- **The public key** is in `crates/sylvia-owner/trusted-update-keys.json`, the trust list every
  build compiles in. It is public and safe to commit.
- **Each release** publishes two signed manifests,
  `sylvia-gm-<version>-windows-x86_64-installed-update.json` and `...-portable-update.json`.
  An installed copy also reads its own version's manifest before it updates, to keep its
  installer for recovery, so every release from 0.4.2 on is signed, including 0.4.2 itself.

Linux AppImages do not update in the app; a new AppImage replaces the old one.

## Make the key (once)

By default an agent runs the command on the key owner's PC, and the owner types the passphrase
into a T3 secret prompt. Neither the agent nor the conversation ever sees the passphrase.

1. **The agent asks for the passphrase** with the T3 secret prompt (`request_secret`,
   `delivery: "file"`). The owner chooses a passphrase of at least 12 characters that they don't
   use anywhere else, types it into the prompt, and saves it in their password manager straight
   away. The prompt hands the agent only the path of a one-use file holding it.

2. **The agent makes the key**, in PowerShell, in a checkout of the repository (any recent `main`):

   ```powershell
   New-Item -ItemType Directory -Force "$env:USERPROFILE\Sylvia Release Key"
   cargo xtask update-key generate --out "$env:USERPROFILE\Sylvia Release Key\sylvia-update-key.pem" --passphrase-file "<the secret prompt's file>"
   ```

   The first run builds the tool, which takes a few minutes. The command reads the passphrase
   file once (one trailing newline is removed), refuses a passphrase under 12 characters, and
   never prints it. There is no second entry to compare with a file, so it opens the key file it
   wrote again with the same passphrase, and deletes it if that fails. It refuses an `--out` that
   already exists, and a key file or passphrase file inside the checkout.

3. **It prints three things:** the public key, the key id (`sylvia-update-` and 16 hex digits)
   and one **trust-list row**, such as:

   ```
   {"key_id": "sylvia-update-3f9a0c1d2e4b5a69", "public_key": "<64 hex digits>", "added_in": "0.4.2"}
   ```

   The row goes to the release coordinator for the trust list. It is public. The key file and
   the passphrase are never sent anywhere.

4. **The owner backs the file up** in two places away from this PC, such as a USB stick kept
   somewhere safe and an attachment in their password manager. The passphrase stays in the
   password manager, never in a file beside the key. The key never goes in the repository, the
   CodexWork folders, a cloud folder shared with anyone, or a chat.

5. **Check that each backup opens**, with the passphrase through the secret prompt again, or typed
   by the owner:

   ```powershell
   cargo xtask update-key show --key "E:\sylvia-update-key.pem" --passphrase-file "<the secret prompt's file>"
   ```

   It prints the same key id and row.

**Manual option:** the owner can run the same command without `--passphrase-file`. It then asks
for the passphrase twice at the terminal, without showing it.

## Sign a release (each release)

The release coordinator stages the GitHub release (`cargo xtask public-release stage`, then
`RELEASE-NOTES.md`) in a clean checkout of the release commit on the key owner's PC, builds the
tool first (`cargo build -p xtask`), and asks for the passphrase with the T3 secret prompt, as
above. Then it runs, in PowerShell:

```powershell
cd "<checkout of the release commit>"
cargo xtask public-release sign --output "<release folder>" --key "$env:USERPROFILE\Sylvia Release Key\sylvia-update-key.pem" --passphrase-file "<the secret prompt's file>"
```

It prints what it is about to sign: the version, the installer and the portable ZIP with their
sizes and SHA-256, the number of application files in each, and the oldest version that can
update to this one in the app. Then it signs, checks both manifests with the updater's own code,
and ends with:

```
Signed with sylvia-update-…: wrote sylvia-gm-<version>-windows-x86_64-installed-update.json and sylvia-gm-<version>-windows-x86_64-portable-update.json.
Next: cargo xtask public-release sums --output <release folder>
```

Then `sums` and the remaining checks follow. If it says the key is not trusted, the release
commit's trust list does not hold this key: stop and tell the release coordinator.

- `--minimum-app-version X.Y.Z` (default `0.4.2`) raises the oldest version that can update in
  the app, when a release cannot be reached from older ones.
- To sign again, for example after `RELEASE-NOTES.md` changed, delete both manifests first.
  `public-release verify` refuses a manifest that no longer matches the release's files or notes.

**Manual option:** the owner runs the same command without `--passphrase-file` and types the
passphrase when asked.

The commands take the passphrase only from the secret prompt's file or the terminal, never from
an argument or an environment variable, because logs and process lists can show those. Making
the key and signing only ever run on the owner's own PC, never in a sandbox.

## What the release checks do

- `cargo xtask check-release source` (and `check.sh`): the trust list is well formed, and each
  key id is the one derived from its key. An empty list passes here.
- `cargo xtask check-release windows` (and so `build-release windows`): fails while the trust
  list is empty, and checks that the owner program carries every trusted key.
- `cargo xtask public-release sums` and `verify`, and `check-release public <folder>`: fail when
  either signed manifest is missing. Each manifest must verify under the trust list, pass the
  updater's own checks (as the release itself and as an update from the oldest allowed version),
  match the installer's or the portable ZIP's files and `RELEASE-NOTES.md`, and be signed by a
  key the owner program carries.

## If the key is lost

Players keep everything they have. A build can only update in the app to releases signed by a
key it trusts, so builds that trust only the lost key update by a manual install from then on.
Make a new key, add it to the trust list, and ship the next release; players install it
manually once, and in-app updates work again from that release.

## If the key or passphrase leaks

Tell the release coordinator at once. There is no way to revoke a key that has shipped: anyone
holding it could sign an update that builds trusting it accept, until players install a build
that no longer trusts it. Make a new key, ship a release that trusts only the new key (signed
with the old key, so builds can still reach it), and tell players to update now. Say what
happened in the release notes.

## Replacing a key (rotation)

1. Make a new key and add its row to the trust list, keeping the old row.
2. Release N trusts both and is signed with the old key.
3. From release N+1, sign with the new key. Builds from N on trust it.
4. A later release removes the old row.

The trust list holds at most eight keys. Each manifest names the key that signed it.

## For maintainers

- The key file is an encrypted PKCS#8 PEM (`ENCRYPTED PRIVATE KEY`: PBES2 with scrypt N = 2^14,
  r = 8, p = 1, and AES-256-CBC), so OpenSSL also reads it (`openssl pkey -in FILE`).
- The signature is Ed25519 over the canonical JSON of the manifest's `signed` object, the
  scheme the updater (`crates/sylvia-owner/src/desktop_update/manifest.rs`) verifies.
- The signing code is `crates/sylvia-update-signing`, used by `cargo xtask` and the owner's
  tests only. The shipped owner never contains it; `check.sh`'s lint part refuses a shipped
  graph that does.
- Tests make their own throwaway keys. `SYLVIA_RELEASE_FOLDER=<staged folder> cargo test -p xtask
  -- --ignored signs_a_real_release_folder` signs a real staged release with a throwaway key and
  runs the updater's checks, writing nothing.
