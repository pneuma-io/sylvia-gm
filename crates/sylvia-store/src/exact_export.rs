//! The copy a Builder repair starts from, and the backup it keeps: one campaign's rows exactly as
//! they are saved, damage included (`docs/design/campaign-repair.md` section 4).
//!
//! A portable export ([`crate::export_writer`]) is made to be shared and imported, so it validates
//! what it wrote, keeps to the archive's limits and leaves some evidence out. A repair can't use
//! it: the campaign that needs one is the campaign it refuses. This copy has the same members and
//! row format, and
//!
//! - refuses no row and changes none, whatever it holds;
//! - lists a value with no JSON text (bytes, text that isn't UTF-8, an infinite number) in
//!   [`UNREADABLE_MEMBER`] byte for byte, its row holding the nearest readable text;
//! - leaves out a package file whose saved bytes are missing or damaged, and names it in
//!   [`ExactExport::missing_blobs`];
//! - is not validated. An undamaged campaign's copy passes a recovery's validation, and a damaged
//!   one's fails it, which is what the repair's check reports.

use crate::archive_row::{remade_manifest_bytes, ArchiveMember};
use crate::authority_store::AuthorityStore;
use crate::campaign_archive::{
    canonical_authority_record, source_authority_schema_claim_sha256, CapturedRows, FORMAT_ID,
    PRIVATE_MEMBER_NAME, PRODUCT_GENERATION, PRODUCT_ID, SCHEMA_EXTENSION_FIELDS,
    SOURCE_AUTHORITY_SCHEMA_VERSION, TABLES,
};
use crate::error::{rejected, StoreError, StoreResult};
use crate::export::export_relation_predicates;
use crate::export_writer::fixed_zip_info;
use crate::json_text::object;
use crate::private_records;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OptionalExtension};
use std::fs::File;
use std::path::Path;
use sylvia_base::hash::sha256_hex;
use sylvia_base::json::{self, Dump};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::package_archive::zipfile_write::StreamingZipWriter;

/// The member listing each saved value that has no JSON text, one JSON line each: its `table`,
/// `key` and `column`, its SQLite `type`, and its bytes as `hex`.
pub const UNREADABLE_MEMBER: &str = "unreadable-values.jsonl";

/// What an exact copy holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExactExport {
    pub captured_revision: i64,
    /// The package files the campaign names whose saved bytes are missing or damaged.
    pub missing_blobs: Vec<String>,
    /// How many saved values are listed in [`UNREADABLE_MEMBER`].
    pub unreadable_values: usize,
}

/// One saved value as JSON, and its SQLite type and bytes when JSON can't hold it.
fn saved_value(value: ValueRef<'_>) -> (Json, Option<(&'static str, Vec<u8>)>) {
    let lossy = |bytes: &[u8]| Json::String(String::from_utf8_lossy(bytes).into_owned());
    match value {
        ValueRef::Null => (Json::Null, None),
        ValueRef::Integer(number) => (Json::from(number), None),
        ValueRef::Real(number) if number.is_finite() => (Json::from(number), None),
        ValueRef::Real(number) => (Json::Null, Some(("real", number.to_be_bytes().to_vec()))),
        ValueRef::Text(bytes) => match std::str::from_utf8(bytes) {
            Ok(text) => (Json::String(text.to_owned()), None),
            Err(_) => (lossy(bytes), Some(("text", bytes.to_vec()))),
        },
        ValueRef::Blob(bytes) => (lossy(bytes), Some(("blob", bytes.to_vec()))),
    }
}

/// A query's rows as objects of `columns`, each with the columns JSON couldn't hold.
#[allow(clippy::type_complexity)]
fn saved_rows(
    connection: &Connection,
    query: &str,
    columns: &[&str],
    parameters: &[String],
) -> StoreResult<Vec<(JsonMap, Vec<(String, &'static str, Vec<u8>)>)>> {
    let mut statement = connection.prepare(query)?;
    let mut rows = statement.query(rusqlite::params_from_iter(parameters))?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        let (mut object, mut unreadable) = (JsonMap::new(), Vec::new());
        for (index, column) in columns.iter().enumerate() {
            let (value, raw) = saved_value(row.get_ref(index)?);
            object.insert((*column).to_owned(), value);
            if let Some((kind, bytes)) = raw {
                unreadable.push(((*column).to_owned(), kind, bytes));
            }
        }
        found.push((object, unreadable));
    }
    Ok(found)
}

fn quoted(columns: &[&str]) -> String {
    columns.iter().map(|column| format!("\"{column}\"")).collect::<Vec<_>>().join(", ")
}

