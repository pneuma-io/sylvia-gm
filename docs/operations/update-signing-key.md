# The update signing key

From 0.4.2, Sylvia GM on Windows can find, check and install a newer release from inside the app
(Settings, **Application updates**). It installs only a release whose update manifest is signed
by a key the running build trusts. This page covers that key: making it, keeping it, signing a
release with it, and replacing it. The design is in issue #615.

- **The private key** lives in one passphrase-protected file that its owner keeps. It never
  goes into the repository, a release, a sandbox, a log or an agent's hands.
- **The public key** is in `crates/sylvia-owner/trusted-update-keys.json`, the trust list every
  build compiles in. It is public and safe to commit.
- **Each release** publishes two signed manifests,
  `sylvia-gm-<version>-windows-x86_64-installed-update.json` and `...-portable-update.json`.
  An installed copy also reads its own version's manifest before it updates, to keep its
  installer for recovery, so every release from 0.4.2 on is signed, including 0.4.2 itself.

Linux AppImages do not update in the app; a new AppImage replaces the old one.

## Make the key (once, by the key's owner)

1. In PowerShell, in a checkout of the repository (any recent `main`), make a private folder for
   the key and run the command:

   ```powershell
   New-Item -ItemType Directory "$env:USERPROFILE\Sylvia Release Key"
   cargo xtask update-key generate --out "$env:USERPROFILE\Sylvia Release Key\sylvia-update-key.pem"
   ```

   The first run builds the tool, which takes a few minutes. It asks twice for a new passphrase
   of at least 12 characters, which is not shown as you type. Choose a long passphrase you don't
   use anywhere else, and save it in your password manager straight away.

2. It writes the key file, opens it again to check it, and prints three things: the public key,
   the key id (`sylvia-update-` and 16 hex digits) and one **trust-list row**, such as:

   ```
   {"key_id": "sylvia-update-3f9a0c1d2e4b5a69", "public_key": "<64 hex digits>", "added_in": "0.4.2"}
   ```

   Send that row, and only that row, to the release coordinator. It is public. Never send the
   key file or the passphrase.

3. **Back the file up** in two places away from this PC, such as a USB stick kept somewhere safe
   and an attachment in your password manager. Keep the passphrase in the password manager, never
   in a file beside the key. Don't put the key in the repository, the CodexWork folders, cloud
   folders shared with anyone, or a chat.

4. Check that each backup opens:

   ```powershell
   cargo xtask update-key show --key "E:\sylvia-update-key.pem"
   ```

   It asks for the passphrase and prints the same key id and row.

The command refuses to overwrite an existing file and refuses a path inside the checkout.

## Sign a release (each release, by the key's owner)

The release coordinator stages the GitHub release (`cargo xtask public-release stage`, then
`RELEASE-NOTES.md`) in a clean checkout of the release commit, then hands over one command with
the exact checkout and release-folder paths filled in. Run it in PowerShell:

```powershell
cd "<checkout of the release commit>"
cargo xtask public-release sign --output "<release folder>" --key "$env:USERPROFILE\Sylvia Release Key\sylvia-update-key.pem"
```

Before it asks for the passphrase, it prints what it is about to sign: the version, the
installer and the portable ZIP with their sizes and SHA-256, the number of application files in
each, and the oldest version that can update to this one in the app. Type the passphrase. It
then signs, checks both manifests with the updater's own code, and ends with:

```
Signed with sylvia-update-…: wrote sylvia-gm-<version>-windows-x86_64-installed-update.json and sylvia-gm-<version>-windows-x86_64-portable-update.json.
Next: cargo xtask public-release sums --output <release folder>
```

Tell the coordinator it is done; they run `sums` and the remaining checks. If it says the key is
not trusted, the release commit's trust list does not hold this key: stop and tell the
coordinator.

- `--minimum-app-version X.Y.Z` (default `0.4.2`) raises the oldest version that can update in
  the app, when a release cannot be reached from older ones. The coordinator adds it to the
  command when needed.
- To sign again, for example after `RELEASE-NOTES.md` changed, delete both manifests first.
  `public-release verify` refuses a manifest that no longer matches the release's files or notes.

**Fallback, when the owner can't run the command:** an agent runs the same command with
`--passphrase-file <file>`, where the file comes from the T3 secret prompt (`delivery: "file"`),
which the owner fills in. The command reads the file and never prints it; it takes no
passphrase argument or environment variable, because logs and process lists can show those.
Signing only ever runs on the owner's own PC, never in a sandbox.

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
