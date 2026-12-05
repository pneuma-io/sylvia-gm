//! A signed in-app update from start to finish (#615): a 0.4.2 portable copy in the Rust layout
//! finds 0.4.3 in a local release index, verifies its signed manifest, downloads and verifies the
//! ZIP, extracts it, takes the data checkpoint and replaces its files, and the result passes the
//! inventory check the next update starts from. The releases are signed the way
//! `cargo xtask public-release sign` signs them (`sylvia-update-signing`), with a key made inside
//! the test; no real key is involved. The refusals cover a bad signature, an untrusted key, a
//! manifest changed after signing, a changed download, a downgrade, an empty trust list and a
//! portable payload that is incomplete or reaches outside its folders.
//!
//! The release index and downloads come from an in-memory [`Transport`] at the official addresses,
//! as `update_vectors` does; no network or local server is used.

use serde_json::{json, Value as J};
use sha2::Digest;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_base::{CodedError, CodedResult, JsonMap};
use sylvia_domain::package_archive::zipfile::ZIP_DEFLATED;
use sylvia_domain::package_archive::zipfile_write::{ZipMember, ZipWriter};
use sylvia_owner::desktop_update::controller::{Setup, UpdateController};
use sylvia_owner::desktop_update::manifest::{KeyRing, Version, OFFICIAL_RELEASES};
use sylvia_owner::desktop_update::preparation::{new_attempt, PreparedUpdate};
use sylvia_owner::desktop_update::replacement::inventory;
use sylvia_owner::desktop_update::service::{public_keys, trusted_keys, TRUSTED_KEYS};
use sylvia_owner::desktop_update::transport::{Cancel, Response, Transport};
use sylvia_owner::desktop_update::update_error;
use sylvia_update_signing::{self as signing, FileRow, ReleaseFacts, ReleaseKey, TrustedKey};

const CURRENT: &str = "0.4.2";
const NEXT: &str = "0.4.3";
const TARGET: &str = "windows-x86_64";

fn sha256(raw: &[u8]) -> String {
    hex::encode(sha2::Sha256::digest(raw))
}

/// A portable copy's files as `cargo xtask build-release windows` lays them out, for `version`:
/// the programs, marker and README, the licence files and notices, the `resources` folder with
/// the two bundled packages' records, and the portable metadata with `ENTRY-HASHES.json` last.
fn payload(version: &str) -> BTreeMap<String, Vec<u8>> {
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut put = |name: &str, text: String| {
        files.insert(name.to_string(), text.into_bytes());
    };
    put("Sylvia GM.exe", format!("MZ desktop {version}"));
    put("sylvia-gm-owner.exe", format!("MZ owner {version}"));
    put("sylvia-portable.json", "{\"version\":1}\n".into());
    put("README-PORTABLE.txt", "Sylvia GM portable for Windows 11\n".into());
    for name in ["LICENSE", "COPYRIGHT", "LICENSING-STATUS.md", "SYLVIA-ADDITIONAL-PERMISSIONS.md"] {
        put(name, format!("{name}\n"));
        put(&format!("licenses/{name}"), format!("{name}\n"));
    }
    for name in ["licenses/SRD-5.2.1.md", "licenses/Severed-Lands.md", "licenses/dependency-notices.txt"] {
        put(name, format!("{name}\n"));
    }
    put("resources/sylvia-gm-resources.json", "{\"files\": []}\n".into());
    put("resources/rulesets/srd-lite/package-record.json", format!("{{\"srd-lite\": \"{version}\"}}\n"));
    put("resources/campaign-settings/severed-lands/package-record.json", "{\"severed-lands\": 1}\n".into());
    put("resources/webui/app.js", format!("// Sylvia GM {version}\n"));
    // A file only the old release has, and one only the new release has.
    if version == CURRENT {
        put("resources/webui/retired.js", "// retired\n".into());
    } else {
        put("resources/webui/added.js", "// added\n".into());
    }
    put("BUILD-IDENTITY.json", format!("{{\"version\": \"{version}\"}}\n"));
    put("SOURCE-INPUTS.json", "{}\n".into());
    let entries: serde_json::Map<String, J> = files
        .iter()
        .map(|(name, raw)| (name.clone(), json!({"bytes": raw.len(), "sha256": sha256(raw)})))
        .collect();
    files.insert("ENTRY-HASHES.json".into(), serde_json::to_vec(&J::Object(entries)).unwrap());
    files
}

