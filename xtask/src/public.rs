//! Stage the files of one GitHub release from the Windows and Linux release folders.
//!
//!     cargo xtask public-release stage --windows <folder> --linux <folder> \
//!         --dictation-supplement <DICTATION-CODEC-SOURCE.zip> --output <new folder>
//!     cargo xtask public-release sign --output <folder> --key <file> [--passphrase-file <file>]
//!         [--minimum-app-version X.Y.Z]
//!     cargo xtask public-release sums --output <folder>
//!     cargo xtask public-release verify --output <folder>
//!
//! Local staging only: nothing is uploaded, tagged or published. `stage` copies each artifact
//! under its public name (GitHub turns spaces into dots, so none has one), builds the notices ZIP
//! and the source ZIP from this checkout at the release commit, writes INSTALL.md, and starts
//! QUALIFICATION.md and PUBLIC-RELEASE.json with "[TO FILL" where only the qualification can say.
//! RELEASE-NOTES.md is written by hand. `sums` refuses while a text is missing or still has a
//! marker; then it refreshes PUBLIC-RELEASE.json's assets and writes SHA256SUMS.txt (every file
//! but the Linux set) and SHA256SUMS-linux.txt (the Linux set). `verify` checks the finished
//! folder.
//!
//! `sign` (#615), after RELEASE-NOTES.md and before `sums`, writes the two signed in-app update
//! manifests (`sylvia-gm-<v>-windows-x86_64-installed-update.json` and `-portable-update.json`)
//! from the installer's and the portable ZIP's files, with the release key; the key's owner runs
//! it and types the passphrase (docs/operations/update-signing-key.md). They are part of the
//! release set, so `sums` and `verify` refuse a release without them, and `verify` checks that
//! each verifies under the trust list, passes the updater's own checks and matches the files.

use crate::check;
use crate::fail;
use crate::layout::{self, Version};
use crate::natives::CODEC_SOURCE;
use crate::update_key::{self, FIRST_TRUSTED_RELEASE, TRUST_LIST};
use crate::util::{self, error, parse_json, read, read_json, sha256_file, Context, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use sylvia_update_signing::{self as signing, FileRow, ReleaseFacts, TrustedKey, DISTRIBUTIONS};

const DICTATION: &str = "DICTATION-CODEC-SOURCE.zip";
const MARKER: &str = "[TO FILL";
const TEXTS: [&str; 4] = ["RELEASE-NOTES.md", "INSTALL.md", "QUALIFICATION.md", "PUBLIC-RELEASE.json"];
const LINUX_SET: [&str; 4] = ["appimage", "linux-manifest", "linux-unsigned", "linux-notices"];

/// Public name -> kind, for the files this release publishes.
fn public_names(version: &Version, commit: &str) -> BTreeMap<String, &'static str> {
    let v = &version.version;
    let short: String = commit.chars().take(7).collect();
    let mut names: BTreeMap<String, &'static str> = [
        (format!("Sylvia-GM_{}_x64-setup.exe", version.windows_installer()), "installer"),
        (format!("sylvia-gm-{v}-windows-x86_64-portable.zip"), "portable"),
        ("release-manifest.json".to_owned(), "windows-manifest"),
        ("UNSIGNED.txt".to_owned(), "windows-unsigned"),
        (format!("sylvia-gm-{v}-notices.zip"), "notices"),
        (format!("sylvia-gm-{v}-source-{short}.zip"), "source"),
        (DICTATION.to_owned(), "dictation"),
        (format!("sylvia-gm-{v}-linux-x86_64.AppImage"), "appimage"),
        (format!("sylvia-gm-{v}-linux-release-manifest.json"), "linux-manifest"),
        (format!("sylvia-gm-{v}-linux-UNSIGNED.txt"), "linux-unsigned"),
        ("LINUX-BUNDLED-LIBRARIES.txt".to_owned(), "linux-notices"),
        (signing::manifest_name(v, "installed"), "installed-update"),
        (signing::manifest_name(v, "portable"), "portable-update"),
    ]
    .into_iter()
    .collect();
    for text in TEXTS {
        names.insert(text.to_owned(), "text");
    }
    names
}

