//! `test_owner_upgrades_v9_campaign_and_independent_chat_without_changing_history` against Python
//! (`tests/vectors/interview_upgrade`, written by `generate_interview_upgrade_vectors.py`): a
//! schema-9 profile with an Interview and an independent Builder chat, opened by the Rust owner,
//! reaches Python's upgraded database (schema and every row), with its pre-migration copy kept.

mod common;

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::Path;
use sylvia_base::Json;
use sylvia_store::AuthorityStore;

fn gunzip(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/interview_upgrade").join(name);
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_end(&mut bytes).unwrap();
    bytes
}

/// The schema rows, then every table's rows sorted.
fn contents(path: &Path) -> Vec<(String, Json)> {
    let connection =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut out = vec![("sqlite_master".to_owned(), Json::Array(common::schema_rows(&connection)))];
    for table in
        common::rows(&connection, "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
    {
        let table = table[0].as_str().unwrap().to_owned();
        let mut rows = common::rows(&connection, &format!("SELECT * FROM \"{table}\""));
        rows.sort_by_key(Json::to_string);
        out.push((table, Json::Array(rows)));
    }
    out.push(("user_version".to_owned(), common::rows(&connection, "PRAGMA user_version")[0][0].clone()));
    out
}

#[test]
fn a_v9_interview_profile_upgrades_as_pythons_owner_upgrades_it() {
    let folder = common::work_folder("interview-upgrade");
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip("v9.sqlite3.gz")).unwrap();
    let mut store =
        AuthorityStore::open_for_application_owner(&database, None).expect("the v9 profile upgrades");
    store.close();
    assert!(folder.join("migration-sources").join("authority.pre-migration-v9.sqlite3").is_file());
    let python = folder.join("python.sqlite3");
    std::fs::write(&python, gunzip("upgraded.sqlite3.gz")).unwrap();
    let (rust, python) = (contents(&database), contents(&python));
    assert_eq!(
        rust.iter().map(|(name, _)| name).collect::<Vec<_>>(),
        python.iter().map(|(name, _)| name).collect::<Vec<_>>()
    );
    for ((name, got), (_, want)) in rust.iter().zip(&python) {
        assert_eq!(got, want, "{name} differs from Python's upgrade");
    }
}
