//! The bundled package installs at launch on a real store: the first launch installs the SRD
//! and the Riichi closure under the recorded install ids, and a later launch installs nothing.
//! (The comparison sessions check the first launch's database byte for byte.)
//!
//! The bundled SRD archive that matches the owner's pin is installed without repeating its full
//! validation. These tests check that a pinned install stores exactly what a fully validated
//! install stores, for a new profile and for an upgraded schema 11 profile, in-process and
//! through the built owner. That the pin names the archive this repository builds, and that the
//! archive passes the full validation, is `cargo xtask srd-lite check`'s (`check-release
//! source`).

use flate2::read::GzDecoder;
use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::runtime_warmup::{read_runtime, runtimes_to_warm};
use sylvia_owner::preinstall::{
    pinned_srd_runtime, preinstall_bundled, preinstall_bundled_riichi, preinstall_bundled_srd_with,
    trust_pinned_srd_runtime, SrdPin, SrdValidation, SRD_PACKAGE_ID,
};
use sylvia_store::AuthorityStore;

fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn bundled() -> BundledPackages {
    BundledPackages::new(BundledSources::from_repository_root(&repository_root()))
}

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("sylvia-preinstall-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn ids(store: &AuthorityStore) -> Vec<(String, String)> {
    let mut ids: Vec<(String, String)> = store
        .package_candidates()
        .unwrap()
        .iter()
        .map(|candidate| (candidate.candidate_id().to_string(), candidate.install_id().to_string()))
        .collect();
    ids.sort();
    ids
}

/// What a profile stores: its schema version, every schema object's SQL, and every table's rows
/// in full-column order, as text. Two profiles with the same dump hold the same schema, packages,
/// rows and hashes.
fn dump(database: &Path) -> Vec<String> {
    let connection = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut out = Vec::new();
    let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0)).unwrap();
    out.push(format!("user_version {version}"));
    let mut schema: Vec<(String, String, Option<String>)> = connection
        .prepare("SELECT type, name, sql FROM sqlite_master")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    schema.sort();
    for (kind, name, sql) in &schema {
        out.push(format!("{kind} {name}: {}", sql.as_deref().unwrap_or("")));
    }
    for (_, table, _) in
        schema.iter().filter(|(kind, name, _)| kind == "table" && !name.starts_with("sqlite_"))
    {
        let columns: Vec<String> = connection
            .prepare(&format!("PRAGMA table_info(\"{table}\")"))
            .unwrap()
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let order = columns.iter().map(|column| format!("\"{column}\"")).collect::<Vec<_>>().join(", ");
        let mut statement =
            connection.prepare(&format!("SELECT * FROM \"{table}\" ORDER BY {order}")).unwrap();
        let rows = statement
            .query_map([], |row| {
                (0..columns.len())
                    .map(|index| {
                        Ok(match row.get::<_, Value>(index)? {
                            Value::Null => "null".to_owned(),
                            Value::Integer(value) => format!("i{value}"),
                            Value::Real(value) => format!("r{value:?}"),
                            Value::Text(value) => format!("t{value:?}"),
                            Value::Blob(value) => format!("b{}", hex::encode(Sha256::digest(&value))),
                        })
                    })
                    .collect::<rusqlite::Result<Vec<String>>>()
            })
            .unwrap()
            .map(Result::unwrap)
            .collect::<Vec<_>>();
        out.push(format!("{table}: {} rows", rows.len()));
        out.extend(rows.into_iter().map(|row| format!("{table} {}", row.join(" | "))));
    }
    out
}