fn by_kind(names: &BTreeMap<String, &'static str>) -> BTreeMap<&'static str, String> {
    names.iter().map(|(name, kind)| (*kind, name.clone())).collect()
}

fn copy(source: &Path, target: &Path) -> Result<()> {
    if target.exists() {
        fail!("{} already exists", target.file_name().unwrap().to_string_lossy());
    }
    let source = util::regular_file(source, &source.file_name().unwrap().to_string_lossy())?;
    std::fs::copy(&source, target).context(target.display())?;
    if sha256_file(target)? != sha256_file(&source)? {
        fail!("{} changed while it was copied", target.file_name().unwrap().to_string_lossy());
    }
    Ok(())
}

pub fn install_text(version: &Version, names: &BTreeMap<String, &'static str>) -> String {
    let kinds = by_kind(names);
    let v = &version.version;
    format!(
        "# Sylvia GM {v}

Sylvia GM {v} is an unsigned alpha prerelease for Windows x64 and x86_64 Linux.
Check each download against `SHA256SUMS.txt` (Windows files) or `SHA256SUMS-linux.txt`
(the Linux files) before running it.

## Windows

For an installed copy, run `{installer}`. When an earlier Sylvia is installed, the
installer offers **Uninstall before installing**; your campaigns and settings are kept, because
the uninstaller's **Delete the application data** box is unticked by default.

For a portable copy, extract the whole `{portable}` to a writable folder and open
`Sylvia GM.exe`. Keep the programs, the `resources` and `licenses` folders and the other files
together. Campaigns and settings live in the adjacent `isolated-data` folder. Close Sylvia
normally before moving or updating that folder.

## Linux

Download `{appimage}`, make it executable (`chmod +x` on the file), then run it. It
needs glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 or later) and FUSE 2 (`libfuse2`
on Ubuntu and Debian); without FUSE 2, run it with `--appimage-extract-and-run`.

## Existing campaigns

Before installing over an earlier alpha, close Sylvia normally and back up its complete data
folder. Existing campaigns open on the rules version they were created with.

## Notices and source

`{notices}` holds Sylvia GM's licence and the third-party notices. The source of this
build is `{source}`; `{DICTATION}` holds the source of the FFmpeg libraries the Windows
speech runtime uses.
",
        installer = kinds["installer"],
        portable = kinds["portable"],
        appimage = kinds["appimage"],
        notices = kinds["notices"],
        source = kinds["source"],
    )
}