/// The rows of `table`, a store-wide list, as the manifest's provenance holds them.
fn provenance_rows(connection: &Connection, table: &str, columns: &[&str]) -> StoreResult<Json> {
    let query = format!("SELECT {} FROM {table} ORDER BY 1", quoted(columns));
    let rows = saved_rows(connection, &query, columns, &[])?;
    Ok(Json::Array(rows.into_iter().map(|(row, _)| Json::Object(row)).collect()))
}

/// The revision a repair compares: the campaign row's, or its newest recorded revision when that
/// one doesn't read as a number. `None` when there is no such campaign.
pub(crate) fn saved_revision(connection: &Connection, campaign_id: &str) -> StoreResult<Option<i64>> {
    let one = |query: &str| -> StoreResult<Option<Json>> {
        let rows = saved_rows(connection, query, &["revision"], &[campaign_id.to_owned()])?;
        Ok(rows.into_iter().next().and_then(|(mut row, _)| row.shift_remove("revision")))
    };
    let Some(revision) = one("SELECT revision FROM campaigns WHERE campaign_id = ?")? else {
        return Ok(None);
    };
    if let Some(revision) = revision.as_i64() {
        return Ok(Some(revision));
    }
    let newest = one("SELECT MAX(resulting_revision) FROM campaign_revisions \
         WHERE campaign_id = ? AND typeof(resulting_revision) = 'integer'")?;
    Ok(Some(newest.and_then(|value| value.as_i64()).unwrap_or(0)))
}

/// The archive being written and the members it holds so far.
struct Archive {
    zip: StreamingZipWriter<File>,
    members: Vec<ArchiveMember>,
}

impl Archive {
    fn write(&mut self, name: &str, chunks: &[&[u8]], sha256: String) -> StoreResult<()> {
        let failed = |error: &dyn std::fmt::Display| StoreError::Other(format!("Exact copy failed: {error}"));
        let byte_count: usize = chunks.iter().map(|chunk| chunk.len()).sum();
        let mut member =
            self.zip.open_member(fixed_zip_info(name), byte_count as u64).map_err(|error| failed(&error))?;
        for chunk in chunks {
            member.write(chunk).map_err(|error| failed(&error))?;
        }
        member.close().map_err(|error| failed(&error))?;
        self.members.push(ArchiveMember { name: name.to_owned(), byte_count: byte_count as i64, sha256 });
        Ok(())
    }

    fn write_whole(&mut self, name: &str, data: &[u8]) -> StoreResult<()> {
        self.write(name, &[data], sha256_hex(data))
    }
}

impl AuthorityStore {
    /// Write the exact copy of `campaign_id` to `target`, a file in a folder only Sylvia uses, in
    /// one read of the store, with the providers' private records when `include_private`. A copy that
    /// fails leaves no file.
    pub fn export_campaign_exact(
        &self,
        campaign_id: &str,
        target: &Path,
        include_private: bool,
    ) -> StoreResult<ExactExport> {
        let connection = self.connect_read_only()?;
        connection.execute_batch("BEGIN")?;
        let written = write_exact(&connection, campaign_id, target, include_private);
        // The transaction only read, so ending it changes nothing.
        let _ = connection.execute_batch("ROLLBACK");
        if written.is_err() {
            let _ = std::fs::remove_file(target);
        }
        written
    }
}

