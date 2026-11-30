//! `test_actual_owner_startup_prepares_fresh_schema_before_bundles`: the built owner, launched on
//! a fresh profile, finishes the fresh schema before it preinstalls the bundled packages. Python
//! observes the schema version from inside each preinstall; here the order shows in what the
//! launch leaves: the pre-migration copy of the fresh schema-3 profile holds no package at all,
//! and the profile itself is at schema 12 with both bundled candidates.

use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

fn count(path: &std::path::Path, query: &str) -> i64 {
    let connection =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    connection.query_row(query, [], |row| row.get(0)).unwrap()
}

#[test]
fn a_fresh_owner_migrates_before_it_preinstalls_the_bundles() {
    let root = std::env::temp_dir().join(format!("sylvia-owner-startup-order-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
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
        "database_path": database, "owner_id": "startup-order-test",
    });
    stdin.write_all(format!("{envelope}\n").as_bytes()).unwrap();
    stdin.flush().unwrap();
    let mut first = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut first).unwrap();
    drop(stdin);
    child.wait().unwrap();
    assert!(first.contains(r#""type":"ready""#), "the owner is ready: {first}");

    let backup = root.join("migration-sources").join("authority.pre-migration-v3.sqlite3");
    assert!(backup.is_file(), "the fresh schema's pre-migration copy");
    assert_eq!(count(&backup, "PRAGMA user_version"), 3);
    assert_eq!(
        count(&backup, "SELECT COUNT(*) FROM package_candidates"),
        0,
        "no bundle before the migration"
    );
    assert_eq!(count(&database, "PRAGMA user_version"), 12);
    assert_eq!(count(&database, "SELECT COUNT(*) FROM package_candidates"), 2, "both bundles after it");
    let _ = std::fs::remove_dir_all(&root);
}
