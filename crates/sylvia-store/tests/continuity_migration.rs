//! Schema 9's continuity migration over legacy DM evidence against Python
//! (`tests/vectors/continuity_migration.json`, written by
//! `generate_continuity_migration_vectors.py` on
//! `test_campaign_continuity_migration_materializes_legacy_session_evidence`'s fixture): the same
//! setup, `apply_continuity_migration` inside `BEGIN IMMEDIATE`, and every table's rows must be
//! Python's; a rollback leaves no continuity table.

mod common;

use rusqlite::types::Value;
use rusqlite::Connection;
use sylvia_base::Json;

fn parameter(value: &Json) -> Value {
    match value {
        Json::String(text) => Value::Text(text.clone()),
        Json::Number(number) => Value::Integer(number.as_i64().expect("an integer parameter")),
        other => panic!("unexpected parameter {other}"),
    }
}

#[test]
fn legacy_evidence_materializes_as_python_writes_it() {
    let record = common::read_json("tests/vectors/continuity_migration.json");
    let connection = Connection::open_in_memory().unwrap();
    connection.execute_batch("PRAGMA foreign_keys = ON").unwrap();
    for step in record["setup"].as_array().unwrap() {
        let parameters: Vec<Value> = step["parameters"].as_array().unwrap().iter().map(parameter).collect();
        connection.execute(step["sql"].as_str().unwrap(), rusqlite::params_from_iter(parameters)).unwrap();
    }
    connection.execute_batch("BEGIN IMMEDIATE").unwrap();
    sylvia_store::migrations::apply_continuity_migration(&connection).unwrap();
    assert!(!connection.is_autocommit(), "the migration stays in the caller's transaction");
    let want = record["rows"].as_object().unwrap();
    let tables: Vec<String> =
        common::rows(&connection, "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .into_iter()
            .map(|row| row[0].as_str().unwrap().to_owned())
            .collect();
    assert_eq!(tables, want.keys().cloned().collect::<Vec<_>>());
    for table in &tables {
        let got = common::rows(&connection, &format!("SELECT * FROM \"{table}\" ORDER BY rowid"));
        assert_eq!(Json::Array(got), want[table], "{table}");
    }
    connection.execute_batch("ROLLBACK").unwrap();
    let left = common::rows(
        &connection,
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'campaign_continuity_records'",
    );
    assert!(left.is_empty(), "the rollback leaves no continuity table");
}
