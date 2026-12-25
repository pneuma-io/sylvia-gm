//! A campaign file or saved data a newer Sylvia GM wrote is told apart from damage.
//!
//! Campaign files: each case is the archive validation vectors' `story_exported` archive with its
//! manifest changed and the ZIP written again. A manifest that goes past what this build knows (a
//! later format version, product generation, source schema or schema extension) is refused as
//! made by a newer version; a manifest that is merely wrong keeps the refusal it always had. The
//! refusal's code is the validation's own in both cases.
//!
//! Saved data: a database whose schema version or schema extensions go past what this build
//! knows is recognised as a newer version's, so the owner's start-up can say so.

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::package_archive::zipfile::ZipArchive;
use sylvia_domain::package_archive::zipfile_write::{ZipMember, ZipWriter};
use sylvia_store::campaign_archive::json_bytes;
use sylvia_store::recovery_staging::stage_campaign_archive;
use sylvia_store::{saved_data_is_newer, AuthorityStore};

/// One change to a manifest.
type Change = Box<dyn FnOnce(&mut JsonMap)>;

const NEWER: &str =
    "This campaign file was made by a newer version of Sylvia GM. Update Sylvia GM to open it.";
const INVALID: &str = "Campaign file is invalid or unsupported. Try another export.";

/// A schema extension no build has yet, as a later Sylvia GM might add one.
const LATER_EXTENSION: &str = "f9_from_a_later_sylvia_v1";

fn story_archive() -> Vec<u8> {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/archive_validation");
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("validation_runs.json")).unwrap())
            .unwrap();
    let mut data = Vec::new();
    GzDecoder::new(std::fs::File::open(vectors.join("archives.bin.gz")).unwrap())
        .read_to_end(&mut data)
        .unwrap();
    let case =
        record["cases"].as_array().unwrap().iter().find(|case| case["name"] == "story_exported").unwrap();
    let (offset, length) =
        (case["offset"].as_u64().unwrap() as usize, case["length"].as_u64().unwrap() as usize);
    data[offset..offset + length].to_vec()
}

fn folder() -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-store").join("newer-version");
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// The story archive written again, member for member, with `change` applied to its manifest.
fn rewritten(name: &str, change: impl FnOnce(&mut JsonMap)) -> PathBuf {
    let source = folder().join(format!("{name}.source"));
    std::fs::write(&source, story_archive()).unwrap();
    let file = std::fs::File::open(&source).unwrap();
    let archive = ZipArchive::open_file(&file).unwrap();
    let mut writer = ZipWriter::new();
    let mut change = Some(change);
    for info in archive.infos() {
        let mut data = Vec::new();
        archive
            .read_chunks(info, 65_536, |chunk| -> Result<(), ()> {
                data.extend_from_slice(chunk);
                Ok(())
            })
            .unwrap();
        if info.filename == "manifest.json" {
            let Json::Object(mut manifest) = serde_json::from_slice(&data).unwrap() else {
                panic!("the manifest is an object")
            };
            (change.take().expect("one manifest"))(&mut manifest);
            data = json_bytes(&Json::Object(manifest));
        }
        let (year, month, day, hour, minute, second) = info.date_time;
        writer
            .writestr(
                ZipMember {
                    filename: info.filename.clone(),
                    date_time: (year, month.into(), day.into(), hour.into(), minute.into(), second.into()),
                    compress_type: info.compress_type,
                    create_system: info.create_system,
                    external_attr: info.external_attr,
                },
                &data,
            )
            .unwrap();
    }
    drop(archive);
    drop(file);
    std::fs::remove_file(&source).unwrap();
    let target = folder().join(format!("{name}.sylvia-gm-campaign"));
    std::fs::write(&target, writer.finish()).unwrap();
    target
}

/// The refusal's message, or `None` when the archive stages.
fn refusal(name: &str, change: impl FnOnce(&mut JsonMap)) -> Option<String> {
    let archive = rewritten(name, change);
    let outcome = stage_campaign_archive(&archive);
    let message = match &outcome {
        Ok(_) => None,
        Err(error) => {
            let coded = error.rejection().unwrap_or_else(|| panic!("{name}: not a refusal: {error:?}"));
            assert_eq!(coded.error_type, Some("PortableRecoveryFailure"), "{name}");
            Some(coded.message.clone())
        }
    };
    drop(outcome);
    std::fs::remove_file(&archive).unwrap();
    message
}

fn extensions(manifest: &mut JsonMap) -> &mut Vec<Json> {
    manifest["migration_provenance"]["schema_extensions"].as_array_mut().expect("the extensions")
}

#[test]
fn the_archive_written_again_unchanged_still_stages() {
    assert_eq!(refusal("unchanged", |_| {}), None, "the rewrite itself must not damage the archive");
}

#[test]
fn a_file_from_a_newer_sylvia_says_so() {
    let cases: Vec<(&str, Change)> = vec![
        (
            "format-version",
            Box::new(|manifest| {
                manifest["format_version"] = json!(3);
            }),
        ),
        (
            "source-schema",
            Box::new(|manifest| {
                manifest["source_authority_schema_version"] = json!(13);
            }),
        ),
        (
            "product-generation",
            Box::new(|manifest| {
                manifest["product_generation"] = json!("beta");
            }),
        ),
        (
            "extension",
            Box::new(|manifest| {
                extensions(manifest).insert(
                    0,
                    json!({
                        "extension_name": LATER_EXTENSION,
                        "extension_sha256": "a".repeat(64),
                        "predecessor_migration_name": "f5_portable_campaign_recovery_v1",
                        "predecessor_sql_sha256": "b".repeat(64),
                    }),
                );
            }),
        ),
    ];
    for (name, change) in cases {
        let message = refusal(name, change).unwrap_or_else(|| panic!("{name}: staged"));
        assert!(
            message.starts_with("Portable campaign recovery failed (portable_export_"),
            "{name}: {message}"
        );
        assert!(message.ends_with(NEWER), "{name}: {message}");
    }
}

