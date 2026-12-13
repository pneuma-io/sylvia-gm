//! Shared helpers: a work folder per test and the database state the fixtures record.

#![allow(dead_code, reason = "each test binary uses only part of this shared module")]

use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use sylvia_base::hash::sha256_hex;
use sylvia_base::json::{dumps, Dump};
use sylvia_base::{Json, JsonMap};

/// A fresh, empty folder under Cargo's per-test temporary root.
pub fn work_folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-store").join(name);
    // A folder left by an earlier run must go, or its files would look like this run's.
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::NotFound,
            "cannot clear the old work folder {}: {error}",
            folder.display()
        );
    }
    std::fs::create_dir_all(&folder).expect("work folder");
    folder
}

pub fn read_json(relative: &str) -> Json {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    serde_json::from_str(&text).expect("valid JSON")
}

fn value(value: ValueRef<'_>) -> Json {
    match value {
        ValueRef::Null => Json::Null,
        ValueRef::Integer(number) => number.into(),
        ValueRef::Real(number) => serde_json::Number::from_f64(number).map_or(Json::Null, Json::Number),
        ValueRef::Text(text) => Json::String(String::from_utf8_lossy(text).into_owned()),
        ValueRef::Blob(bytes) => Json::String(format!("<blob {}>", bytes.len())),
    }
}

pub fn rows(connection: &Connection, query: &str) -> Vec<Json> {
    let mut statement = connection.prepare(query).expect(query);
    let width = statement.column_count();
    let mut out = Vec::new();
    let mut rows = statement.query([]).expect(query);
    while let Some(row) = rows.next().expect(query) {
        out.push(Json::Array((0..width).map(|index| value(row.get_ref(index).unwrap())).collect()));
    }
    out
}

/// `sqlite_master` rows `[type, name, tbl_name, sql]` in `type, name` order.
pub fn schema_rows(connection: &Connection) -> Vec<Json> {
    rows(connection, "SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY type, name")
}

/// SHA-256 of the rows' default JSON text, the recorded schema digest.
pub fn schema_digest(rows: &[Json]) -> String {
    sha256_hex(dumps(&Json::Array(rows.to_vec()), Dump::DEFAULT).as_bytes())
}

/// The schema state recorded for the database in `folder`.
pub fn state(folder: &Path) -> Json {
    let database = folder.join("authority.sqlite3");
    let connection =
        Connection::open_with_flags(&database, OpenFlags::SQLITE_OPEN_READ_ONLY).expect("open state");
    let names: Vec<String> = rows(&connection, "SELECT name FROM sqlite_master")
        .into_iter()
        .map(|row| row[0].as_str().unwrap_or_default().to_owned())
        .collect();
    let mut result = JsonMap::new();
    result.insert("user_version".into(), rows(&connection, "PRAGMA user_version")[0][0].clone());
    result.insert("journal_mode".into(), rows(&connection, "PRAGMA journal_mode")[0][0].clone());
    result.insert("schema".into(), Json::String(schema_digest(&schema_rows(&connection))));
    result.insert(
        "schema_migrations".into(),
        Json::Array(rows(&connection, "SELECT * FROM schema_migrations ORDER BY rowid")),
    );
    result.insert(
        "authority_schema_extensions".into(),
        if names.iter().any(|name| name == "authority_schema_extensions") {
            Json::Array(rows(&connection, "SELECT * FROM authority_schema_extensions ORDER BY rowid"))
        } else {
            Json::Null
        },
    );
    drop(connection);
    let sources = folder.join("migration-sources");
    let mut listed: Vec<String> = if sources.exists() {
        std::fs::read_dir(&sources)
            .expect("list migration sources")
            .map(|entry| entry.expect("entry").file_name().to_string_lossy().into_owned())
            .collect()
    } else {
        Vec::new()
    };
    listed.sort();
    result.insert("migration_sources".into(), Json::Array(listed.into_iter().map(Json::String).collect()));
    Json::Object(result)
}