/// What a profile folder holds besides the live database, its lock and the diagnostics: each
/// path, with a pre-migration backup compared by its dump.
fn files(root: &Path) -> Vec<String> {
    fn walk(root: &Path, folder: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let relative = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            if relative.starts_with("authority.sqlite3") || relative.starts_with("diagnostics") {
                continue;
            }
            if path.is_dir() {
                out.push(format!("{relative}/"));
                walk(root, &path, out);
            } else if relative.ends_with(".sqlite3") {
                let digest = Sha256::digest(dump(&path).join("\n").as_bytes());
                out.push(format!("{relative} dump {}", hex::encode(digest)));
            } else {
                out.push(format!(
                    "{relative} {}",
                    hex::encode(Sha256::digest(std::fs::read(&path).unwrap()))
                ));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

/// The first line of difference, for a readable failure.
fn assert_same(left: &[String], right: &[String], what: &str) {
    if let Some(at) = (0..left.len().max(right.len())).find(|&at| left.get(at) != right.get(at)) {
        panic!(
            "{what} differ at line {at}:\n  full:   {:?}\n  pinned: {:?}",
            left.get(at).map(|line| &line[..line.len().min(300)]),
            right.get(at).map(|line| &line[..line.len().min(300)])
        );
    }
}

fn gunzip_to(relative: &str, target: &Path) {
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(repository_root().join(relative)).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();
    std::fs::write(target, bytes).unwrap();
}

/// Open a profile (a new one, or `fixture` copied in), prepare it as launch does, and preinstall
/// the bundled packages with `pin` (`None` validates in full). Returns how the SRD was validated.
fn launch_in_process(folder: &Path, fixture: Option<&str>, pin: Option<&SrdPin>) -> Option<SrdValidation> {
    let database = folder.join("authority.sqlite3");
    if let Some(fixture) = fixture {
        gunzip_to(fixture, &database);
    }
    let bundled = bundled();
    let mut store = AuthorityStore::open_for_application_owner(&database, None).unwrap();
    store.prepare_new_campaign_storage().unwrap();
    let installed = preinstall_bundled_srd_with(&mut store, &bundled, pin).unwrap();
    preinstall_bundled_riichi(&mut store, &bundled).unwrap();
    drop(store);
    installed.map(|install| install.validation)
}

#[test]
fn a_second_launch_installs_nothing_and_ids_follow_python() {
    let folder = scratch("ids");
    let database = folder.join("authority.sqlite3");
    let bundled = bundled();

    let mut store = AuthorityStore::open_for_application_owner(&database, None).unwrap();
    store.prepare_new_campaign_storage().unwrap();
    assert!(ids(&store).is_empty());
    preinstall_bundled(&mut store, &bundled).unwrap();
    let first = ids(&store);

    let version = bundled.bundled_srd_version().unwrap();
    let seed = hex::encode(Sha256::digest(format!("{SRD_PACKAGE_ID}\0{version}").as_bytes()));
    let riichi = hex::encode(Sha256::digest(bundled.bundled_riichi_archive().unwrap()));
    let srd_install = format!("install-bundled-srd-{}", &seed[..24]);
    let riichi_install = format!("install-bundled-riichi-{}", &riichi[..24]);
    let mut expected = vec![
        (format!("candidate-{srd_install}"), srd_install),
        (format!("candidate-{riichi_install}"), riichi_install),
    ];
    expected.sort();
    assert_eq!(first, expected);

    // The same store again, and a reopened one: nothing more is installed.
    preinstall_bundled(&mut store, &bundled).unwrap();
    assert_eq!(ids(&store), first);
    drop(store);
    let mut reopened = AuthorityStore::open_for_application_owner(&database, None).unwrap();
    preinstall_bundled(&mut reopened, &bundled).unwrap();
    assert_eq!(ids(&reopened), first);
    drop(reopened);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A new profile: a launch with the pin stores exactly what a launch that validates in full
/// stores, and only the pin skips the validation.
#[test]
fn a_new_profile_stores_the_same_with_and_without_the_pin() {
    let bundled = bundled();
    let pin = SrdPin::of(&bundled.bundled_srd_version().unwrap(), &bundled.bundled_srd_archive().unwrap());
    let full = scratch("new-full");
    let pinned = scratch("new-pinned");
    assert_eq!(launch_in_process(&full, None, None), Some(SrdValidation::Full));
    assert_eq!(launch_in_process(&pinned, None, Some(&pin)), Some(SrdValidation::Pinned));
    assert_same(
        &dump(&full.join("authority.sqlite3")),
        &dump(&pinned.join("authority.sqlite3")),
        "databases",
    );
    assert_same(&files(&full), &files(&pinned), "profile files");

    // A pin for other bytes is ignored: the archive is validated in full.
    let stale = SrdPin { archive_sha256: "0".repeat(64), ..pin };
    let other = scratch("new-stale");
    assert_eq!(launch_in_process(&other, None, Some(&stale)), Some(SrdValidation::Full));
    assert_same(&dump(&full.join("authority.sqlite3")), &dump(&other.join("authority.sqlite3")), "databases");
    for folder in [full, pinned, other] {
        std::fs::remove_dir_all(folder).unwrap();
    }
}

/// A schema 11 profile (0.4.1's schema) without the bundled SRD: its upgrade and SRD install
/// store the same with and without the pin.
#[test]
fn an_upgraded_schema_11_profile_stores_the_same_with_and_without_the_pin() {
    const FIXTURE: &str = "crates/sylvia-store/tests/vectors/fixtures/v11.sqlite3.gz";
    let bundled = bundled();
    let pin = SrdPin::of(&bundled.bundled_srd_version().unwrap(), &bundled.bundled_srd_archive().unwrap());
    let full = scratch("v11-full");
    let pinned = scratch("v11-pinned");
    assert_eq!(launch_in_process(&full, Some(FIXTURE), None), Some(SrdValidation::Full));
    assert_eq!(launch_in_process(&pinned, Some(FIXTURE), Some(&pin)), Some(SrdValidation::Pinned));
    let dumped = dump(&full.join("authority.sqlite3"));
    assert_eq!(dumped[0], "user_version 12", "the profile upgraded");
    assert_same(&dumped, &dump(&pinned.join("authority.sqlite3")), "databases");
    assert_same(&files(&full), &files(&pinned), "profile files");
    for folder in [full, pinned] {
        std::fs::remove_dir_all(folder).unwrap();
    }
}

/// The built owner's first start on an empty data folder reaches `ready` with the pinned SRD
/// (recorded in its diagnostics) and stores what a launch that validates in full stores.
#[test]
fn the_built_owner_starts_a_new_profile_pinned_and_stores_the_full_result() {
    let reference = scratch("owner-full");
    assert_eq!(launch_in_process(&reference, None, None), Some(SrdValidation::Full));

    let root = scratch("owner-launch");
    let database = root.join("authority.sqlite3");
    let mut child = Command::new(env!("CARGO_BIN_EXE_sylvia-gm-owner"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the owner starts");
    let mut stdin = child.stdin.take().unwrap();
    let envelope = json!({
        "type": "launch", "secret_hex": "00".repeat(32),
        "database_path": database, "owner_id": "preinstall-test",
    });
    stdin.write_all(format!("{envelope}\n").as_bytes()).unwrap();
    stdin.flush().unwrap();
    let mut first = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut first).unwrap();
    drop(stdin);
    assert!(child.wait().unwrap().success());
    assert!(first.contains(r#""type":"ready""#), "the owner reached ready: {first}");

    let diagnostics = std::fs::read_to_string(root.join("diagnostics").join("runtime.jsonl")).unwrap();
    let steps: Vec<String> = diagnostics
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|row| row["event"] == "startup_step")
        .map(|row| row["operation"].as_str().unwrap_or_default().to_owned())
        .collect();
    for step in [
        "startup_open_store",
        "startup_prepare_storage",
        "startup_preinstall_srd",
        "startup_srd_validation_pinned",
        "startup_preinstall_riichi",
        "startup_builder_chats",
        "startup_purge_reconcile",
        "startup_total",
    ] {
        assert!(steps.iter().any(|recorded| recorded == step), "{step} recorded: {steps:?}");
    }
    assert!(!steps.iter().any(|recorded| recorded == "startup_srd_validation_full"), "{steps:?}");

    assert_same(&dump(&reference.join("authority.sqlite3")), &dump(&database), "databases");
    assert_same(&files(&reference), &files(&root), "profile files");
    for folder in [reference, root] {
        std::fs::remove_dir_all(folder).unwrap();
    }
}

/// The runtime bytes the owner trusts for execution parses (`trust_pinned_srd_runtime`) are the
/// installed SRD's runtime, byte for byte, as the warm-up and the first tool read take them from
/// the store: so the parse that skips the acceptance checks is a parse of exactly the bytes the
/// build validated in full.
#[test]
fn the_pinned_runtime_is_the_installed_runtime() {
    let bundled = bundled();
    let pin = SrdPin::of(&bundled.bundled_srd_version().unwrap(), &bundled.bundled_srd_archive().unwrap());
    let pinned = pinned_srd_runtime(&bundled, Some(&pin)).expect("the archive matches its own pin");
    let folder = scratch("pinned-runtime");
    let mut store =
        AuthorityStore::open_for_application_owner(&folder.join("authority.sqlite3"), None).unwrap();
    store.prepare_new_campaign_storage().unwrap();
    preinstall_bundled_srd_with(&mut store, &bundled, Some(&pin)).unwrap();
    let packages = runtimes_to_warm(&store, &bundled).unwrap();
    let srd: Vec<_> = packages.iter().filter(|package| package.0 == SRD_PACKAGE_ID).collect();
    assert_eq!(srd.len(), 1, "{packages:?}");
    let installed = read_runtime(&store, srd[0]).unwrap().expect("the SRD has a runtime");
    assert!(*installed == pinned, "the installed runtime differs from the pinned archive's");
    drop(store);
    std::fs::remove_dir_all(folder).unwrap();
}

/// Nothing is trusted without the pin, for a pin of other bytes or another version, or when the
/// bundled archive can't be built: every parse is then checked in full.
#[test]
fn only_the_matching_pin_trusts_the_runtime() {
    let bundled = bundled();
    let pin = SrdPin::of(&bundled.bundled_srd_version().unwrap(), &bundled.bundled_srd_archive().unwrap());
    assert!(pinned_srd_runtime(&bundled, None).is_none());
    assert!(!trust_pinned_srd_runtime(&bundled, None));
    let stale = SrdPin { archive_sha256: "0".repeat(64), ..pin.clone() };
    assert!(pinned_srd_runtime(&bundled, Some(&stale)).is_none());
    assert!(!trust_pinned_srd_runtime(&bundled, Some(&stale)));
    let other_version = SrdPin { version: format!("{}-other", pin.version), ..pin.clone() };
    assert!(pinned_srd_runtime(&bundled, Some(&other_version)).is_none());
    let other_package = SrdPin { package_id: "sylvia.other".into(), ..pin.clone() };
    assert!(pinned_srd_runtime(&bundled, Some(&other_package)).is_none());
    // An archive that can't be built: no sources.
    let empty = scratch("no-sources");
    let missing = BundledPackages::new(BundledSources::from_repository_root(&empty));
    assert!(pinned_srd_runtime(&missing, Some(&pin)).is_none());
    assert!(!trust_pinned_srd_runtime(&missing, Some(&pin)));
    std::fs::remove_dir_all(empty).unwrap();
    // The matching pin trusts the runtime.
    assert!(trust_pinned_srd_runtime(&bundled, Some(&pin)));
}