fn zip(files: &BTreeMap<String, Vec<u8>>) -> Vec<u8> {
    let mut writer = ZipWriter::new();
    for (name, raw) in files {
        let member = ZipMember {
            filename: name.clone(),
            date_time: (1980, 1, 1, 0, 0, 0),
            compress_type: ZIP_DEFLATED,
            create_system: 3,
            external_attr: 0o100644 << 16,
        };
        writer.writestr(member, raw).unwrap();
    }
    writer.finish()
}

/// One release's public files: its signed portable manifest and its ZIP.
struct Release {
    version: String,
    manifest: Vec<u8>,
    artifact: Vec<u8>,
}

fn artifact_name(version: &str) -> String {
    format!("sylvia-gm-{version}-windows-x86_64-portable.zip")
}

/// A release as `public-release sign` makes it. `edit` changes the `signed` object before it
/// is signed, for releases the updater must refuse on their content.
fn release(
    version: &str,
    key: &ReleaseKey,
    files: &BTreeMap<String, Vec<u8>>,
    edit: impl FnOnce(&mut J),
) -> Release {
    let artifact = zip(files);
    let facts = ReleaseFacts {
        version: version.into(),
        channel: "alpha".into(),
        minimum_app_version: CURRENT.into(),
        notes: format!("Sylvia GM {version}."),
    };
    let rows: Vec<FileRow> = files.iter().map(|(name, raw)| FileRow::of(name, raw)).collect();
    let mut body =
        signing::signed_body(&facts, "portable", &FileRow::of(&artifact_name(version), &artifact), &rows)
            .unwrap();
    edit(&mut body);
    Release { version: version.into(), manifest: signing::sign_manifest(&body, key), artifact }
}

fn signed(version: &str, key: &ReleaseKey) -> Release {
    release(version, key, &payload(version), |_| {})
}

/// The official release index and downloads, served from memory at their real addresses.
struct LocalReleases {
    bodies: BTreeMap<String, Vec<u8>>,
}

impl LocalReleases {
    /// `tag` is the release's tag version, which a downgrade test sets apart from the manifest's.
    fn new(releases: &[(&str, &Release)]) -> Arc<Self> {
        let mut bodies = BTreeMap::new();
        let mut index = Vec::new();
        for (tag, release) in releases {
            let manifest = signing::manifest_name(tag, "portable");
            let manifest_url = signing::download_url(tag, &manifest);
            let artifact_url = signing::download_url(&release.version, &artifact_name(&release.version));
            bodies.insert(manifest_url.clone(), release.manifest.clone());
            bodies.insert(artifact_url, release.artifact.clone());
            index.push(json!({
                "tag_name": format!("v{tag}"),
                "draft": false,
                "prerelease": true,
                "assets": [{"name": manifest, "browser_download_url": manifest_url}],
            }));
        }
        bodies.insert(OFFICIAL_RELEASES.into(), serde_json::to_vec(&J::Array(index)).unwrap());
        Arc::new(Self { bodies })
    }
}

struct Body {
    headers: Vec<(String, String)>,
    data: Vec<u8>,
}

impl Response for Body {
    fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    fn read(&mut self, maximum: usize) -> std::io::Result<Vec<u8>> {
        let take = maximum.min(self.data.len());
        Ok(self.data.drain(..take).collect())
    }
}

impl Transport for LocalReleases {
    fn open<'a>(&'a self, url: &str, _cancel: &Cancel) -> CodedResult<Box<dyn Response + 'a>> {
        let Some(data) = self.bodies.get(url) else {
            return Err(update_error("service_unavailable", "The official release service is unavailable."));
        };
        Ok(Box::new(Body {
            headers: vec![("Content-Length".into(), data.len().to_string())],
            data: data.clone(),
        }))
    }
}