/// Recorded outcomes the store deliberately differs from (`docs/rust-port/differences.md`, "Value
/// parsing: sylvia-store"). 0.4.1 compared and converted stored values loosely (`true == 1`,
/// `1 == 1.0`, `"8"` read as 8, a string iterated as a list); the store reads them by type, so
/// each case below, a value of the wrong type in a saved record, an archive or a request, now
/// gets the outcome given here. `(test, case, outcome)`.
const INTENDED: &[(&str, &str, &str)] = &[
    (
        "archive_validation",
        "manifest_format_version_true",
        r#"{"error":"CommandRejected","code":"portable_export_invalid_manifest","message":"Portable campaign export is invalid"}"#,
    ),
    (
        "archive_validation",
        "manifest_member_size_text",
        r#"{"error":"CommandRejected","code":"portable_export_invalid_archive","message":"Portable campaign export is invalid"}"#,
    ),
    (
        "campaign_archive",
        "migration_version_true",
        r#"{"error":"CommandRejected","code":"portable_export_invalid_migration_provenance"}"#,
    ),
    (
        "campaign_archive",
        "migration_version_float",
        r#"{"error":"CommandRejected","code":"portable_export_invalid_migration_provenance"}"#,
    ),
    (
        "legacy_builder_store",
        "existing-same-receipt-spaced",
        r#"{"error":"CommandRejected","code":"command_rejected","message":"Builder migration found an existing independent workspace"}"#,
    ),
    (
        "plan_readers",
        "structure_string #1 \"read_campaign_ending\"",
        r#"{"ok":{"ending_id":"end-quiet","after_message_id":"canonical-2","act_number":0,"plan_title":"The Drowned Bell","open_world":false,"has_after_story":false,"choice":"epilogue"}}"#,
    ),
    (
        "plan_readers",
        "structure_string #2 \"read_campaign_endings\"",
        r#"{"ok":[{"ending_id":"end-quiet","after_message_id":"canonical-2","act_number":0,"plan_title":"The Drowned Bell","open_world":false,"has_after_story":false,"choice":"epilogue"}]}"#,
    ),
    (
        "plan_readers",
        "structure_object #1 \"read_campaign_ending\"",
        r#"{"ok":{"ending_id":"end-quiet","after_message_id":"canonical-2","act_number":0,"plan_title":"The Drowned Bell","open_world":false,"has_after_story":false,"choice":"epilogue"}}"#,
    ),
    (
        "plan_readers",
        "structure_object #2 \"read_campaign_endings\"",
        r#"{"ok":[{"ending_id":"end-quiet","after_message_id":"canonical-2","act_number":0,"plan_title":"The Drowned Bell","open_world":false,"has_after_story":false,"choice":"epilogue"}]}"#,
    ),
    (
        "plan_readers",
        "structure_number #1 \"read_campaign_ending\"",
        r#"{"ok":{"ending_id":"end-quiet","after_message_id":"canonical-2","act_number":0,"plan_title":"The Drowned Bell","open_world":false,"has_after_story":false,"choice":"epilogue"}}"#,
    ),
    (
        "plan_readers",
        "structure_number #2 \"read_campaign_endings\"",
        r#"{"ok":[{"ending_id":"end-quiet","after_message_id":"canonical-2","act_number":0,"plan_title":"The Drowned Bell","open_world":false,"has_after_story":false,"choice":"epilogue"}]}"#,
    ),
    ("plan_readers", "structure_number #0 \"read_act_markers\"", r#"{"ok":[]}"#),
    // A saved act identity that is not text is a damaged Plan (differences.md VD1, sylvia-domain).
    (
        "plan_readers",
        "structure_duplicates #1 \"read_campaign_ending\"",
        r#"{"error":"TypeError","message":"JSON number is not text"}"#,
    ),
    (
        "plan_readers",
        "structure_duplicates #2 \"read_campaign_endings\"",
        r#"{"error":"TypeError","message":"JSON number is not text"}"#,
    ),
    (
        "sessions",
        "agent_sessions #8 \"append_agent_message\"",
        r#"{"error":"IdempotencyConflict","code":"idempotency_conflict","message":"Agent message identity payload does not match"}"#,
    ),
    (
        "stored_authority",
        "action_result_float_total",
        r#"{"error":"SchemaIdentityError","code":"schema_identity_mismatch","message":"Saved campaign records failed an integrity check"}"#,
    ),
    (
        "stored_authority",
        "action_result_integer_success",
        r#"{"error":"SchemaIdentityError","code":"schema_identity_mismatch","message":"Saved campaign records failed an integrity check"}"#,
    ),
    (
        "stored_authority",
        "receipt_result_float_total",
        r#"{"error":"SchemaIdentityError","code":"schema_identity_mismatch","message":"Saved campaign records failed an integrity check"}"#,
    ),
    (
        "stored_authority",
        "result_revision_float",
        r#"{"error":"SchemaIdentityError","code":"schema_identity_mismatch","message":"Campaign operation result authority is invalid"}"#,
    ),
    (
        "stored_authority",
        "receipt_provenance_version_true",
        r#"{"error":"SchemaIdentityError","code":"schema_identity_mismatch","message":"Authority stored recovery receipt integrity is invalid"}"#,
    ),
    (
        "stored_authority",
        "receipt_result_revision_text",
        r#"{"error":"SchemaIdentityError","code":"schema_identity_mismatch","message":"Recovery receipt result is corrupt"}"#,
    ),
];

/// The outcome a case now has instead of the recorded one, when it is one of [`INTENDED`].
pub fn intended(test: &str, case: &str) -> Option<Json> {
    INTENDED
        .iter()
        .find(|(t, c, _)| *t == test && *c == case)
        .map(|(_, _, outcome)| sylvia_base::json::loads(outcome).expect("an intended outcome is JSON"))
}
