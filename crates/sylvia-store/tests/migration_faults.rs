//! Migrations that fail before they commit, as `tests/test_private_provider_records.py`,
//! `tests/test_session_reasoning_preferences.py` and `tests/test_fresh_profile_schema.py` fail
//! them: the profile stays exactly at its version and a retry reaches the state Python recorded
//! (`tests/vectors/schema_fixtures.json`, over the Python-made fixtures).

mod common;

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use sylvia_base::testing::assert_same_json;
use sylvia_base::Json;
use sylvia_store::authority_store::Faults;
use sylvia_store::{AuthorityStore, StoreError};

fn place(name: &str, stage: &str) -> PathBuf {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/vectors/fixtures/{name}.sqlite3.gz"));
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(&path).expect("fixture")).read_to_end(&mut bytes).expect("gzip");
    let folder = common::work_folder(&format!("migration-fault-{name}-{stage}"));
    std::fs::write(folder.join("authority.sqlite3"), bytes).expect("write fixture");
    folder
}

/// A fault that fails at `failing` and records every stage it is called at.
fn fault_at(failing: &'static str, seen: &Arc<Mutex<Vec<String>>>) -> Faults {
    let seen = Arc::clone(seen);
    Faults {
        before_migration_commit: Some(Box::new(move |stage| {
            seen.lock().expect("stages").push(stage.to_owned());
            if stage == failing {
                return Err(StoreError::Other(format!("synthetic {stage} migration interruption")));
            }
            Ok(())
        })),
        ..Faults::default()
    }
}

/// The state without its migration-source listing: the backup is taken before the step begins,
/// so an interrupted step keeps it, as Python's does.
fn schema_state(state: &Json) -> Json {
    let mut state = state.clone();
    state.as_object_mut().expect("a state").remove("migration_sources");
    state
}

/// Schema 10 interrupted before the reasoning commit (`_before_reasoning_migration_commit`), and
/// schema 11 with the effort migration failing after its writes.
#[test]
fn an_interrupted_startup_upgrade_rolls_back_and_reopens_as_in_python() {
    let record = common::read_json("tests/vectors/schema_fixtures.json");
    for (fixture, failing, stages) in
        [("v10", "reasoning", vec!["reasoning"]), ("v11", "effort", vec!["effort"])]
    {
        let entry = &record["fixtures"][fixture];
        let folder = place(fixture, failing);
        let seen = Arc::default();
        let refused = AuthorityStore::open_for_application_owner_with_faults(
            &folder.join("authority.sqlite3"),
            None,
            fault_at(failing, &seen),
        )
        .map(drop)
        .expect_err("the interrupted upgrade is refused");
        let StoreError::Coded(coded) = refused else { panic!("{fixture}: {refused:?}") };
        // `pytest.raises(RuntimeError, match="stored integrity could not be verified")`.
        assert_eq!(coded.error_type, Some("SchemaIdentityError"), "{fixture}");
        assert_eq!(coded.message, "Authority stored integrity could not be verified", "{fixture}");
        assert_eq!(*seen.lock().expect("stages"), stages, "{fixture}");
        let interrupted = common::state(&folder);
        assert_same_json(
            &schema_state(&interrupted),
            &schema_state(&entry["made"]),
            format!("{fixture} rolled back"),
        );
        assert_eq!(
            interrupted["migration_sources"],
            Json::from(vec![format!("authority.pre-migration-v{}.sqlite3", &fixture[1..])])
        );

        let mut store = AuthorityStore::open_for_application_owner(&folder.join("authority.sqlite3"), None)
            .expect("the retry upgrades");
        store.close();
        assert_same_json(&common::state(&folder), &entry["open"]["state"], format!("{fixture} retried"));
    }
}

/// `test_fresh_migration_failure_rolls_back_and_can_retry`: the fresh schema-3 profile's
/// advance to 12 fails after the effort migration's writes.
#[test]
fn a_fresh_migration_that_fails_rolls_back_and_can_retry() {
    let record = common::read_json("tests/vectors/schema_fixtures.json");
    let folder = common::work_folder("migration-fault-fresh");
    let mut store =
        AuthorityStore::open_for_application_owner(&folder.join("authority.sqlite3"), None).expect("open");
    let before = common::state(&folder);
    assert_eq!(before["user_version"], 3);
    let seen = Arc::default();
    store.set_faults(fault_at("effort", &seen));
    store.prepare_new_campaign_storage().expect_err("the fresh migration fails");
    assert_eq!(*seen.lock().expect("stages"), ["effort"]);
    assert!(store.created_new_database(), "the fresh profile can still advance");
    let after = common::state(&folder);
    assert_same_json(&schema_state(&after), &schema_state(&before), "fresh rolled back");
    store.set_faults(Faults::default());
    store.prepare_new_campaign_storage().expect("the retry advances");
    store.close();
    assert_same_json(&common::state(&folder), &record["fresh"]["state"], "fresh retried");
}

/// `test_fresh_schema_backup_failure_leaves_retryable_predecessor`, with a real refusal: a file
/// where the `migration-sources` folder belongs.
#[test]
fn a_fresh_backup_failure_leaves_a_retryable_predecessor() {
    let record = common::read_json("tests/vectors/schema_fixtures.json");
    let folder = common::work_folder("migration-fault-backup");
    let mut store =
        AuthorityStore::open_for_application_owner(&folder.join("authority.sqlite3"), None).expect("open");
    let before = common::state(&folder);
    let blocker = folder.join("migration-sources");
    std::fs::write(&blocker, b"not a folder").expect("block the backup folder");
    store.prepare_new_campaign_storage().expect_err("the backup is refused");
    assert!(store.created_new_database());
    std::fs::remove_file(&blocker).expect("unblock");
    assert_same_json(&common::state(&folder), &before, "fresh unchanged");
    store.prepare_new_campaign_storage().expect("the retry advances");
    store.close();
    assert_same_json(&common::state(&folder), &record["fresh"]["state"], "fresh retried");
}

/// `test_open_rejects_user_version_one_database_without_f1_schema`: Python's refusal, recorded
/// from its owner (`SchemaIdentityError`, `schema_identity_mismatch`, no "no such table").
#[test]
fn a_schema_1_database_without_the_f1_schema_is_refused() {
    let folder = common::work_folder("migration-fault-schema-1");
    let database = folder.join("authority.sqlite3");
    let connection = rusqlite::Connection::open(&database).unwrap();
    connection.execute_batch("PRAGMA user_version = 1").unwrap();
    drop(connection);
    let refused = AuthorityStore::open_for_application_owner(&database, None).map(drop).expect_err("refused");
    let StoreError::Coded(coded) = refused else { panic!("{refused:?}") };
    assert_eq!(coded.error_type, Some("SchemaIdentityError"));
    assert_eq!(coded.code, "schema_identity_mismatch");
    assert_eq!(coded.message, "Authority schema identity could not be verified");
}

/// `test_distinct_installed_and_portable_database_owners_can_coexist`: owner locks are per
/// database, so an installed and a portable owner run at once.
#[test]
fn owners_of_two_databases_run_at_the_same_time() {
    let folder = common::work_folder("migration-fault-two-owners");
    let installed = folder.join("installed").join("authority.sqlite3");
    let portable = folder.join("portable").join("isolated-data").join("authority.sqlite3");
    let mut first =
        AuthorityStore::open_for_application_owner(&installed, None).expect("the installed owner");
    let mut second = AuthorityStore::open_for_application_owner(&portable, None).expect("the portable owner");
    assert!(installed.is_file() && portable.is_file());
    second.close();
    first.close();
}
