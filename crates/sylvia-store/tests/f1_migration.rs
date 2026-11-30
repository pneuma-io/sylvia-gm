//! An exact F1 database (`_f1_seed`) migrated at startup against Python (`tests/vectors/f1_migration`,
//! written by `generate_f1_migration_vectors.py`): `test_f2_migrates_an_exact_f1_database_without_changing_its_f1_snapshot`
//! and `test_f3_migrates_exact_f2_schema_without_inventing_missing_package_bytes`. The Rust owner
//! reaches Python's migrated database, schema and every row: migrations 2 and 3 recorded, the F1
//! rows unchanged, and no package bytes invented.

mod common;

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::Path;
use sylvia_base::Json;
use sylvia_store::AuthorityStore;

fn gunzip(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/f1_migration").join(name);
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
fn an_exact_f1_database_migrates_as_pythons_owner_migrates_it() {
    let folder = common::work_folder("f1-migration");
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip("f1.sqlite3.gz")).unwrap();
    let mut store =
        AuthorityStore::open_for_application_owner(&database, None).expect("the F1 database migrates");
    store.close();
    let python = folder.join("python.sqlite3");
    std::fs::write(&python, gunzip("migrated.sqlite3.gz")).unwrap();
    let (rust, python) = (contents(&database), contents(&python));
    assert_eq!(
        rust.iter().map(|(name, _)| name).collect::<Vec<_>>(),
        python.iter().map(|(name, _)| name).collect::<Vec<_>>()
    );
    for ((name, got), (_, want)) in rust.iter().zip(&python) {
        assert_eq!(got, want, "{name} differs from Python's migration");
    }
}