pub fn stage(root: &Path, windows: &Path, linux: &Path, supplement: &Path, output: &Path) -> Result<()> {
    let version = layout::release_version(root)?;
    let win = layout::verify_layout(windows, &layout::WINDOWS, &version)?;
    let lin = layout::verify_layout(linux, &layout::LINUX, &version)?;
    let commit = win["provenance"]["source_commit"].as_str().unwrap_or_default().to_owned();
    if util::sorted(&lin["provenance"]) != util::sorted(&win["provenance"]) {
        fail!("The Windows and Linux builds come from different commits");
    }
    layout::require_clean_tree(root)?;
    if util::git(root, &["rev-parse", "HEAD"])?.trim() != commit {
        fail!("Check out the release commit before staging its source ZIP");
    }
    if sha256_file(supplement)? != CODEC_SOURCE.sha256 {
        fail!("{DICTATION} is not the pinned FFmpeg source supplement");
    }
    let names = public_names(&version, &commit);
    let kinds = by_kind(&names);
    std::fs::create_dir_all(output.parent().unwrap_or(Path::new("."))).context(output.display())?;
    std::fs::create_dir(output).context(output.display())?;
    let artifacts: BTreeMap<String, PathBuf> = win["artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            (
                r["kind"].as_str().unwrap_or_default().to_owned(),
                windows.join(r["name"].as_str().unwrap_or_default()),
            )
        })
        .collect();
    let appimage_name = lin["artifacts"][0]["name"].as_str().unwrap_or_default().to_owned();
    copy(&artifacts["nsis-installer"], &output.join(&kinds["installer"]))?;
    copy(&artifacts["portable-exe-zip"], &output.join(&kinds["portable"]))?;
    copy(&windows.join("release-manifest.json"), &output.join(&kinds["windows-manifest"]))?;
    copy(&windows.join("UNSIGNED.txt"), &output.join(&kinds["windows-unsigned"]))?;
    copy(supplement, &output.join(DICTATION))?;
    copy(&linux.join(&appimage_name), &output.join(&kinds["appimage"]))?;
    copy(&linux.join("release-manifest.json"), &output.join(&kinds["linux-manifest"]))?;
    copy(&linux.join("UNSIGNED.txt"), &output.join(&kinds["linux-unsigned"]))?;
    copy(&linux.join("licenses/LINUX-BUNDLED-LIBRARIES.txt"), &output.join(&kinds["linux-notices"]))?;
    let mut notices = BTreeMap::new();
    notices.insert("LICENSE".to_owned(), read(&windows.join("LICENSE"))?);
    for name in std::iter::once(layout::NOTICES_PATH).chain(layout::companions()) {
        notices.insert(name.to_owned(), read(&windows.join(name))?);
    }
    layout::write_zip(&output.join(&kinds["notices"]), &notices, &BTreeSet::new())?;
    layout::source_zip(root, &output.join(&kinds["source"]))?;
    util::write(&output.join("INSTALL.md"), install_text(&version, &names))?;
    let portable = layout::read_zip(&output.join(&kinds["portable"]))?;
    let identity = parse_json(&portable["BUILD-IDENTITY.json"], "BUILD-IDENTITY.json")?;
    let record = read_json(&root.join("rulesets/srd-lite/package-record.json"))?;
    let source_tree = win["provenance"]["source_tree"].as_str().unwrap_or_default().to_owned();
    let facts = json!({
        "product": "Sylvia GM",
        "version": version.version,
        "tag": version.tag(),
        "channel": version.channel,
        "publication": "public alpha prerelease (GitHub Pre-release)",
        "binary_source": commit,
        "binary_source_tree": source_tree,
        "binary_ruleset_version": record["version"],
        "binary_ruleset_content_sha256": record["content_sha256"],
        "portable_desktop_sha256": identity["desktop_sha256"],
        "owner_sha256": identity["owner_sha256"],
        "appimage_sha256": lin["artifacts"][0]["sha256"],
        "qualification": format!("{MARKER}: the installed and portable checks, and both Ubuntu checks]"),
        "installer_filename_mapping": {
            "built": artifacts["nsis-installer"].file_name().unwrap().to_string_lossy(),
            "public": kinds["installer"],
        },
        "appimage_filename_mapping": {"built": appimage_name, "public": kinds["appimage"]},
        "assets": [],
    });
    util::write(&output.join("PUBLIC-RELEASE.json"), util::pretty_json_ascii(&facts))?;
    util::write(
        &output.join("QUALIFICATION.md"),
        format!(
            "# Sylvia GM {} qualification\n\nExact binary source `{commit}` (tree `{source_tree}`). The bundled Ruleset is SRD Lite {}, content `{}`. The release payload checks (`cargo xtask check-release`) passed on both release folders when they were built.\n\n{MARKER}: installed, portable and Ubuntu results, what was not checked]\n",
            version.version,
            record["version"].as_str().unwrap_or_default(),
            record["content_sha256"].as_str().unwrap_or_default(),
        ),
    )?;
    println!("staged {}; write RELEASE-NOTES.md and fill the markers, then run sums", output.display());
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Signed in-app update manifests (#615)

/// Each distribution and the release file its manifest names.
const UPDATE_ARTIFACTS: [(&str, &str); 2] = [("installed", "installer"), ("portable", "portable")];

/// The application files each distribution installs: the installer's payload as 7-Zip opens it,
/// and the portable ZIP's members.
pub struct Payloads {
    pub installed: BTreeMap<String, Vec<u8>>,
    pub portable: BTreeMap<String, Vec<u8>>,
}

impl Payloads {
    fn read(output: &Path, kinds: &BTreeMap<&str, String>) -> Result<Self> {
        Ok(Self {
            installed: check::installer_payload(&output.join(&kinds["installer"]))?,
            portable: layout::read_zip(&output.join(&kinds["portable"]))?,
        })
    }

    fn of(&self, distribution: &str) -> &BTreeMap<String, Vec<u8>> {
        if distribution == "installed" {
            &self.installed
        } else {
            &self.portable
        }
    }
}

/// RELEASE-NOTES.md, which both manifests carry as the update's notes.
fn release_notes(output: &Path) -> Result<String> {
    let notes = util::read_text(&output.join("RELEASE-NOTES.md"))?;
    if notes.contains(MARKER) {
        fail!("RELEASE-NOTES.md still has a {MARKER} marker");
    }
    if notes.len() > signing::NOTES_LIMIT {
        fail!(
            "RELEASE-NOTES.md has {} bytes; the updater shows at most {}",
            notes.len(),
            signing::NOTES_LIMIT
        );
    }
    Ok(notes)
}

/// Both manifests' `signed` objects, derived from the release folder.
pub fn update_bodies(
    output: &Path,
    kinds: &BTreeMap<&str, String>,
    payloads: &Payloads,
    version: &Version,
    minimum: &str,
) -> Result<Vec<(&'static str, Value)>> {
    let facts = ReleaseFacts {
        version: version.version.clone(),
        channel: version.channel.clone(),
        minimum_app_version: minimum.to_owned(),
        notes: release_notes(output)?,
    };
    let mut bodies = Vec::new();
    for (distribution, kind) in UPDATE_ARTIFACTS {
        let path = output.join(&kinds[kind]);
        let artifact = FileRow {
            path: kinds[kind].clone(),
            size: std::fs::metadata(&path).context(path.display())?.len(),
            sha256: sha256_file(&path)?,
        };
        let files: Vec<FileRow> =
            payloads.of(distribution).iter().map(|(name, raw)| FileRow::of(name, raw)).collect();
        let body = signing::signed_body(&facts, distribution, &artifact, &files).map_err(|e| error(e.0))?;
        bodies.push((distribution, body));
    }
    Ok(bodies)
}

fn updater_error(e: sylvia_base::CodedError) -> util::Error {
    error(format!("the updater refuses it: {} ({})", e.message, e.code))
}

/// The updater's own checks on a signed manifest (`sylvia-owner`'s parser): as this exact
/// release, the copy an installed build keeps for recovery, and as an update from the oldest
/// version it allows.
pub fn updater_accepts(
    raw: &[u8],
    distribution: &str,
    version: &str,
    minimum: &str,
    trusted: &[TrustedKey],
) -> Result<()> {
    use sylvia_owner::desktop_update::manifest as updater;
    let ring =
        updater::KeyRing::new(trusted.iter().map(|key| (key.key_id.clone(), key.public_key)).collect());
    let current = updater::Version::parse_text(version).map_err(updater_error)?;
    let context =
        updater::Context { current: &current, target: signing::TARGET, distribution, keyring: &ring };
    updater::parse_current_recovery_manifest(raw, context).map_err(updater_error)?;
    let oldest = updater::Version::parse_text(minimum).map_err(updater_error)?;
    if oldest > current {
        fail!("the oldest version that may update ({minimum}) is newer than the release ({version})");
    }
    if oldest < current {
        let context =
            updater::Context { current: &oldest, target: signing::TARGET, distribution, keyring: &ring };
        updater::parse_manifest(raw, context).map_err(updater_error)?;
    }
    Ok(())
}

/// The release commit, which `stage` recorded.
fn release_commit(output: &Path) -> Result<String> {
    let facts = read_json(&output.join("PUBLIC-RELEASE.json"))?;
    Ok(facts["binary_source"].as_str().unwrap_or_default().to_owned())
}

/// Signs both manifests with the key in `key_file` and writes them into the release folder.
pub fn sign(
    root: &Path,
    output: &Path,
    key_file: &Path,
    passphrase_file: Option<&Path>,
    minimum: Option<&str>,
) -> Result<()> {
    let version = layout::release_version(root)?;
    let commit = release_commit(output)?;
    layout::require_clean_tree(root)?;
    if util::git(root, &["rev-parse", "HEAD"])?.trim() != commit {
        fail!("Check out the release commit {commit} before signing: its trust list is the one the build carries");
    }
    let trusted = update_key::trust_list(root)?;
    if trusted.is_empty() {
        fail!("{TRUST_LIST} is empty, so this release's build could never verify an in-app update");
    }
    let names = public_names(&version, &commit);
    let kinds = by_kind(&names);
    for distribution in DISTRIBUTIONS {
        let name = signing::manifest_name(&version.version, distribution);
        if output.join(&name).exists() {
            fail!("{name} already exists; delete both update manifests to sign again");
        }
    }
    let minimum = minimum.unwrap_or(FIRST_TRUSTED_RELEASE);
    if !signing::is_plain_version(minimum) {
        fail!("--minimum-app-version must be a plain X.Y.Z version");
    }
    let payloads = Payloads::read(output, &kinds)?;
    let bodies = update_bodies(output, &kinds, &payloads, &version, minimum)?;
    println!("Signing the in-app update manifests of Sylvia GM {}:", version.version);
    for (distribution, body) in &bodies {
        println!(
            "  {distribution}: {} ({} bytes, SHA-256 {}), {} application files",
            kinds[if *distribution == "installed" { "installer" } else { "portable" }],
            body["artifact"]["size"],
            body["artifact"]["sha256"].as_str().unwrap_or_default(),
            body["files"].as_array().map_or(0, Vec::len),
        );
    }
    println!("  oldest version that can update to it in the app: {minimum}");
    let key = update_key::open_key(key_file, passphrase_file, &[root, output])?;
    if !trusted.iter().any(|row| row.key_id == key.key_id()) {
        fail!(
            "The key {} is not in {TRUST_LIST}, so this release's build would refuse its signatures; nothing was written",
            key.key_id()
        );
    }
    let signed = sign_bodies(&bodies, &key, &trusted, &version.version, minimum)?;
    let key_id = key.key_id();
    drop(key);
    for (name, raw) in &signed {
        util::write_new(&output.join(name), raw)?;
    }
    println!("Signed with {key_id}: wrote {} and {}.", signed[0].0, signed[1].0);
    println!("Next: cargo xtask public-release sums --output {}", output.display());
    Ok(())
}

/// Each manifest's public name and signed bytes, each checked by the updater's own parser.
pub fn sign_bodies(
    bodies: &[(&'static str, Value)],
    key: &signing::ReleaseKey,
    trusted: &[TrustedKey],
    version: &str,
    minimum: &str,
) -> Result<Vec<(String, Vec<u8>)>> {
    let mut signed = Vec::new();
    for (distribution, body) in bodies {
        let name = signing::manifest_name(version, distribution);
        let raw = signing::sign_manifest(body, key);
        updater_accepts(&raw, distribution, version, minimum, trusted)
            .map_err(|e| error(format!("{name}: {e}; nothing was written")))?;
        signed.push((name, raw));
    }
    Ok(signed)
}

fn verify_update_manifests(
    root: &Path,
    output: &Path,
    version: &Version,
    names: &BTreeMap<String, &'static str>,
) -> Result<String> {
    let kinds = by_kind(names);
    let payloads = Payloads::read(output, &kinds)?;
    check_update_manifests(output, &kinds, &payloads, version, &update_key::trust_list(root)?)
}

/// The two manifests verify under the trust list, pass the updater's checks, agree on the
/// oldest version, match the release's files and notes, and are signed by a key the owner
/// program carries.
pub fn check_update_manifests(
    output: &Path,
    kinds: &BTreeMap<&str, String>,
    payloads: &Payloads,
    version: &Version,
    trusted: &[TrustedKey],
) -> Result<String> {
    let mut minimum: Option<String> = None;
    let mut opened = Vec::new();
    for distribution in DISTRIBUTIONS {
        let name = signing::manifest_name(&version.version, distribution);
        let raw = read(&output.join(&name))?;
        let (key_id, signed) =
            signing::open_manifest(&raw, trusted).map_err(|e| error(format!("{name}: {}", e.0)))?;
        let oldest = signed["minimum_app_version"].as_str().unwrap_or_default().to_owned();
        if minimum.get_or_insert_with(|| oldest.clone()) != &oldest {
            fail!("The two update manifests allow different oldest versions");
        }
        updater_accepts(&raw, distribution, &version.version, &oldest, trusted)
            .map_err(|e| error(format!("{name}: {e}")))?;
        opened.push((name, key_id, signed));
    }
    let bodies = update_bodies(output, kinds, payloads, version, minimum.as_deref().unwrap_or_default())?;
    for ((name, key_id, signed), (distribution, body)) in opened.iter().zip(&bodies) {
        if signed != body {
            fail!("{name} does not match the release's files or RELEASE-NOTES.md; delete both manifests and sign again");
        }
        let key = trusted.iter().find(|row| row.key_id == *key_id).expect("opened under a trusted key");
        let owner = &payloads.of(distribution)[layout::PORTABLE_OWNER];
        if !check::contains(owner, hex::encode(key.public_key).as_bytes()) {
            fail!("{name} is signed by {key_id}, which the release's {distribution} owner program does not carry");
        }
    }
    Ok(format!("signed by {}", opened[0].1))
}

fn public_files(root: &Path, output: &Path) -> Result<BTreeMap<String, &'static str>> {
    let version = layout::release_version(root)?;
    let facts = read_json(&output.join("PUBLIC-RELEASE.json"))?;
    let names = public_names(&version, facts["binary_source"].as_str().unwrap_or_default());
    let mut present = BTreeSet::new();
    for entry in std::fs::read_dir(output).context(output.display())? {
        let path = entry.context(output.display())?.path();
        if path.is_file() {
            present.insert(path.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    present.remove("SHA256SUMS.txt");
    present.remove("SHA256SUMS-linux.txt");
    let unsigned: Vec<&String> = names
        .iter()
        .filter(|(name, kind)| kind.ends_with("-update") && !present.contains(*name))
        .map(|(name, _)| name)
        .collect();
    if !unsigned.is_empty() {
        fail!(
            "The signed update manifests are missing ({unsigned:?}): run `cargo xtask public-release sign` \
             (docs/operations/update-signing-key.md)"
        );
    }
    let expected: BTreeSet<String> = names.keys().cloned().collect();
    if present != expected {
        let odd: Vec<&String> = present.symmetric_difference(&expected).collect();
        fail!("Files differ from the release set: {odd:?}");
    }
    Ok(names)
}

pub fn sums(root: &Path, output: &Path) -> Result<()> {
    let missing: Vec<&str> = TEXTS.iter().copied().filter(|t| !output.join(t).is_file()).collect();
    if !missing.is_empty() {
        fail!("Write {} first", missing.join(", "));
    }
    let names = public_files(root, output)?;
    for text in TEXTS {
        if String::from_utf8_lossy(&read(&output.join(text))?).contains(MARKER) {
            fail!("{text} still has a {MARKER} marker");
        }
    }
    let mut facts = read_json(&output.join("PUBLIC-RELEASE.json"))?;
    let mut ordered: Vec<String> = names.keys().filter(|n| *n != "PUBLIC-RELEASE.json").cloned().collect();
    util::sort_casefold(&mut ordered);
    let mut assets = Vec::new();
    for name in &ordered {
        let path = output.join(name);
        assets.push(json!({
            "name": name,
            "size_bytes": std::fs::metadata(&path).context(path.display())?.len(),
            "sha256": sha256_file(&path)?,
        }));
    }
    facts["assets"] = Value::Array(assets);
    util::write(&output.join("PUBLIC-RELEASE.json"), util::pretty_json_ascii(&facts))?;
    let mut linux: Vec<String> = names
        .iter()
        .filter(|(_, kind)| LINUX_SET.contains(kind) && **kind != "linux-notices")
        .map(|(name, _)| name.clone())
        .collect();
    linux.push("LINUX-BUNDLED-LIBRARIES.txt".into());
    let windows: Vec<String> = names.keys().filter(|n| !linux.contains(n)).cloned().collect();
    util::write(&output.join("SHA256SUMS.txt"), layout::checksums(output, &windows)?)?;
    util::write(&output.join("SHA256SUMS-linux.txt"), layout::checksums(output, &linux)?)?;
    println!(
        "wrote PUBLIC-RELEASE.json assets, SHA256SUMS.txt ({}) and SHA256SUMS-linux.txt ({})",
        windows.len(),
        linux.len()
    );
    verify(root, output)
}

pub fn verify(root: &Path, output: &Path) -> Result<()> {
    let names = public_files(root, output)?;
    let facts = read_json(&output.join("PUBLIC-RELEASE.json"))?;
    let assets: BTreeMap<String, Value> = facts["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| (row["name"].as_str().unwrap_or_default().to_owned(), row.clone()))
        .collect();
    let expected: BTreeSet<String> = names.keys().filter(|n| *n != "PUBLIC-RELEASE.json").cloned().collect();
    if assets.keys().cloned().collect::<BTreeSet<_>>() != expected {
        fail!("PUBLIC-RELEASE.json's assets are not the release's files");
    }
    for (name, row) in &assets {
        let path = output.join(name);
        let size = std::fs::metadata(&path).context(path.display())?.len();
        if row["size_bytes"] != json!(size) || row["sha256"] != json!(sha256_file(&path)?) {
            fail!("{name} does not match PUBLIC-RELEASE.json");
        }
    }
    let linux: Vec<String> =
        names.iter().filter(|(_, kind)| LINUX_SET.contains(kind)).map(|(name, _)| name.clone()).collect();
    let windows: Vec<String> = names.keys().filter(|n| !linux.contains(n)).cloned().collect();
    if read(&output.join("SHA256SUMS.txt"))? != layout::checksums(output, &windows)?
        || read(&output.join("SHA256SUMS-linux.txt"))? != layout::checksums(output, &linux)?
    {
        fail!("The SHA256SUMS files do not match");
    }
    let version = layout::release_version(root)?;
    if facts["version"] != json!(version.version)
        || facts["tag"] != json!(version.tag())
        || names.keys().any(|name| name.contains(' '))
    {
        fail!("The release's version, tag or file names are wrong");
    }
    let signer = verify_update_manifests(root, output, &version, &names)?;
    println!("verified {} files of {}; update manifests {signer}", names.len(), version.tag());
    Ok(())
}

pub fn main(root: &Path, arguments: &[String]) -> i32 {
    let usage = "usage: cargo xtask public-release stage|sign|sums|verify --output DIR \
[--windows DIR --linux DIR --dictation-supplement ZIP] \
[--key FILE [--passphrase-file FILE] [--minimum-app-version X.Y.Z]]";
    let mut action = None;
    let (mut output, mut windows, mut linux, mut supplement) = (None, None, None, None);
    let (mut key, mut passphrase_file, mut minimum) = (None, None, None);
    let mut iter = arguments.iter();
    while let Some(argument) = iter.next() {
        match argument.as_str() {
            "--output" => output = iter.next().map(PathBuf::from),
            "--windows" => windows = iter.next().map(PathBuf::from),
            "--linux" => linux = iter.next().map(PathBuf::from),
            "--dictation-supplement" => supplement = iter.next().map(PathBuf::from),
            "--key" => key = iter.next().map(PathBuf::from),
            "--passphrase-file" => passphrase_file = iter.next().map(PathBuf::from),
            "--minimum-app-version" => minimum = iter.next().cloned(),
            "stage" | "sign" | "sums" | "verify" if action.is_none() => action = Some(argument.clone()),
            _ => {
                eprintln!("{usage}");
                return 2;
            }
        }
    }
    let (Some(action), Some(output)) = (action, output) else {
        eprintln!("{usage}");
        return 2;
    };
    let output = util::absolute(&output);
    let result = match action.as_str() {
        "stage" => match (windows, linux, supplement) {
            (Some(w), Some(l), Some(s)) => stage(root, &util::absolute(&w), &util::absolute(&l), &s, &output),
            _ => Err(error("stage needs --windows, --linux and --dictation-supplement")),
        },
        "sign" => match key {
            Some(key) => sign(root, &output, &key, passphrase_file.as_deref(), minimum.as_deref()),
            None => Err(error("sign needs --key")),
        },
        "sums" => sums(root, &output),
        _ => verify(root, &output),
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("public release: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_names_have_no_spaces_and_install_text_names_them() {
        let version = Version::new("0.4.2", "alpha");
        let names = public_names(&version, &"c".repeat(40));
        assert_eq!(names.len(), 17);
        assert!(names.keys().all(|n| !n.contains(' ')));
        assert!(names.contains_key("sylvia-gm-0.4.2-source-ccccccc.zip"));
        assert_eq!(names["sylvia-gm-0.4.2-windows-x86_64-installed-update.json"], "installed-update");
        assert_eq!(names["sylvia-gm-0.4.2-windows-x86_64-portable-update.json"], "portable-update");
        let text = install_text(&version, &names);
        assert!(text.contains("run `Sylvia-GM_0.4.2_x64-setup.exe`"));
        assert!(text.contains("`sylvia-gm-0.4.2-linux-x86_64.AppImage`"));
    }

    fn files(names: &[&str], owner: &[u8]) -> BTreeMap<String, Vec<u8>> {
        names
            .iter()
            .map(|name| {
                let raw = match *name {
                    "sylvia-gm-owner.exe" => owner.to_vec(),
                    "sylvia-portable.json" => layout::PORTABLE_MARKER_BYTES.to_vec(),
                    other => format!("bytes of {other}").into_bytes(),
                };
                ((*name).to_owned(), raw)
            })
            .collect()
    }

    /// The application files the updater requires of each distribution, and one more.
    fn payloads(owner: &[u8]) -> Payloads {
        let mut installed = vec!["sylvia-gm.exe", "sylvia-gm-owner.exe", "resources/webui/app.js"];
        let licenses: Vec<String> = LEGAL_FILES
            .iter()
            .map(|name| format!("licenses/{name}"))
            .chain(
                ["SRD-5.2.1.md", "Severed-Lands.md", "dependency-notices.txt"]
                    .map(|n| format!("licenses/{n}")),
            )
            .collect();
        installed.extend(licenses.iter().map(String::as_str));
        let mut portable = vec![
            "Sylvia GM.exe",
            "sylvia-gm-owner.exe",
            "sylvia-portable.json",
            "README-PORTABLE.txt",
            "SRD-Lite.sylvia-gm-package",
            "Severed-Lands.sylvia-gm-package",
            "ENTRY-HASHES.json",
            "BUILD-IDENTITY.json",
            "SOURCE-INPUTS.json",
        ];
        portable.extend(LEGAL_FILES);
        portable.extend(licenses.iter().map(String::as_str));
        // The resources folder every Rust build ships, in both layouts.
        let resources = sylvia_owner::desktop_update::manifest::SHIPPED_RESOURCES;
        installed.extend(resources);
        portable.extend(resources);
        Payloads { installed: files(&installed, owner), portable: files(&portable, owner) }
    }

    use crate::layout::LEGAL_FILES;
    use signing::ReleaseKey;

    struct Staged {
        folder: util::TempDir,
        version: Version,
        kinds: BTreeMap<&'static str, String>,
    }

    fn staged() -> Staged {
        let folder = util::TempDir::new("xtask-signed-").unwrap();
        let version = Version::new("0.4.3", "alpha");
        let kinds = by_kind(&public_names(&version, &"c".repeat(40)));
        std::fs::write(folder.path().join("RELEASE-NOTES.md"), "# Sylvia GM 0.4.3\n\nNotes.\n").unwrap();
        std::fs::write(folder.path().join(&kinds["installer"]), b"installer bytes").unwrap();
        std::fs::write(folder.path().join(&kinds["portable"]), b"portable bytes").unwrap();
        Staged { folder, version, kinds }
    }

    fn sign_into(
        staged: &Staged,
        payloads: &Payloads,
        key: &ReleaseKey,
        trusted: &[TrustedKey],
        minimum: &str,
    ) -> Result<()> {
        let bodies = update_bodies(staged.folder.path(), &staged.kinds, payloads, &staged.version, minimum)?;
        for (name, raw) in sign_bodies(&bodies, key, trusted, &staged.version.version, minimum)? {
            std::fs::write(staged.folder.path().join(name), raw).unwrap();
        }
        Ok(())
    }

    fn check(staged: &Staged, payloads: &Payloads, trusted: &[TrustedKey]) -> Result<String> {
        check_update_manifests(staged.folder.path(), &staged.kinds, payloads, &staged.version, trusted)
    }

    /// A release signed with a test key (made here, never the real one) verifies; changed notes,
    /// files, keys and owners are refused.
    #[test]
    fn a_signed_release_verifies_and_changes_are_refused() {
        let key = ReleaseKey::from_seed([3; 32]);
        let trusted = [key.trusted("0.4.2")];
        let carrying = format!("..{}..", hex::encode(key.public_key())).into_bytes();
        let payloads = payloads(&carrying);
        let staged = staged();
        sign_into(&staged, &payloads, &key, &trusted, "0.4.2").unwrap();
        assert_eq!(check(&staged, &payloads, &trusted).unwrap(), format!("signed by {}", key.key_id()));

        // Notes or files changed after signing.
        let notes = staged.folder.path().join("RELEASE-NOTES.md");
        std::fs::write(&notes, "# Sylvia GM 0.4.3\n\nOther notes.\n").unwrap();
        assert!(check(&staged, &payloads, &trusted).unwrap_err().0.contains("does not match"));
        std::fs::write(&notes, "# Sylvia GM 0.4.3\n\nNotes.\n").unwrap();
        let mut changed = self::payloads(&carrying);
        changed.portable.insert("resources/extra.txt".into(), b"extra".to_vec());
        assert!(check(&staged, &changed, &trusted).unwrap_err().0.contains("does not match"));
        std::fs::write(staged.folder.path().join(&staged.kinds["installer"]), b"other installer").unwrap();
        assert!(check(&staged, &payloads, &trusted).unwrap_err().0.contains("does not match"));
        std::fs::write(staged.folder.path().join(&staged.kinds["installer"]), b"installer bytes").unwrap();
        check(&staged, &payloads, &trusted).unwrap();

        // A release whose owner program does not carry the key, and a trust list without it.
        let bare = self::payloads(b"no key here");
        let unkeyed = self::staged();
        sign_into(&unkeyed, &bare, &key, &trusted, "0.4.2").unwrap();
        assert!(check(&unkeyed, &bare, &trusted).unwrap_err().0.contains("does not carry"));
        let other = [ReleaseKey::from_seed([4; 32]).trusted("0.4.2")];
        assert!(check(&staged, &payloads, &other).unwrap_err().0.contains("does not hold"));

        // A manifest changed after signing.
        let name = signing::manifest_name("0.4.3", "portable");
        let path = staged.folder.path().join(&name);
        let original = std::fs::read(&path).unwrap();
        let tampered = String::from_utf8(original.clone()).unwrap().replace("\"0.4.2\"", "\"0.4.1\"");
        std::fs::write(&path, tampered).unwrap();
        assert!(check(&staged, &payloads, &trusted).unwrap_err().0.contains("does not verify"));
        std::fs::write(&path, original).unwrap();
        check(&staged, &payloads, &trusted).unwrap();
    }

    #[test]
    fn signing_refuses_an_untrusted_key_and_a_newer_minimum() {
        let key = ReleaseKey::from_seed([5; 32]);
        let carrying = hex::encode(key.public_key()).into_bytes();
        let payloads = payloads(&carrying);
        let staged = staged();
        let stranger = [ReleaseKey::from_seed([6; 32]).trusted("0.4.2")];
        let refused = sign_into(&staged, &payloads, &key, &stranger, "0.4.2").unwrap_err();
        assert!(
            refused.0.contains("invalid_signature") && refused.0.contains("nothing was written"),
            "{refused}"
        );
        let trusted = [key.trusted("0.4.2")];
        let newer = sign_into(&staged, &payloads, &key, &trusted, "0.5.0").unwrap_err();
        assert!(
            newer.0.contains("bootstrap_required") || newer.0.contains("newer than the release"),
            "{newer}"
        );
        // The updater's own refusals reach the signer: a portable payload without its marker.
        let mut unmarked = self::payloads(&carrying);
        unmarked.portable.remove("sylvia-portable.json");
        assert!(sign_into(&staged, &unmarked, &key, &trusted, "0.4.2")
            .unwrap_err()
            .0
            .contains("updater refuses"));
        // The same version and a downgrade are never offered as updates.
        sign_into(&staged, &payloads, &key, &trusted, "0.4.3").unwrap();
    }

    /// Signs a real staged release folder with a throwaway test key and runs the updater's checks
    /// on the result, without writing anything: `SYLVIA_RELEASE_FOLDER=<folder> cargo test -p
    /// xtask -- --ignored signs_a_real_release_folder`. Needs 7-Zip.
    #[test]
    #[ignore = "needs a staged release folder in SYLVIA_RELEASE_FOLDER"]
    fn signs_a_real_release_folder() {
        let folder = PathBuf::from(std::env::var_os("SYLVIA_RELEASE_FOLDER").expect("SYLVIA_RELEASE_FOLDER"));
        let facts = read_json(&folder.join("PUBLIC-RELEASE.json")).unwrap();
        let version = Version::new(facts["version"].as_str().unwrap(), facts["channel"].as_str().unwrap());
        let kinds = by_kind(&public_names(&version, facts["binary_source"].as_str().unwrap()));
        let payloads = Payloads::read(&folder, &kinds).unwrap();
        let key = ReleaseKey::generate().unwrap();
        let trusted = [key.trusted(&version.version)];
        let bodies = update_bodies(&folder, &kinds, &payloads, &version, &version.version).unwrap();
        let signed = sign_bodies(&bodies, &key, &trusted, &version.version, &version.version).unwrap();
        for ((name, raw), (distribution, body)) in signed.iter().zip(&bodies) {
            let (_, opened) = signing::open_manifest(raw, &trusted).unwrap();
            assert_eq!(&opened, body);
            println!(
                "{name}: {distribution}, {} files, {} bytes",
                body["files"].as_array().unwrap().len(),
                raw.len()
            );
        }
        // A copy unpacked from this portable ZIP is a valid starting point for an update: the
        // updater's check of the live copy's own inventory accepts it.
        let copy = util::TempDir::new("xtask-real-portable-").unwrap();
        for (name, raw) in &payloads.portable {
            let path = copy.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, raw).unwrap();
        }
        let resolved = std::fs::canonicalize(copy.path()).unwrap();
        let text = resolved.to_string_lossy().to_string();
        let live = PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text));
        let rows = sylvia_owner::desktop_update::replacement::inventory(&live).unwrap();
        println!("the unpacked portable copy's inventory: {} files", rows.len());
    }
}
