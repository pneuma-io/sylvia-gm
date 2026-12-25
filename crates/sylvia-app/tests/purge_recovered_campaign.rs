//! A recovered campaign whose packages have no installed candidate purges (`differences.md`), and
//! its archive can be recovered again afterwards.
//!
//! The workshop export (the archive validation vectors' `workshop_exported`) holds the Riichi
//! Ruleset and its Setting. Recovered into a fresh authority, only the workshop's lock roots them,
//! so the purge's reclaim deletes their blobs. 0.4.1 then refused the purge ("Campaign purge left
//! invalid foreign keys") for the manifest files still naming those blobs, and the campaign stayed
//! in Trash.

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::authority::lifecycle::{purge_campaign, trash_campaign};
use sylvia_app::authority::portable::recover_campaign;
use sylvia_store::{AuthorityStore, StoreHandle};

const WORKSHOP: &str = "campaign-workshop";

fn gunzip(relative: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_end(&mut bytes).unwrap();
    bytes
}

/// The workshop's portable export, written into `folder`.
fn workshop_archive(folder: &Path) -> PathBuf {
    let record: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../sylvia-store/tests/vectors/archive_validation/validation_runs.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let data = gunzip("../sylvia-store/tests/vectors/archive_validation/archives.bin.gz");
    let case =
        record["cases"].as_array().unwrap().iter().find(|case| case["name"] == "workshop_exported").unwrap();
    let (offset, length) =
        (case["offset"].as_u64().unwrap() as usize, case["length"].as_u64().unwrap() as usize);
    let path = folder.join("workshop.sylvia-gm-campaign");
    std::fs::write(&path, &data[offset..offset + length]).unwrap();
    path
}

/// The number of rows `query` counts.
fn count(database: &Path, query: &str) -> i64 {
    rusqlite::Connection::open(database).unwrap().query_row(query, [], |row| row.get(0)).unwrap()
}

/// Deleting a campaign makes the profile's file smaller by what the campaign took. Its file isn't
/// recovered over it while it is in the Trash: the refusal names the campaign and says where it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_a_campaign_gives_its_disk_space_back() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("purge-space");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip("../sylvia-store/tests/vectors/packages/seed_fresh.sqlite3.gz"))
        .unwrap();
    let archive = workshop_archive(&folder);
    let path = database.clone();
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    recover_campaign(&store, "rec-w", &archive).await.unwrap();
    // The space a long campaign leaves when its rows are deleted.
    rusqlite::Connection::open(&database)
        .unwrap()
        .execute_batch(
            "CREATE TABLE long_story (text BLOB); INSERT INTO long_story VALUES (zeroblob(20000000)); \
             DROP TABLE long_story;",
        )
        .unwrap();
    trash_campaign(&store, "trash-w", WORKSHOP, 0, None).await.unwrap();

    let refused = recover_campaign(&store, "rec-again", &archive).await.unwrap_err();
    let refused = refused.rejection().unwrap();
    assert_eq!(refused.code, "portable_recovery_campaign_in_trash");
    assert!(refused.message.contains("is in the Trash. Restore it from the Trash on Home"), "{refused:?}");

    let size = || std::fs::metadata(&database).unwrap().len();
    // What was saved so far is in the file itself, not beside it.
    let checkpoint = "PRAGMA wal_checkpoint(TRUNCATE)";
    rusqlite::Connection::open(&database).unwrap().query_row(checkpoint, [], |_| Ok(())).unwrap();
    let before = size();
    assert!(before > 20_000_000, "{before}");
    purge_campaign(&store, "purge-w", WORKSHOP, 1, &format!("permanently purge {WORKSHOP}"), None, None)
        .await
        .unwrap();
    let after = size();
    assert!(after < before - 20_000_000, "{before} to {after} bytes");
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    AuthorityStore::open_for_application_owner(&database, None).unwrap().close();
    let _ = std::fs::remove_dir_all(folder);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_recovered_campaign_without_a_candidate_purges() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("purge-recovered");
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip("../sylvia-store/tests/vectors/packages/seed_fresh.sqlite3.gz"))
        .unwrap();
    let archive = workshop_archive(&folder);
    let riichi = "SELECT COUNT(*) FROM package_manifests WHERE package_id LIKE 'pneuma.riichi-%'";

    let path = database.clone();
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    recover_campaign(&store, "rec-w", &archive).await.unwrap();
    assert_eq!(count(&database, "SELECT COUNT(*) FROM package_candidates"), 0, "no installed candidate");
    assert_eq!(count(&database, riichi), 2, "the archive's Ruleset and Setting");
    trash_campaign(&store, "trash-w", WORKSHOP, 0, None).await.unwrap();
    let purged = purge_campaign(
        &store,
        "purge-w",
        WORKSHOP,
        1,
        &format!("permanently purge {WORKSHOP}"),
        false,
        None,
        None,
    )
    .await
    .unwrap_or_else(|error| panic!("the purge must commit: {error:?}"));
    assert_eq!(purged.resulting_revision, 2);

    // Nothing names a deleted blob, and the packages only the workshop held are gone.
    let dangling = "SELECT COUNT(*) FROM package_manifest_files AS file \
                    LEFT JOIN package_blobs AS blob ON blob.blob_sha256 = file.blob_sha256 \
                    WHERE blob.blob_sha256 IS NULL";
    assert_eq!(count(&database, dangling), 0);
    assert_eq!(count(&database, "SELECT COUNT(*) FROM pragma_foreign_key_check"), 0);
    assert_eq!(count(&database, riichi), 0);
    assert_eq!(count(&database, "SELECT COUNT(*) FROM campaigns WHERE campaign_id = 'campaign-workshop'"), 0);

    // The same export recovers again, its packages with it.
    recover_campaign(&store, "rec-w2", &archive).await.unwrap();
    assert_eq!(count(&database, riichi), 2);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let mut reopened = AuthorityStore::open_for_application_owner(&database, None)
        .unwrap_or_else(|error| panic!("the authority must reopen: {:?}", error.at_startup()));
    reopened.close();
    let _ = std::fs::remove_dir_all(folder);
}
