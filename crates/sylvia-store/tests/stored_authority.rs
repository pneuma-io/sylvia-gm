//! The stored-content verifier against recorded outcomes (`tests/vectors/stored_authority`): each
//! case damages a recorded profile as recorded, opens it, and must get the recorded startup
//! outcome. On the `cast` base each case also runs the campaign authority verifier directly and
//! must get the recorded error class and message, which startup reports only as a
//! stored-integrity failure.

mod common;

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::Path;
use sylvia_store::AuthorityStore;

fn base(name: &str) -> Vec<u8> {
    let relative = match name {
        "riichi" => "tests/vectors/packages/seed_riichi.sqlite3.gz",
        "story" => "tests/vectors/session_pages/seed.sqlite3.gz",
        "constructed" => "tests/vectors/campaigns/seed.sqlite3.gz",
        "children" => "tests/vectors/stored_authority/children.sqlite3.gz",
        "archived" => "tests/vectors/stored_authority/archived.sqlite3.gz",
        "trashed" => "tests/vectors/stored_authority/trashed.sqlite3.gz",
        "failed" => "tests/vectors/stored_authority/failed.sqlite3.gz",
        "cast" => "tests/vectors/stored_authority/cast.sqlite3.gz",
        "recovered" => "tests/vectors/stored_authority/recovered.sqlite3.gz",
        "refs" => "tests/vectors/stored_authority/refs.sqlite3.gz",
        "activated" => "../sylvia-app/tests/vectors/activation/versioned/final.sqlite3.gz",
        other => panic!("unknown base {other}"),
    };
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();
    bytes
}

/// The direct verifier's outcome against the recorded `{"error": class, "message": text}`.
fn f5_differs(name: &str, database: &Path, want: &serde_json::Value) -> Option<String> {
    let connection = rusqlite::Connection::open(database).unwrap();
    let got = match sylvia_store::f5::verify_f5_campaign_authority(&connection) {
        Ok(()) => None,
        Err(error) => Some(match error.rejection() {
            Some(coded) => (coded.error_type.unwrap_or("").to_owned(), coded.message),
            None => (String::from("not a rejection"), format!("{error:?}")),
        }),
    };
    let wanted = want
        .get("error")
        .map(|kind| (kind.as_str().unwrap().to_owned(), want["message"].as_str().unwrap().to_owned()));
    (got != wanted).then(|| format!("{name}: Rust's verifier {got:?}, Python's {wanted:?}"))
}

#[test]
fn damaged_profiles_open_as_python_opens_them() {
    let record = common::read_json("tests/vectors/stored_authority/stored_authority_runs.json");
    let mut failures = Vec::new();
    for case in record["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let folder = common::work_folder(&format!("stored-authority-{name}"));
        let database = folder.join("authority.sqlite3");
        std::fs::write(&database, base(case["base"].as_str().unwrap())).unwrap();
        {
            let connection = rusqlite::Connection::open(&database).unwrap();
            // The damage was recorded with foreign keys off; rusqlite's bundled SQLite turns them
            // on.
            connection.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
            for statement in case["sql"].as_array().unwrap() {
                connection.execute_batch(statement.as_str().unwrap()).unwrap();
            }
        }
        if let Some(want) = case.get("f5") {
            failures.extend(f5_differs(name, &database, want));
        }
        let want = &common::intended("stored_authority", name).unwrap_or_else(|| case["outcome"].clone());
        let failure = match (AuthorityStore::open_for_application_owner(&database, None), want.get("error")) {
            (Ok(mut store), None) => {
                store.close();
                None
            }
            (Err(error), Some(kind)) => {
                let coded = error.at_startup();
                let got = (coded.error_type, coded.code.as_str(), coded.message.as_str());
                let wanted =
                    (kind.as_str(), want["code"].as_str().unwrap(), want["message"].as_str().unwrap());
                (got != wanted).then(|| format!("{name}: Rust {got:?}, Python {wanted:?}"))
            }
            (Ok(mut store), Some(_)) => {
                store.close();
                Some(format!("{name}: Rust opened the profile, Python {want}"))
            }
            (Err(error), None) => Some(format!("{name}: Rust refused with {error:?}, Python opened it")),
        };
        failures.extend(failure);
    }
    assert!(failures.is_empty(), "{} cases differ:\n{}", failures.len(), failures.join("\n"));
}

/// The verifier's refusal of `base` damaged by `sql`, as the stored verifier gives it directly.
fn refusal(name: &str, base_name: &str, sql: &[&str]) -> sylvia_store::StoreError {
    let folder = common::work_folder(&format!("stored-authority-record-{name}"));
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, base(base_name)).unwrap();
    let connection = rusqlite::Connection::open(&database).unwrap();
    connection.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON").unwrap();
    for statement in sql {
        connection.execute_batch(statement).unwrap();
    }
    sylvia_store::stored::verify_stored_authority(&connection).expect_err("the damage is refused")
}

/// Table, key, campaign and column of the record a refusal names.
fn named(
    error: &sylvia_store::StoreError,
) -> (Option<&str>, Vec<serde_json::Value>, Option<&str>, Option<&str>) {
    let record = error.record().unwrap_or_else(|| panic!("the refusal names no record: {error:?}"));
    (record.table.as_deref(), record.key.clone(), record.campaign_id.as_deref(), record.column.as_deref())
}

#[test]
fn a_refusal_names_the_damaged_record() {
    let state = refusal("state", "story", &["UPDATE campaign_state SET value_json = '{not json'"]);
    let (table, key, campaign, column) = named(&state);
    assert_eq!(
        (table, campaign, column),
        (Some("campaign_state"), Some("campaign-story"), Some("value_json"))
    );
    assert_eq!(key.len(), 3, "campaign, namespace and key: {key:?}");

    let lock = refusal(
        "lock",
        "story",
        &["UPDATE campaigns SET lock_hash = '[]' WHERE campaign_id = 'campaign-story'"],
    );
    assert_eq!(
        named(&lock),
        (
            Some("campaigns"),
            vec![serde_json::json!("campaign-story")],
            Some("campaign-story"),
            Some("lock_hash")
        )
    );

    // Whichever check refuses first (here the active session, whose campaign is paused),
    // the refusal names the campaign, for startup to set aside.
    let lifecycle = refusal(
        "lifecycle",
        "story",
        &["UPDATE campaigns SET lifecycle = 'paused' WHERE campaign_id = 'campaign-story'"],
    );
    let (_, _, campaign, _) = named(&lifecycle);
    assert_eq!(campaign, Some("campaign-story"));
    assert_eq!(lifecycle.rejection().unwrap().message, "Saved campaign records failed an integrity check");
}