fn ring(keys: &[&ReleaseKey]) -> KeyRing {
    KeyRing::new(keys.iter().map(|key| (key.key_id(), key.public_key())).collect())
}

struct Copy {
    _folder: tempdir::Folder,
    live: PathBuf,
    data: PathBuf,
    backup: PathBuf,
}

mod tempdir {
    pub struct Folder(pub std::path::PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A new resolved folder (the update's alias checks refuse an aliased path).
    pub fn new(name: &str) -> Folder {
        let base = std::env::temp_dir().join(format!("sylvia-signed-update-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let text = std::fs::canonicalize(&base).unwrap().to_string_lossy().to_string();
        Folder(std::path::PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text)))
    }
}

/// A 0.4.2 portable copy with its adjacent data folder and a saved database.
fn portable_copy(name: &str) -> Copy {
    let folder = tempdir::new(name);
    let live = folder.0.join("Sylvia GM");
    for (relative, raw) in payload(CURRENT) {
        let path = live.join(&relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, raw).unwrap();
    }
    let data = live.join("isolated-data");
    std::fs::create_dir(&data).unwrap();
    let backup = folder.0.join("backup-source.sqlite3");
    let connection = rusqlite::Connection::open(&backup).unwrap();
    connection
        .execute_batch("CREATE TABLE campaigns (id TEXT PRIMARY KEY); PRAGMA user_version = 1;")
        .unwrap();
    drop(connection);
    std::fs::copy(&backup, data.join("authority.sqlite3")).unwrap();
    Copy { _folder: folder, live, data, backup }
}

fn controller(copy: &Copy, releases: Arc<LocalReleases>, keyring: KeyRing) -> UpdateController {
    let setup = Setup {
        current: Version::parse_text(CURRENT).unwrap(),
        target: TARGET.into(),
        distribution: "portable".into(),
        transport: releases as Arc<dyn Transport>,
        keyring,
    };
    UpdateController::new(&copy.data.join(".application-updates"), setup).unwrap()
}

/// The controller's state once its worker has finished.
async fn settled(controller: &UpdateController, started: CodedResult<JsonMap>) -> JsonMap {
    started.unwrap();
    controller.wait().await;
    controller.state()
}

/// Checks for an update and returns the settled state: `(phase, error_code)`.
async fn check(releases: Arc<LocalReleases>, keyring: KeyRing, name: &str) -> (String, Option<String>) {
    let copy = portable_copy(name);
    let controller = controller(&copy, releases, keyring);
    let state = settled(&controller, controller.check()).await;
    controller.close();
    (state["phase"].as_str().unwrap().to_string(), state["error_code"].as_str().map(str::to_string))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_signed_update_installs_on_a_rust_portable_copy() {
    let key = ReleaseKey::generate().unwrap();
    let copy = portable_copy("install");
    let releases = LocalReleases::new(&[(NEXT, &signed(NEXT, &key))]);
    let controller = controller(&copy, releases, ring(&[&key]));

    let state = settled(&controller, controller.check()).await;
    assert_eq!(
        (state["phase"].as_str(), state["version"].as_str()),
        (Some("available"), Some(NEXT)),
        "{state:?}"
    );
    assert_eq!(state["notes"], "Sylvia GM 0.4.3.");
    let identity = state["operation_id"].as_str().unwrap().to_string();
    let state = settled(&controller, controller.download(&identity)).await;
    assert_eq!(
        (state["phase"].as_str(), state["downloaded"].as_bool()),
        (Some("verified"), Some(true)),
        "{state:?}"
    );
    controller.close();

    let current = Version::parse_text(CURRENT).unwrap();
    let mut prepared = PreparedUpdate::new(
        &copy.data,
        &copy.live,
        &identity,
        &new_attempt(),
        &current,
        TARGET,
        "portable",
        &ring(&[&key]),
    )
    .unwrap();
    let backup = |target: &Path| -> CodedResult<()> {
        std::fs::copy(&copy.backup, target)
            .map(|_| ())
            .map_err(|e| CodedError::new("internal_error", e.to_string()))
    };
    prepared.prepare(&backup, &|| true).unwrap();
    prepared.apply(&|| Ok(true)).unwrap();

    // The live copy is now 0.4.3, file for file; the file 0.4.3 dropped is retired, not left.
    let next = payload(NEXT);
    for (relative, raw) in &next {
        assert_eq!(&std::fs::read(copy.live.join(relative)).unwrap(), raw, "{relative}");
    }
    assert!(!copy.live.join("resources/webui/retired.js").exists());
    // Saved data is untouched, and the next update can start from this copy.
    assert!(copy.data.join("authority.sqlite3").is_file());
    let rows = inventory(&copy.live).unwrap();
    assert_eq!(rows.len(), next.len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn signatures_and_keys_are_enforced() {
    let key = ReleaseKey::generate().unwrap();
    let stranger = ReleaseKey::generate().unwrap();
    let trusted = || ring(&[&key]);
    let refused = |phase: (String, Option<String>), code: &str| {
        assert_eq!((phase.0.as_str(), phase.1.as_deref()), ("error", Some(code)));
    };

    // Signed by a key the build doesn't trust.
    let untrusted = LocalReleases::new(&[(NEXT, &signed(NEXT, &stranger))]);
    refused(check(untrusted, trusted(), "untrusted").await, "invalid_signature");

    // A trusted key id over another key's signature.
    let mut forged = signed(NEXT, &key);
    let mut envelope: J = serde_json::from_slice(&forged.manifest).unwrap();
    let other: J = serde_json::from_slice(&signed(NEXT, &stranger).manifest).unwrap();
    envelope["signature"] = other["signature"].clone();
    forged.manifest = serde_json::to_vec(&envelope).unwrap();
    refused(check(LocalReleases::new(&[(NEXT, &forged)]), trusted(), "forged").await, "invalid_signature");

    // The manifest changed after signing.
    let mut changed = signed(NEXT, &key);
    let mut envelope: J = serde_json::from_slice(&changed.manifest).unwrap();
    envelope["signed"]["notes"] = json!("Something else.");
    changed.manifest = serde_json::to_vec(&envelope).unwrap();
    refused(check(LocalReleases::new(&[(NEXT, &changed)]), trusted(), "changed").await, "invalid_signature");

    // A build with an empty trust list verifies nothing.
    let good = LocalReleases::new(&[(NEXT, &signed(NEXT, &key))]);
    refused(
        check(Arc::clone(&good), KeyRing::new(BTreeMap::new()), "no-trust").await,
        "trust_not_configured",
    );

    // The same release verifies under a list that also holds a second key (rotation).
    let (phase, error) = check(good, ring(&[&stranger, &key]), "rotation").await;
    assert_eq!((phase.as_str(), error), ("available", None));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn downgrades_are_never_offered() {
    let key = ReleaseKey::generate().unwrap();
    // Only an older and the same version are published: nothing to update to.
    let older = LocalReleases::new(&[("0.4.1", &signed("0.4.1", &key)), (CURRENT, &signed(CURRENT, &key))]);
    let (phase, error) = check(older, ring(&[&key]), "older").await;
    assert_eq!((phase.as_str(), error), ("current", None));
    // A newer tag whose signed manifest is for an older version.
    let mislabelled = LocalReleases::new(&[(NEXT, &signed("0.4.1", &key))]);
    let (phase, error) = check(mislabelled, ring(&[&key]), "mislabelled").await;
    assert_eq!((phase.as_str(), error.as_deref()), ("error", Some("not_newer")));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_changed_download_is_refused_and_nothing_is_replaced() {
    let key = ReleaseKey::generate().unwrap();
    let mut release = signed(NEXT, &key);
    let last = release.artifact.len() - 1;
    release.artifact[last] ^= 1;
    let copy = portable_copy("changed-zip");
    let controller = controller(&copy, LocalReleases::new(&[(NEXT, &release)]), ring(&[&key]));
    let state = settled(&controller, controller.check()).await;
    let identity = state["operation_id"].as_str().unwrap().to_string();
    let state = settled(&controller, controller.download(&identity)).await;
    controller.close();
    assert_eq!(state["phase"], "error", "{state:?}");
    assert_eq!(state["downloaded"], false);
    assert!(state["error_code"].is_string(), "{state:?}");
    for (relative, raw) in payload(CURRENT) {
        assert_eq!(std::fs::read(copy.live.join(&relative)).unwrap(), raw, "{relative}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn portable_payloads_must_be_complete_and_stay_in_their_folders() {
    let key = ReleaseKey::generate().unwrap();
    for (name, refused, code) in [
        ("missing-srd", "resources/rulesets/srd-lite/package-record.json", "invalid_metadata"),
        (
            "missing-severed",
            "resources/campaign-settings/severed-lands/package-record.json",
            "invalid_metadata",
        ),
        ("missing-marker", "resources/sylvia-gm-resources.json", "invalid_metadata"),
        ("missing-notices", "licenses/dependency-notices.txt", "invalid_metadata"),
    ] {
        let mut files = payload(NEXT);
        files.remove(refused);
        let releases = LocalReleases::new(&[(NEXT, &release(NEXT, &key, &files, |_| {}))]);
        let (phase, error) = check(releases, ring(&[&key]), name).await;
        assert_eq!((phase.as_str(), error.as_deref()), ("error", Some(code)), "{name}");
    }
    for (name, path, code) in [
        ("outside", "extras/notes.txt", "unsafe_payload"),
        ("dot-dot", "resources/../escape.txt", "unsafe_payload"),
        ("data", "isolated-data/authority.sqlite3", "unsafe_payload"),
        ("device", "resources/webui/CON.js", "unsafe_payload"),
    ] {
        let mut files = payload(NEXT);
        files.insert(path.into(), b"x".to_vec());
        let releases = LocalReleases::new(&[(NEXT, &release(NEXT, &key, &files, |_| {}))]);
        let (phase, error) = check(releases, ring(&[&key]), name).await;
        assert_eq!((phase.as_str(), error.as_deref()), ("error", Some(code)), "{name}");
    }
}

#[test]
fn the_compiled_trust_list_is_the_file_and_parses() {
    let rows: J = serde_json::from_str(TRUSTED_KEYS).unwrap();
    let parsed = trusted_keys(TRUSTED_KEYS).expect("the shipped trust list parses");
    assert_eq!(parsed.len(), rows["keys"].as_array().unwrap().len());
    assert_eq!(public_keys(), parsed);
    let on_disk =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("trusted-update-keys.json"))
            .unwrap();
    assert_eq!(on_disk, TRUSTED_KEYS);
    // The owner and the release tooling read the list alike.
    let tooling = signing::parse_trust_list(TRUSTED_KEYS.as_bytes()).unwrap();
    assert_eq!(tooling.iter().map(|k| (k.key_id.clone(), k.public_key)).collect::<BTreeMap<_, _>>(), parsed);
}

#[test]
fn trust_lists_fail_closed() {
    let keys: Vec<TrustedKey> =
        [1u8, 2].iter().map(|seed| ReleaseKey::from_seed([*seed; 32]).trusted("0.4.2")).collect();
    let text = signing::trust_list_text(&keys);
    let parsed = trusted_keys(&text).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[&keys[0].key_id], keys[0].public_key);
    let other_id = ReleaseKey::from_seed([3; 32]).key_id();
    for broken in [
        text.replace(&keys[0].key_id, &other_id),
        text.replace("\"format_version\": 1", "\"format_version\": 2"),
        text.replace(&hex::encode(keys[1].public_key), &hex::encode(keys[1].public_key).to_uppercase()),
        text.replace("\"added_in\"", "\"since\""),
        signing::trust_list_text(&[keys[0].clone(), keys[0].clone()]),
        "not json".into(),
    ] {
        assert_eq!(trusted_keys(&broken), None, "{broken}");
    }
}