fn write_exact(
    connection: &Connection,
    campaign_id: &str,
    target: &Path,
    include_private: bool,
) -> StoreResult<ExactExport> {
    let Some(captured_revision) = saved_revision(connection, campaign_id)? else {
        return Err(rejected("Campaign is unavailable", "command_rejected"));
    };
    let (mut authority, mut unreadable, mut unreadable_values) = (Vec::new(), Vec::new(), 0);
    let mut captured = Vec::new();
    let predicates = export_relation_predicates(campaign_id);
    for table in TABLES {
        let (clause, parameters) =
            &predicates.iter().find(|(name, _)| *name == table.name).expect("every table").1;
        let query = format!(
            "SELECT {} FROM \"{}\" WHERE {clause} ORDER BY {}",
            quoted(table.columns),
            table.name,
            quoted(table.keys)
        );
        let mut rows = Vec::new();
        for (row, damaged) in saved_rows(connection, &query, table.columns, parameters)? {
            for (column, kind, bytes) in damaged {
                let key: Vec<Json> =
                    table.keys.iter().map(|name| row.get(*name).cloned().unwrap_or(Json::Null)).collect();
                let line: Json = object([
                    ("table", table.name.into()),
                    ("key", Json::Array(key)),
                    ("column", column.into()),
                    ("type", kind.into()),
                    ("hex", hex::encode(bytes).into()),
                ]);
                unreadable.extend(line.to_string().into_bytes());
                unreadable.push(b'\n');
                unreadable_values += 1;
            }
            authority.extend(canonical_authority_record(table.name, &row));
            rows.push(row);
        }
        captured.push((table.name, rows));
    }
    let rows = CapturedRows(captured);

    let file = File::create(target)?;
    let mut archive = Archive { zip: StreamingZipWriter::new(file)?, members: Vec::new() };
    archive.write_whole("authority.jsonl", &authority)?;
    let mut missing_blobs = Vec::new();
    for row in rows.get("package_blobs") {
        let Some(sha256) = row.get("blob_sha256").and_then(Json::as_str) else { continue };
        match crate::packages::verify_blob(connection, sha256) {
            Ok(chunks) => {
                let chunks: Vec<&[u8]> = chunks.iter().map(Vec::as_slice).collect();
                archive.write(&format!("blobs/{sha256}"), &chunks, sha256.to_owned())?;
            }
            Err(_) => missing_blobs.push(sha256.to_owned()),
        }
    }
    if include_private {
        archive.write_whole(PRIVATE_MEMBER_NAME, &private_member(connection, campaign_id)?)?;
    }
    let migrations =
        provenance_rows(connection, "schema_migrations", &["version", "applied_name", "sql_sha256"])?;
    let extensions = provenance_rows(connection, "authority_schema_extensions", &SCHEMA_EXTENSION_FIELDS)?;
    let base: Json = object([
        ("format_id", FORMAT_ID.into()),
        ("product_id", PRODUCT_ID.into()),
        ("product_generation", PRODUCT_GENERATION.into()),
        ("source_authority_schema_version", SOURCE_AUTHORITY_SCHEMA_VERSION.into()),
        (
            "source_authority_schema_identity_sha256",
            source_authority_schema_claim_sha256(SOURCE_AUTHORITY_SCHEMA_VERSION).into(),
        ),
        (
            "migration_provenance",
            object([("schema_migrations", migrations), ("schema_extensions", extensions)]),
        ),
        ("campaign_id", campaign_id.into()),
        ("captured_revision", captured_revision.into()),
    ]);
    // The manifest names the members an import reads. The unreadable values are for a person or a
    // later repair, so they follow it unlisted, and only a damaged campaign's copy has them.
    let manifest = remade_manifest_bytes(&base, &rows, &archive.members);
    archive.write_whole("manifest.json", &manifest)?;
    if !unreadable.is_empty() {
        archive.write_whole(UNREADABLE_MEMBER, &unreadable)?;
    }
    archive.zip.finish()?.sync_all()?;
    Ok(ExactExport { captured_revision, missing_blobs, unreadable_values })
}

impl AuthorityStore {
    /// The package file `sha256` from this library, or `None` when it isn't here whole.
    pub fn whole_package_file(&self, sha256: &str) -> StoreResult<Option<Vec<u8>>> {
        match crate::packages::verify_blob(&self.connect_read_only()?, sha256) {
            Ok(chunks) => Ok(Some(chunks.concat())),
            Err(error) if error.rejection().is_some() => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Whether a campaign with this id is saved here, archived ones included, whatever state its
    /// rows are in.
    pub fn holds_campaign(&self, campaign_id: &str) -> StoreResult<bool> {
        let connection = self.connect_read_only()?;
        let found = connection
            .query_row("SELECT 1 FROM campaigns WHERE campaign_id = ?", [campaign_id], |_| Ok(()))
            .optional()?;
        Ok(found.is_some())
    }
}

/// The GM's private records of the campaign's sessions, a line each, unchecked.
fn private_member(connection: &Connection, campaign_id: &str) -> StoreResult<Vec<u8>> {
    let fields =
        private_records::FIELDS.iter().map(|name| format!("p.{name}")).collect::<Vec<_>>().join(", ");
    let query = format!(
        "SELECT {fields} FROM provider_private_records p JOIN agent_sessions s \
         ON s.session_id = p.agent_session_id WHERE s.campaign_id = ? ORDER BY p.rowid"
    );
    let mut member = Vec::new();
    for (row, _) in saved_rows(connection, &query, &private_records::FIELDS, &[campaign_id.to_owned()])? {
        member.extend(json::dump_bytes(&Json::Object(row), Dump::CANONICAL.sorted(false)));
        member.push(b'\n');
    }
    Ok(member)
}