#[test]
fn a_file_that_is_only_wrong_keeps_its_refusal() {
    let cases: Vec<(&str, Change)> = vec![
        (
            "format-version-zero",
            Box::new(|manifest| {
                manifest["format_version"] = json!(0);
            }),
        ),
        (
            "another-product",
            Box::new(|manifest| {
                manifest["product_id"] = json!("another-product");
                manifest["format_version"] = json!(3);
            }),
        ),
        (
            "extension-renamed",
            Box::new(|manifest| {
                extensions(manifest)[0]["extension_name"] = json!(LATER_EXTENSION);
            }),
        ),
        (
            // This build knows the repair extension, so a wrong record of it isn't a newer one.
            "repair-extension-damaged",
            Box::new(|manifest| {
                extensions(manifest).insert(
                    0,
                    json!({
                        "extension_name": sylvia_store::schema::REPAIR_EXTENSION_NAME,
                        "extension_sha256": "a".repeat(64),
                        "predecessor_migration_name": "f5_portable_campaign_recovery_v1",
                        "predecessor_sql_sha256": "b".repeat(64),
                    }),
                );
            }),
        ),
        (
            "revision-not-a-number",
            Box::new(|manifest| {
                manifest["captured_revision"] = json!("7");
            }),
        ),
    ];
    for (name, change) in cases {
        let message = refusal(name, change).unwrap_or_else(|| panic!("{name}: staged"));
        assert!(
            message.starts_with("Portable campaign recovery failed (portable_export_"),
            "{name}: {message}"
        );
        assert!(message.ends_with(INVALID), "{name}: {message}");
    }
}

/// Saved data with campaigns in it (the campaign vectors' seed database) in its own folder,
/// opened once by this build and closed again.
fn saved_data(name: &str) -> PathBuf {
    let data = folder().join(name);
    if data.exists() {
        std::fs::remove_dir_all(&data).unwrap();
    }
    std::fs::create_dir_all(&data).unwrap();
    let database = data.join("authority.sqlite3");
    let seed = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/campaigns/seed.sqlite3.gz");
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(seed).unwrap()).read_to_end(&mut bytes).unwrap();
    std::fs::write(&database, bytes).unwrap();
    AuthorityStore::open_for_application_owner(&database, None).unwrap().close();
    database
}

#[test]
fn saved_data_this_build_wrote_is_not_newer() {
    let database = saved_data("current");
    assert!(!saved_data_is_newer(&database));
    assert!(!saved_data_is_newer(&database.with_file_name("missing.sqlite3")));
    let other = database.with_file_name("notes.txt");
    std::fs::write(&other, "not a database").unwrap();
    assert!(!saved_data_is_newer(&other));
    std::fs::remove_dir_all(database.parent().unwrap()).unwrap();
}

#[test]
fn saved_data_with_a_later_schema_version_is_newer() {
    let database = saved_data("later-version");
    let connection = rusqlite::Connection::open(&database).unwrap();
    let later = sylvia_store::schema::CAMPAIGN_SCHEMA_VERSION + 1;
    connection.execute_batch(&format!("PRAGMA user_version = {later}")).unwrap();
    drop(connection);
    assert!(saved_data_is_newer(&database));
    // The store still refuses it; the check only names the reason.
    assert!(AuthorityStore::open_for_application_owner(&database, None).is_err());
    std::fs::remove_dir_all(database.parent().unwrap()).unwrap();
}

#[test]
fn saved_data_with_an_unknown_schema_extension_is_newer() {
    let database = saved_data("later-extension");
    let connection = rusqlite::Connection::open(&database).unwrap();
    connection
        .execute(
            "INSERT INTO authority_schema_extensions \
             (extension_name, extension_sha256, predecessor_migration_name, predecessor_sql_sha256) \
             VALUES (?, ?, ?, ?)",
            [LATER_EXTENSION, &"a".repeat(64), "f5_portable_campaign_recovery_v1", &"b".repeat(64)],
        )
        .unwrap();
    drop(connection);
    assert!(saved_data_is_newer(&database));
    assert!(AuthorityStore::open_for_application_owner(&database, None).is_err());
    std::fs::remove_dir_all(database.parent().unwrap()).unwrap();
}

/// A profile that has had a Builder repair was written by this build, so a start-up it refuses for
/// another reason doesn't tell the player to update.
#[test]
fn saved_data_with_a_builder_repair_is_not_newer() {
    let database = saved_data("repaired");
    let connection = rusqlite::Connection::open(&database).unwrap();
    connection
        .execute(
            "INSERT INTO authority_schema_extensions \
             (extension_name, extension_sha256, predecessor_migration_name, predecessor_sql_sha256) \
             VALUES (?, ?, ?, ?)",
            [
                sylvia_store::schema::REPAIR_EXTENSION_NAME,
                &"a".repeat(64),
                "f5_portable_campaign_recovery_v1",
                &"b".repeat(64),
            ],
        )
        .unwrap();
    drop(connection);
    assert!(!saved_data_is_newer(&database));
    std::fs::remove_dir_all(database.parent().unwrap()).unwrap();
}
