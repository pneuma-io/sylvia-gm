//! Recovering one staged portable campaign into this profile's authority: the collision plan,
//! the inserts in one transaction with the recovery receipt, and the resolution of a commit
//! whose outcome is uncertain.
//!
//! Each staged value is read into the value SQLite stores for it at the boundary ([`sql_value`])
//! and compared with stored rows as SQLite compares values ([`same`]).

use crate::authority_store::AuthorityStore;
use crate::campaign_archive::{FORMAT_ID, FORMAT_VERSION, PRODUCT_GENERATION, PRODUCT_ID, TABLES};
use crate::error::{rejected, schema_identity, StoreError, StoreResult};
use crate::guided_start::{campaign_operation_hit_on, insert_campaign_operation, NewOperation};
use crate::json_text::{json_string, object};
use crate::labelled_entries::SessionEntry;
use crate::recovery::{receipt_result, result_json, verify_recovery_receipts, CampaignRecoveryResult};
use crate::recovery_staging::{recovery_failure, uncaught, StagedCampaignArchive};
use crate::rows::{exists, named_rows, stored_text, value_int, Named};
use crate::schema::{self, CAMPAIGN_SCHEMA_VERSION};
use crate::stored_construction::OperationResult;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension};
use sylvia_base::hash::sha256_hex;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{CampaignLifecycleResult, LifecycleState, WriterRole};
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::session::LabelledEntryContent;

/// Every primary and unique identity of each recovered relation, the primary first.
const RELATION_UNIQUE_KEYS: &[(&str, &[&[&str]])] = &[
    ("campaigns", &[&["campaign_id"]]),
    ("campaign_lifecycle_state", &[&["campaign_id"]]),
    ("campaign_lifecycle_transitions", &[&["operation_id"], &["campaign_id", "resulting_revision"]]),
    ("campaign_operations", &[&["operation_id"]]),
    (
        "campaign_constructions",
        &[
            &["campaign_id"],
            &["confirmation_operation_id"],
            &["begin_operation_id"],
            &["completion_operation_id"],
        ],
    ),
    (
        "campaign_continuity_records",
        &[&["campaign_id", "sequence"], &["campaign_id", "entry_id"], &["operation_id"]],
    ),
    ("campaign_revisions", &[&["campaign_id", "revision"]]),
    (
        "campaign_package_memberships",
        &[&["campaign_id", "package_id", "version", "sha256"], &["campaign_id", "load_order"]],
    ),
    ("participants", &[&["campaign_id", "participant_id"]]),
    ("participant_quarantines", &[&["campaign_id", "participant_id"]]),
    ("campaign_state_namespace_owners", &[&["campaign_id", "namespace"]]),
    ("campaign_state", &[&["campaign_id", "namespace", "state_key"]]),
    ("turns", &[&["campaign_id", "turn_id"]]),
    ("actions", &[&["campaign_id", "action_id"]]),
    ("idempotency_records", &[&["campaign_id", "idempotency_key"]]),
    ("pending_mechanics_actions", &[&["campaign_id"], &["campaign_id", "action_id"]]),
    ("pending_mechanics_action_aliases", &[&["campaign_id", "idempotency_key"]]),
    ("mechanics_choice_resolutions", &[&["campaign_id", "resolution_id"], &["campaign_id", "action_id"]]),
    ("canonical_events", &[&["campaign_id", "sequence"], &["campaign_id", "attempt_id", "attempt_ordinal"]]),
    (
        "narration_interruptions",
        &[
            &["campaign_id", "interruption_id"],
            &["campaign_id", "failed_attempt_id"],
            &["campaign_id", "resolving_retry_id"],
        ],
    ),
    ("mutations", &[&["campaign_id", "action_id", "ordinal"]]),
    ("consequences", &[&["campaign_id", "action_id", "ordinal"]]),
    ("campaign_locks", &[&["lock_id"]]),
    ("campaign_lock_memberships", &[&["lock_id", "closure_order"], &["lock_id", "package_id"]]),
    ("package_activations", &[&["activation_id"]]),
    (
        "campaign_plans",
        &[&["plan_id"], &["campaign_id", "plan_revision"], &["campaign_id", "resulting_campaign_revision"]],
    ),
    ("builder_dm_handoffs", &[&["handoff_id"], &["campaign_id"], &["dm_session_id"]]),
    ("agent_sessions", &[&["session_id"]]),
    ("agent_session_messages", &[&["session_id", "sequence"], &["session_id", "message_id"]]),
    ("package_candidates", &[&["candidate_id"], &["install_id"]]),
    ("package_candidate_memberships", &[&["candidate_id", "closure_order"], &["candidate_id", "package_id"]]),
    ("package_staging", &[&["install_id"]]),
    ("packages", &[&["package_id", "version", "sha256"]]),
    (
        "package_dependencies",
        &[
            &["package_id", "version", "sha256", "dependency_order"],
            &["package_id", "version", "sha256", "dependency_id"],
        ],
    ),
    ("package_manifests", &[&["package_id", "version", "content_sha256"]]),
    (
        "package_manifest_files",
        &[
            &["package_id", "version", "content_sha256", "file_order"],
            &["package_id", "version", "content_sha256", "portable_path"],
        ],
    ),
    (
        "package_exact_dependencies",
        &[
            &["package_id", "version", "content_sha256", "dependency_order"],
            &["package_id", "version", "content_sha256", "dependency_namespace"],
        ],
    ),
    (
        "package_capabilities",
        &[
            &["package_id", "version", "content_sha256", "capability_order"],
            &["package_id", "version", "content_sha256", "capability"],
        ],
    ),
    (
        "package_tools",
        &[
            &["package_id", "version", "content_sha256", "tool_order"],
            &["package_id", "version", "content_sha256", "tool_name"],
        ],
    ),
    (
        "package_prompt_fragments",
        &[
            &["package_id", "version", "content_sha256", "surface_order"],
            &["package_id", "version", "content_sha256", "fragment_id"],
        ],
    ),
    (
        "package_ui_surfaces",
        &[
            &["package_id", "version", "content_sha256", "surface_order"],
            &["package_id", "version", "content_sha256", "surface_id"],
        ],
    ),
    (
        "package_participant_artifacts",
        &[
            &["package_id", "version", "content_sha256", "artifact_order"],
            &["package_id", "version", "content_sha256", "kind"],
        ],
    ),
    ("package_blobs", &[&["blob_sha256"]]),
    ("package_blob_chunks", &[&["blob_sha256", "chunk_order"]]),
    ("package_staging_chunks", &[&["install_id", "file_order", "chunk_order"]]),
];

/// Package content a recovered campaign may share with existing authority.
const REUSABLE_TABLES: [&str; 16] = [
    "package_candidates",
    "package_candidate_memberships",
    "package_staging",
    "packages",
    "package_dependencies",
    "package_manifests",
    "package_manifest_files",
    "package_exact_dependencies",
    "package_capabilities",
    "package_tools",
    "package_prompt_fragments",
    "package_ui_surfaces",
    "package_participant_artifacts",
    "package_blobs",
    "package_blob_chunks",
    "package_staging_chunks",
];

const BLOB_CHUNK_COLUMNS: &[&str] = &["blob_sha256", "chunk_order", "byte_count", "chunk_sha256", "data"];
const STAGING_CHUNK_COLUMNS: &[&str] = &[
    "install_id",
    "file_order",
    "chunk_order",
    "package_id",
    "version",
    "content_sha256",
    "portable_path",
    "chunk_sha256",
    "data",
];

/// The two relations rebuilt from the archive's blobs rather than read from its rows, in this
/// order.
const PHYSICAL_TABLES: [&str; 2] = ["package_blob_chunks", "package_staging_chunks"];

/// The insert order: package prerequisites before the first table that names them, and the
/// relations that refer back to the campaign's operations last.
const INSERTION_ORDER: [&str; 43] = [
    "campaigns",
    "package_blobs",
    "packages",
    "package_dependencies",
    "package_manifests",
    "package_manifest_files",
    "package_exact_dependencies",
    "package_capabilities",
    "package_tools",
    "package_prompt_fragments",
    "package_ui_surfaces",
    "package_participant_artifacts",
    "campaign_package_memberships",
    "campaign_lifecycle_state",
    "campaign_constructions",
    "campaign_revisions",
    "participants",
    "participant_quarantines",
    "campaign_locks",
    "campaign_lock_memberships",
    "campaign_state_namespace_owners",
    "campaign_state",
    "turns",
    "actions",
    "idempotency_records",
    "canonical_events",
    "narration_interruptions",
    "mutations",
    "consequences",
    "package_activations",
    "campaign_plans",
    "builder_dm_handoffs",
    "agent_sessions",
    "agent_session_messages",
    "package_candidates",
    "package_candidate_memberships",
    "package_staging",
    "campaign_operations",
    "campaign_continuity_records",
    "campaign_lifecycle_transitions",
    "pending_mechanics_actions",
    "pending_mechanics_action_aliases",
    "mechanics_choice_resolutions",
];

const PRIVATE_RECORD_KEY: [&str; 3] = ["session_id", "attempt_id", "source_order"];

/// The primary identity of one row the plan will insert.
#[derive(Debug, Clone)]
struct NewKey {
    table: &'static str,
    columns: &'static [&'static str],
    values: Vec<Value>,
}

/// The collision plan: how many rows are new and how many reuse identical package content, with
/// each new row's primary identity.
#[derive(Debug, Clone, Default)]
struct RecoveryPlan {
    inserted_count: u64,
    reused_count: u64,
    new_keys: Vec<NewKey>,
}

impl RecoveryPlan {
    fn count(&mut self, table: &'static str, row: Option<&Row>) -> StoreResult<()> {
        match row {
            Some(row) => {
                let columns = unique_keys(table)[0];
                self.new_keys.push(NewKey { table, columns, values: row.values(columns)? });
                self.inserted_count += 1;
            }
            None => self.reused_count += 1,
        }
        Ok(())
    }
}

/// A staged value as SQLite stores it: a bool as 0 or 1. A list, an object or an integer past
/// 64 bits has no stored form; no export writes one, so the archive is refused.
fn sql_value(value: &Json) -> StoreResult<Value> {
    let invalid = || recovery_failure("portable_export_invalid_authority_schema", None);
    Ok(match value {
        Json::Null => Value::Null,
        Json::Bool(flag) => Value::Integer(i64::from(*flag)),
        Json::Number(number) => match (number.as_i64(), number.as_f64()) {
            (Some(integer), _) => Value::Integer(integer),
            (None, Some(real)) if !number.is_u64() => Value::Real(real),
            _ => return Err(invalid()),
        },
        Json::String(text) => Value::Text(text.clone()),
        Json::Array(_) | Json::Object(_) => return Err(invalid()),
    })
}

/// Whether two values are equal as SQLite compares them: an integer equals a real of the same
/// value, and no other types meet.
fn same(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Integer(integer), Value::Real(real)) | (Value::Real(real), Value::Integer(integer)) => {
            // Integral and inside i64's range, so the cast is exact.
            real.fract() == 0.0 && (-2f64.powi(63)..2f64.powi(63)).contains(real) && *real as i64 == *integer
        }
        _ => left == right,
    }
}

fn all_same(left: &[Value], right: &[Value]) -> bool {
    left.len() == right.len() && left.iter().zip(right).all(|(left, right)| same(left, right))
}

/// One recovered row: its columns and their stored values, in order.
#[derive(Debug, Clone, Default)]
struct Row(Vec<(String, Value)>);

impl Row {
    fn from_json(row: &JsonMap) -> StoreResult<Self> {
        row.iter()
            .map(|(key, value)| Ok((key.clone(), sql_value(value)?)))
            .collect::<StoreResult<_>>()
            .map(Self)
    }

    fn push(&mut self, key: &str, value: Value) {
        self.0.push((key.to_owned(), value));
    }

    fn get(&self, column: &str) -> StoreResult<&Value> {
        self.0
            .iter()
            .find(|(key, _)| key == column)
            .map(|(_, value)| value)
            .ok_or_else(|| uncaught("KeyError", format!("'{column}'")))
    }

    fn values(&self, columns: &[&str]) -> StoreResult<Vec<Value>> {
        columns.iter().map(|column| self.get(column).cloned()).collect()
    }
}

fn unique_keys(table: &str) -> &'static [&'static [&'static str]] {
    RELATION_UNIQUE_KEYS.iter().find(|(name, _)| *name == table).map_or(&[], |(_, keys)| keys)
}

fn projected_columns(table: &str) -> &'static [&'static str] {
    match table {
        "package_blob_chunks" => BLOB_CHUNK_COLUMNS,
        "package_staging_chunks" => STAGING_CHUNK_COLUMNS,
        _ => crate::campaign_archive::table(table).map_or(&[], |table| table.columns),
    }
}

fn quoted(columns: &[&str]) -> String {
    columns.iter().map(|column| format!("\"{column}\"")).collect::<Vec<_>>().join(", ")
}

fn where_equal(columns: &[&str]) -> String {
    columns.iter().map(|column| format!("\"{column}\" = ?")).collect::<Vec<_>>().join(" AND ")
}

/// Whether `row` is new to `table`. An identical row of shareable package content is reused
/// (`false`); any other collision with existing authority is refused.
fn row_is_new(connection: &Connection, table: &str, row: &Row) -> StoreResult<bool> {
    let columns = projected_columns(table);
    let keys = unique_keys(table);
    // Existing rows hit by any identity, by primary identity, in first-hit order.
    let mut hits: Vec<(Vec<Value>, Vec<Value>)> = Vec::new();
    for key_columns in keys {
        let values = row.values(key_columns)?;
        // SQLite UNIQUE permits more than one row when any participating value is NULL.
        if values.contains(&Value::Null) {
            continue;
        }
        let sql = format!("SELECT {} FROM \"{table}\" WHERE {}", quoted(columns), where_equal(key_columns));
        let mut statement = connection.prepare(&sql)?;
        let selected: Vec<Vec<Value>> = statement
            .query_map(rusqlite::params_from_iter(values.iter()), |found| {
                (0..columns.len()).map(|index| found.get::<_, Value>(index)).collect()
            })?
            .collect::<Result<_, _>>()?;
        if selected.len() > 1 {
            return Err(rejected(
                "Portable recovery collision plan found ambiguous identity",
                "command_rejected",
            ));
        }
        if let Some(found) = selected.into_iter().next() {
            let primary: Vec<Value> = keys[0]
                .iter()
                .map(|column| found[columns.iter().position(|name| name == column).unwrap_or(0)].clone())
                .collect();
            match hits.iter_mut().find(|(known, _)| all_same(known, &primary)) {
                Some((_, projected)) => *projected = found,
                None => hits.push((primary, found)),
            }
        }
    }
    if hits.is_empty() {
        return Ok(true);
    }
    let identical = hits.len() == 1 && all_same(&row.values(columns)?, &hits[0].1);
    if !identical || !REUSABLE_TABLES.contains(&table) {
        return Err(rejected(
            "Portable recovery collision conflicts with existing authority",
            "portable_recovery_collision",
        ));
    }
    Ok(false)
}

fn member<'a>(object: &'a JsonMap, key: &str) -> StoreResult<&'a Json> {
    object.get(key).ok_or_else(|| uncaught("KeyError", format!("'{key}'")))
}

fn stored_int(value: &Value) -> StoreResult<i64> {
    value_int(value).ok_or_else(|| StoreError::Other("Stored value is not an integer".into()))
}

fn chunk_len(chunk: &[u8]) -> i64 {
    i64::try_from(chunk.len()).unwrap_or(i64::MAX)
}

/// Each blob's chunk rows, rebuilt from its bytes, given to `each`.
fn blob_chunk_rows(
    staged: &StagedCampaignArchive,
    each: &mut dyn FnMut(Row) -> StoreResult<()>,
) -> StoreResult<()> {
    staged.for_each_row("package_blobs", |blob| {
        let blob = Row::from_json(&blob)?;
        let blob_sha256 = stored_text(blob.get("blob_sha256")?)?;
        let (mut chunk_order, mut byte_count) = (0i64, 0i64);
        staged.for_each_blob_chunk(&blob_sha256, |chunk| {
            byte_count += chunk_len(&chunk);
            let mut row = Row::default();
            row.push("blob_sha256", Value::Text(blob_sha256.clone()));
            row.push("chunk_order", Value::Integer(chunk_order));
            row.push("byte_count", Value::Integer(chunk_len(&chunk)));
            row.push("chunk_sha256", Value::Text(sha256_hex(&chunk)));
            row.push("data", Value::Blob(chunk));
            chunk_order += 1;
            each(row)
        })?;
        if byte_count != stored_int(blob.get("byte_count")?)?
            || chunk_order != stored_int(blob.get("chunk_count")?)?
        {
            return Err(rejected(
                "Portable recovery blob reconstruction is invalid",
                "portable_export_invalid_blob_closure",
            ));
        }
        Ok(())
    })
}

/// Each staged install's file chunk rows, rebuilt from its manifest and blobs, given to `each`.
fn staging_chunk_rows(
    staged: &StagedCampaignArchive,
    each: &mut dyn FnMut(Row) -> StoreResult<()>,
) -> StoreResult<()> {
    let graph = || {
        rejected(
            "Portable recovery staging reconstruction is invalid",
            "portable_export_invalid_package_graph",
        )
    };
    staged.for_each_row("package_staging", |staging| {
        let manifest_json = json_string(member(&staging, "manifest_json")?)?;
        let manifest = sylvia_base::json::loads(&manifest_json).map_err(|_| graph())?;
        let Some(Json::Array(packages)) =
            manifest.as_object().map(|object| object.get("packages")).ok_or_else(graph)?
        else {
            return Err(graph());
        };
        let install_id = sql_value(member(&staging, "install_id")?)?;
        let mut file_order = 0i64;
        for package in packages {
            let Json::Object(package) = package else {
                return Err(uncaught("AttributeError", "object has no attribute 'get'"));
            };
            let Some(Json::Array(files)) = package.get("files") else { return Err(graph()) };
            for file in files {
                let Json::Object(file) = file else { return Err(graph()) };
                let blob_sha256 = json_string(member(file, "sha256")?)?;
                let (mut chunk_order, mut byte_count) = (0i64, 0i64);
                staged.for_each_blob_chunk(&blob_sha256, |chunk| {
                    byte_count += chunk_len(&chunk);
                    let mut row = Row::default();
                    row.push("install_id", install_id.clone());
                    row.push("file_order", Value::Integer(file_order));
                    row.push("chunk_order", Value::Integer(chunk_order));
                    row.push("package_id", sql_value(member(package, "id")?)?);
                    row.push("version", sql_value(member(package, "version")?)?);
                    row.push("content_sha256", sql_value(member(package, "content_sha256")?)?);
                    row.push("portable_path", sql_value(member(file, "path")?)?);
                    row.push("chunk_sha256", Value::Text(sha256_hex(&chunk)));
                    row.push("data", Value::Blob(chunk));
                    chunk_order += 1;
                    each(row)
                })?;
                let declared_bytes = match member(file, "bytes")? {
                    Json::Number(number) if number.is_i64() || number.is_u64() => number.as_i64(),
                    _ => return Err(StoreError::Other("Stored JSON value is not an integer".into())),
                };
                if declared_bytes != Some(byte_count) {
                    return Err(rejected(
                        "Portable recovery staging reconstruction is invalid",
                        "portable_export_invalid_blob_closure",
                    ));
                }
                file_order += 1;
            }
        }
        Ok(())
    })
}

fn physical_rows(
    staged: &StagedCampaignArchive,
    table: &str,
    each: &mut dyn FnMut(Row) -> StoreResult<()>,
) -> StoreResult<()> {
    match table {
        "package_blob_chunks" => blob_chunk_rows(staged, each),
        _ => staging_chunk_rows(staged, each),
    }
}

fn present_tables(connection: &Connection) -> StoreResult<Vec<String>> {
    let rows = named_rows(connection, "SELECT name FROM sqlite_master WHERE type = 'table'", &[])?.1;
    rows.iter().map(|row| stored_text(&row[0])).collect()
}

/// One recovery request: its identity, its staged archive and the canonical semantic payload
/// its receipt records, with that payload's SHA-256.
struct Recovery<'a> {
    id: &'a str,
    staged: &'a StagedCampaignArchive,
    payload_json: String,
    payload_sha256: String,
}

impl<'a> Recovery<'a> {
    fn new(id: &'a str, staged: &'a StagedCampaignArchive) -> StoreResult<Self> {
        let manifest = |key| member(&staged.manifest, key).cloned();
        let payload: Json = object([
            ("operation_id", id.into()),
            ("operation_kind", "recover_campaign".into()),
            ("campaign_id", staged.campaign_id.as_str().into()),
            ("captured_revision", staged.captured_revision.into()),
            ("archive_sha256", staged.archive_sha256.as_str().into()),
            ("archive_byte_count", staged.byte_count.into()),
            ("format_id", FORMAT_ID.into()),
            ("format_version", FORMAT_VERSION.into()),
            ("product_id", PRODUCT_ID.into()),
            ("product_generation", PRODUCT_GENERATION.into()),
            ("source_authority_schema_version", manifest("source_authority_schema_version")?),
            ("source_authority_schema_identity_sha256", manifest("source_authority_schema_identity_sha256")?),
            ("migration_provenance", manifest("migration_provenance")?),
        ]);
        let payload_json = String::from_utf8(canonical_json_bytes(&payload))
            .map_err(|error| StoreError::Other(error.to_string()))?;
        let payload_sha256 = sha256_hex(payload_json.as_bytes());
        Ok(Self { id, staged, payload_json, payload_sha256 })
    }

    /// The durable result of an earlier recovery with this identity; refused if its archive
    /// semantics differ.
    fn receipt(&self, connection: &Connection) -> StoreResult<Option<CampaignRecoveryResult>> {
        if !present_tables(connection)?.iter().any(|name| name == "campaign_recovery_receipts") {
            return Ok(None);
        }
        let (columns, rows) = named_rows(
            connection,
            "SELECT * FROM campaign_recovery_receipts WHERE recovery_id = ?",
            &[&self.id],
        )?;
        rows.into_iter()
            .next()
            .map(|values| {
                receipt_result(&Named { columns: &columns, values }, &self.payload_json, &self.payload_sha256)
            })
            .transpose()
    }

    fn campaign_exists(&self, connection: &Connection) -> StoreResult<bool> {
        exists(connection, "SELECT 1 FROM campaigns WHERE campaign_id = ?", &[&self.staged.campaign_id])
    }

    /// The name of the archive's campaign when this profile has it in the Trash.
    fn name_in_trash(&self, connection: &Connection) -> StoreResult<Option<String>> {
        Ok(connection
            .query_row(
                "SELECT display_name FROM campaigns WHERE campaign_id = ? AND lifecycle = ?",
                [self.staged.campaign_id.as_str(), LifecycleState::Tombstoned.as_str()],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Every collision and reuse decision, before any write.
    fn plan(&self, connection: &Connection) -> StoreResult<RecoveryPlan> {
        if let Some(name) = self.name_in_trash(connection)? {
            return Err(rejected(
                &format!(
                    "“{name}” is in the Trash. Restore it from the Trash on Home, or delete it there \
                     permanently and then recover this file again."
                ),
                "portable_recovery_campaign_in_trash",
            ));
        }
        if self.campaign_exists(connection)? {
            return Err(rejected(
                "Portable recovery campaign identity collision: campaign already exists",
                "portable_recovery_campaign_collision",
            ));
        }
        let present = present_tables(connection)?;
        let is_present = |table: &str| present.iter().any(|name| name == table);
        let mut plan = RecoveryPlan::default();
        for table in TABLES.iter().map(|table| table.name) {
            let table_present = is_present(table);
            self.staged.for_each_row(table, |row| {
                let row = Row::from_json(&row)?;
                let new = !table_present || row_is_new(connection, table, &row)?;
                plan.count(table, new.then_some(&row))
            })?;
        }
        for table in PHYSICAL_TABLES.into_iter().filter(|table| is_present(table)) {
            physical_rows(self.staged, table, &mut |row| {
                let new = row_is_new(connection, table, &row)?;
                plan.count(table, new.then_some(&row))
            })?;
        }
        let private_present = is_present("provider_private_records");
        for row in self.staged.private_records()? {
            let key = Row::from_json(&row)?.values(&PRIVATE_RECORD_KEY)?;
            if private_present
                && exists(
                    connection,
                    "SELECT 1 FROM provider_private_records \
                     WHERE session_id = ? AND attempt_id = ? AND source_order = ?",
                    &[&key[0], &key[1], &key[2]],
                )?
            {
                return Err(rejected(
                    "Portable recovery private record identity collision",
                    "portable_recovery_private_record_collision",
                ));
            }
            plan.inserted_count += 1;
            plan.new_keys.push(NewKey {
                table: "provider_private_records",
                columns: &PRIVATE_RECORD_KEY,
                values: key,
            });
        }
        Ok(plan)
    }

    /// Every staged row inserted or reused, then the rebuilt chunks and the private records: the
    /// inserted and reused counts.
    fn insert_graph(&self, connection: &Connection) -> StoreResult<(u64, u64)> {
        let (mut inserted, mut reused) = (0u64, 0u64);
        let mut count = |new: bool| if new { inserted += 1 } else { reused += 1 };
        for table in INSERTION_ORDER {
            self.staged.for_each_row(table, |row| {
                count(insert_row(connection, table, &Row::from_json(&row)?)?);
                Ok(())
            })?;
        }
        for table in PHYSICAL_TABLES {
            physical_rows(self.staged, table, &mut |row| {
                count(insert_row(connection, table, &row)?);
                Ok(())
            })?;
        }
        let fields = crate::private_records::FIELDS;
        let sql = format!(
            "INSERT INTO provider_private_records ({}, agent_session_id, builder_session_id) VALUES ({}, ?, NULL)",
            fields.join(", "),
            vec!["?"; fields.len()].join(", ")
        );
        for row in self.staged.private_records()? {
            let row = Row::from_json(&row)?;
            let mut values = row.values(&fields)?;
            // The last field is the status; an attempt still partial when exported was interrupted.
            if let Some(status) = values.last_mut() {
                if *status == Value::Text("partial".into()) {
                    *status = Value::Text("interrupted".into());
                }
            }
            values.push(row.get("session_id")?.clone());
            connection.execute(&sql, rusqlite::params_from_iter(values.iter()))?;
            inserted += 1;
        }
        Ok((inserted, reused))
    }

    fn insert_receipt(&self, connection: &Connection, result: &CampaignRecoveryResult) -> StoreResult<()> {
        connection.execute(
            "INSERT INTO campaign_recovery_receipts (recovery_id, campaign_id, semantic_payload_json, \
             semantic_payload_sha256, archive_sha256, archive_byte_count, captured_revision, result_json) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            rusqlite::params![
                self.id,
                result.campaign_id,
                self.payload_json,
                self.payload_sha256,
                result.archive_sha256,
                result.byte_count,
                result.captured_revision,
                result_json(result),
            ],
        )?;
        Ok(())
    }
}

fn insert_row(connection: &Connection, table: &str, row: &Row) -> StoreResult<bool> {
    if !row_is_new(connection, table, row)? {
        return Ok(false);
    }
    let columns = projected_columns(table);
    let sql = format!(
        "INSERT INTO \"{table}\" ({}) VALUES ({})",
        quoted(columns),
        vec!["?"; columns.len()].join(", ")
    );
    match connection.execute(&sql, rusqlite::params_from_iter(row.values(columns)?.iter())) {
        Ok(_) => Ok(true),
        Err(rusqlite::Error::SqliteFailure(error, _))
            if error.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            Err(schema_identity(&format!("Portable recovery relation failed: {table}")))
        }
        Err(error) => Err(error.into()),
    }
}

/// Whether none of the plan's new identities exists.
fn plan_keys_absent(connection: &Connection, plan: &RecoveryPlan) -> StoreResult<bool> {
    let present = present_tables(connection)?;
    for key in &plan.new_keys {
        if !present.iter().any(|name| name == key.table) {
            continue;
        }
        let sql = format!("SELECT 1 FROM \"{}\" WHERE {}", key.table, where_equal(key.columns));
        if connection.prepare(&sql)?.exists(rusqlite::params_from_iter(key.values.iter()))? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn outcome_uncertain() -> StoreError {
    rejected("Portable recovery commit outcome is uncertain", "portable_recovery_commit_outcome_uncertain")
}

/// How far one recovery transaction got: its plan, and whether its commit began.
#[derive(Default)]
struct Progress {
    plan: Option<RecoveryPlan>,
    commit_started: bool,
}

impl AuthorityStore {
    /// The receipt of an earlier recovery with this identity, read without side effects before
    /// the campaign's lane is taken.
    pub fn campaign_recovery_hit(
        &self,
        recovery_id: &str,
        staged: &StagedCampaignArchive,
    ) -> StoreResult<Option<CampaignRecoveryResult>> {
        let recovery = Recovery::new(recovery_id, staged)?;
        recovery.receipt(&self.connect_read_only()?)
    }

    /// The staged graph recovered in one `BEGIN IMMEDIATE` transaction with its receipt. A
    /// recovery that may have committed is resolved from durable authority, or refused as
    /// uncertain.
    pub fn recover_campaign(
        &self,
        recovery_id: &str,
        staged: &StagedCampaignArchive,
    ) -> StoreResult<CampaignRecoveryResult> {
        let recovery = Recovery::new(recovery_id, staged)?;
        let connection = self.connect()?;
        let mut progress = Progress::default();
        let error = match self.recovery_transaction(&connection, &recovery, &mut progress) {
            Ok(result) => return Ok(result),
            Err(error) => error,
        };
        if !progress.commit_started {
            if !connection.is_autocommit() {
                let _ = connection.execute_batch("ROLLBACK");
            }
            return Err(error);
        }
        // A failed commit or acknowledgement is resolved only from durable read-only authority,
        // after the uncertain connection is closed.
        drop(connection);
        self.resolve_recovery_commit(&recovery, progress.plan.as_ref())?.ok_or(error)
    }

    fn recovery_transaction(
        &self,
        connection: &Connection,
        recovery: &Recovery<'_>,
        progress: &mut Progress,
    ) -> StoreResult<CampaignRecoveryResult> {
        connection.execute_batch("BEGIN IMMEDIATE")?;
        let version = crate::verify::verify_exact_schema_identity(connection, None)?;
        if let Some(replay) = recovery.receipt(connection)? {
            connection.execute_batch("ROLLBACK")?;
            return Ok(replay);
        }
        self.verify_others(connection, |connection| {
            crate::stored::verify_stored_authority(connection)?;
            crate::packages::verify_package_authority(connection)?;
            if version == CAMPAIGN_SCHEMA_VERSION {
                crate::f5::verify_f5_campaign_authority(connection)?;
            }
            Ok(())
        })?;
        // Planned before the migration so a collision refuses without migrating, and again after
        // it against the migrated schema.
        recovery.plan(connection)?;
        self.ensure_campaign_schema(connection)?;
        // An archive from a profile that applied a Builder repair may hold repair operations.
        let provenance = recovery.staged.manifest.get("migration_provenance");
        if provenance.is_some_and(crate::campaign_archive::provenance_has_repair_extension) {
            self.set_aside().marking(connection, schema::ensure_repair_extension)?;
        }
        if !schema::is_current_identity(&schema::schema_identity_of(connection)?) {
            return Err(schema_identity("Portable recovery schema ownership is not exact"));
        }
        let plan = progress.plan.insert(recovery.plan(connection)?);
        connection.execute_batch("PRAGMA defer_foreign_keys = ON")?;
        let (inserted, reused) = recovery.insert_graph(connection)?;
        if inserted != plan.inserted_count || reused != plan.reused_count {
            return Err(schema_identity("Portable recovery collision plan drifted"));
        }
        let staged = recovery.staged;
        let result = CampaignRecoveryResult {
            campaign_id: staged.campaign_id.clone(),
            captured_revision: staged.captured_revision,
            archive_sha256: staged.archive_sha256.clone(),
            byte_count: staged.byte_count,
        };
        recovery.insert_receipt(connection, &result)?;
        crate::verify::verify_exact_schema_identity(connection, Some(CAMPAIGN_SCHEMA_VERSION))?;
        self.verify_others(connection, crate::stored::verify_current_authority)?;
        if let Some(fault) = &self.faults.before_recovery_commit {
            fault()?;
        }
        progress.commit_started = true;
        connection.execute_batch("COMMIT")?;
        if let Some(fault) = &self.faults.after_recovery_commit {
            fault()?;
        }
        Ok(result)
    }

    /// The receipt's result if the recovery committed, `None` if nothing it would have written
    /// exists, and otherwise (or on any failure while reading) the uncertain refusal.
    fn resolve_recovery_commit(
        &self,
        recovery: &Recovery<'_>,
        plan: Option<&RecoveryPlan>,
    ) -> StoreResult<Option<CampaignRecoveryResult>> {
        let read = || -> StoreResult<Option<CampaignRecoveryResult>> {
            let connection = self.connect_read_only()?;
            if let Some(receipt) = recovery.receipt(&connection)? {
                verify_recovery_receipts(&connection)?;
                return Ok(Some(receipt));
            }
            if !recovery.campaign_exists(&connection)? {
                if let Some(plan) = plan {
                    if plan_keys_absent(&connection, plan)? {
                        return Ok(None);
                    }
                }
            }
            Err(outcome_uncertain())
        };
        read().map_err(|_| outcome_uncertain())
    }
}

/// `swap_campaign`'s arguments: the repair, whose id is the swap's operation id; the repaired
/// archive staged as for recovery; the revision the campaign being replaced must still be at; the
/// backup that version was kept as; and the history entry the swap writes into the campaign's own chat.
pub struct CampaignSwap<'a> {
    pub repair_id: &'a str,
    pub staged: &'a StagedCampaignArchive,
    pub expected_revision: i64,
    pub backup_id: &'a str,
    pub entry: &'a LabelledEntryContent,
}

/// The campaign's own chat, which the history entry goes in: its top-level session for the
/// current writer (the GM's in play, Builder's interview in a Draft), an active one first.
fn history_session(connection: &Connection, campaign_id: &str, writer: &str) -> StoreResult<String> {
    let rows = named_rows(
        connection,
        "SELECT session_id, role, status FROM agent_sessions \
         WHERE campaign_id = ? AND parent_session_id IS NULL ORDER BY session_id",
        &[&campaign_id],
    )?
    .1;
    let mut sessions = Vec::new();
    for row in &rows {
        sessions.push((stored_text(&row[0])?, stored_text(&row[1])?, stored_text(&row[2])?));
    }
    let rank =
        |(_, role, status): &(String, String, String)| (role != writer, role != "dm", status != "active");
    sessions.sort_by_key(rank);
    sessions.into_iter().next().map(|(id, _, _)| id).ok_or_else(|| {
        rejected("The campaign has no chat to record the repair in", "campaign_repair_no_history")
    })
}

/// The operation kind a swap records, as a lifecycle operation.
pub const REPAIR_OPERATION_KIND: &str = "repair_campaign";

/// The refusal for a campaign that changed, or went, after Builder's copy was taken.
fn swap_stale() -> StoreError {
    rejected("The campaign changed after Builder's copy was taken", "campaign_repair_stale")
}

fn swap_uncertain() -> StoreError {
    rejected("The repair may or may not have been applied", "campaign_repair_outcome_uncertain")
}

impl CampaignSwap<'_> {
    /// The receipt's semantic payload: what was swapped in, over which revision, keeping which
    /// backup. Its SHA-256 is the swap's idempotency identity.
    fn payload(&self) -> (Json, String) {
        let payload: Json = object([
            ("operation_id", self.repair_id.into()),
            ("operation_kind", REPAIR_OPERATION_KIND.into()),
            ("campaign_id", self.staged.campaign_id.as_str().into()),
            ("expected_revision", self.staged.captured_revision.into()),
            ("backup_id", self.backup_id.into()),
            ("archive_sha256", self.staged.archive_sha256.as_str().into()),
            ("archive_byte_count", self.staged.byte_count.into()),
        ]);
        let sha256 = sha256_hex(canonical_json_bytes(&payload));
        (payload, sha256)
    }
}

/// The swap's receipt among the operation receipts.
fn swap_hit(hit: Option<OperationResult>) -> StoreResult<Option<CampaignLifecycleResult>> {
    match hit {
        None => Ok(None),
        Some(OperationResult::Lifecycle(result)) => Ok(Some(result)),
        Some(_) => Err(crate::error::idempotency_conflict("Campaign operation result kind does not match")),
    }
}

/// One campaign row's lifecycle, writer and revision. A lifecycle or writer the row no longer
/// holds a valid name for is `None`.
fn campaign_standing(
    connection: &Connection,
    campaign_id: &str,
) -> StoreResult<Option<(Option<LifecycleState>, Option<WriterRole>, i64)>> {
    let rows = named_rows(
        connection,
        "SELECT lifecycle, writer, revision FROM campaigns WHERE campaign_id = ?",
        &[&campaign_id],
    )?
    .1;
    let Some(row) = rows.first() else { return Ok(None) };
    // The revision the repair's copy was taken at, which reads one the row has lost.
    let revision = crate::exact_export::saved_revision(connection, campaign_id)?.unwrap_or(0);
    let lifecycle = stored_text(&row[0]).ok().and_then(|text| LifecycleState::parse(&text));
    let writer = stored_text(&row[1]).ok().and_then(|text| WriterRole::parse(&text));
    Ok(Some((lifecycle, writer, revision)))
}

impl AuthorityStore {
    /// The campaign's latest applied Builder repair, by operation id: the GM's context starts
    /// again after each one.
    pub fn latest_campaign_repair(&self, campaign_id: &str) -> StoreResult<Option<String>> {
        let connection = self.connect_read_only()?;
        let rows = named_rows(
            &connection,
            "SELECT operation_id FROM campaign_operations WHERE campaign_id = ? AND operation_kind = ? \
             ORDER BY resulting_revision DESC LIMIT 1",
            &[&campaign_id, &REPAIR_OPERATION_KIND],
        )?
        .1;
        rows.first().map(|row| stored_text(&row[0])).transpose()
    }

    /// Whether the repair `repair_id` was applied, read without side effects: its receipt, or
    /// `None`. Start-up uses it to finish an apply that committed before its unlock.
    pub fn campaign_repair_receipt(&self, repair_id: &str) -> StoreResult<Option<CampaignLifecycleResult>> {
        let connection = self.connect_read_only()?;
        let (columns, rows) = named_rows(
            &connection,
            "SELECT * FROM campaign_operations WHERE operation_id = ?",
            &[&repair_id],
        )?;
        let Some(values) = rows.into_iter().next() else { return Ok(None) };
        let row = Named { columns: &columns, values };
        if row.text("operation_kind")? != REPAIR_OPERATION_KIND {
            return Err(crate::error::idempotency_conflict("Campaign operation result kind does not match"));
        }
        swap_hit(Some(crate::stored_construction::operation_result(&row)?))
    }

    /// Replace a saved campaign with its repaired archive in one `BEGIN IMMEDIATE` transaction,
    /// as a lifecycle operation of kind `repair_campaign`: the repair extension installed if this
    /// is the profile's first repair; the campaign's rows deleted and the archive's inserted as
    /// recovery inserts them; the revision advanced past the copy's with the operation, its
    /// transition and its revision row as the receipt; the history entry; then every verifier. The copy
    /// may be an older version than the one it replaces, a backup's say, whose own revision goes on.
    /// Any failure rolls back and the campaign stays exactly as it was. A swap that may have
    /// committed is resolved from its receipt, or refused as uncertain; a repeated swap replays
    /// its receipt.
    pub fn swap_campaign(&self, swap: &CampaignSwap<'_>) -> StoreResult<CampaignLifecycleResult> {
        self.ensure_session_schema()?;
        let recovery = Recovery::new(swap.repair_id, swap.staged)?;
        let (payload, payload_sha256) = swap.payload();
        let connection = self.connect()?;
        let mut commit_started = false;
        let outcome = self.swap_transaction(
            &connection,
            &recovery,
            swap,
            (&payload, &payload_sha256),
            &mut commit_started,
        );
        let error = match outcome {
            Ok(result) => return Ok(result),
            Err(error) => error,
        };
        if !connection.is_autocommit() {
            let _ = connection.execute_batch("ROLLBACK");
        }
        drop(connection);
        if !commit_started {
            return Err(error);
        }
        match self.campaign_operation_hit(swap.repair_id, REPAIR_OPERATION_KIND, &payload_sha256) {
            Ok(Some(OperationResult::Lifecycle(result))) => Ok(result),
            _ => Err(swap_uncertain()),
        }
    }

    fn swap_transaction(
        &self,
        connection: &Connection,
        recovery: &Recovery<'_>,
        swap: &CampaignSwap<'_>,
        (payload, payload_sha256): (&Json, &str),
        commit_started: &mut bool,
    ) -> StoreResult<CampaignLifecycleResult> {
        let campaign_id = swap.staged.campaign_id.as_str();
        connection.execute_batch("BEGIN IMMEDIATE")?;
        crate::verify::verify_exact_schema_identity(connection, Some(CAMPAIGN_SCHEMA_VERSION))?;
        let replay =
            campaign_operation_hit_on(connection, swap.repair_id, REPAIR_OPERATION_KIND, payload_sha256)?;
        if let Some(replay) = swap_hit(replay)? {
            connection.execute_batch("ROLLBACK")?;
            return Ok(replay);
        }
        let Some((from_lifecycle, from_writer, revision)) = campaign_standing(connection, campaign_id)?
        else {
            return Err(swap_stale());
        };
        if revision != swap.expected_revision {
            return Err(swap_stale());
        }
        // The history goes on from the version swapped in, whose revisions are the ones it holds.
        let basis_revision = swap.staged.captured_revision;
        let set_aside = self.set_aside();
        set_aside.marking(connection, schema::ensure_repair_extension)?;
        connection.execute_batch("PRAGMA defer_foreign_keys = ON")?;
        crate::purge::delete_campaign_rows(connection, campaign_id, None)?;
        let plan = recovery.plan(connection)?;
        let (inserted, reused) = recovery.insert_graph(connection)?;
        if inserted != plan.inserted_count || reused != plan.reused_count {
            return Err(schema_identity("Campaign repair swap plan drifted"));
        }
        let Some((to_lifecycle, to_writer, _)) = campaign_standing(connection, campaign_id)? else {
            return Err(schema_identity("Campaign repair swap lost its campaign"));
        };
        let to_lifecycle = to_lifecycle.ok_or_else(|| schema_identity("Campaign lifecycle is invalid"))?;
        let to_writer = to_writer.ok_or_else(|| schema_identity("Campaign writer is invalid"))?;
        // A name the damaged row had lost is recorded as the one the repair put back.
        let from_lifecycle = from_lifecycle.unwrap_or(to_lifecycle);
        let from_writer = from_writer.unwrap_or(to_writer);
        // A revision past 64 bits cannot be stored.
        let resulting_revision = basis_revision
            .checked_add(1)
            .ok_or_else(|| StoreError::Other("Python int too large to convert to SQLite INTEGER".into()))?;
        let updated = connection.execute(
            "UPDATE campaigns SET revision = ? WHERE campaign_id = ? AND revision = ?",
            rusqlite::params![resulting_revision, campaign_id, basis_revision],
        )?;
        if updated != 1 {
            return Err(swap_stale());
        }
        // The basis is the repaired campaign's newest turn and current lock, as a lifecycle
        // operation's is; a Draft before play has neither.
        let turn = named_rows(
            connection,
            "SELECT turn_id FROM turns WHERE campaign_id = ? ORDER BY created_revision DESC, turn_id DESC LIMIT 1",
            &[&campaign_id],
        )?
        .1
        .first()
        .map(|row| stored_text(&row[0]))
        .transpose()?;
        let lock = named_rows(
            connection,
            "SELECT current_lock_id FROM campaigns WHERE campaign_id = ?",
            &[&campaign_id],
        )?
        .1
        .first()
        .and_then(|row| stored_text(&row[0]).ok());
        let (basis_turn_id, basis_lock_id) = match (turn, lock) {
            (Some(turn), Some(lock)) => (Some(turn), Some(lock)),
            _ => (None, None),
        };
        let result: Json = object([
            ("campaign_id", campaign_id.into()),
            ("lifecycle", to_lifecycle.as_str().into()),
            ("writer", to_writer.as_str().into()),
            ("resulting_revision", resulting_revision.into()),
            ("session_id", Json::Null),
        ]);
        let as_map = |value: &Json| value.as_object().cloned().unwrap_or_default();
        let (payload_map, result_map) = (as_map(payload), as_map(&result));
        insert_campaign_operation(
            connection,
            &NewOperation {
                operation_id: swap.repair_id,
                operation_kind: REPAIR_OPERATION_KIND,
                campaign_id,
                semantic_payload: &payload_map,
                payload_sha256,
                result: &result_map,
                basis_turn_id: basis_turn_id.as_deref(),
                basis_lock_id: basis_lock_id.as_deref(),
                basis_revision,
                resulting_revision,
            },
        )?;
        connection.execute(
            "INSERT INTO campaign_lifecycle_transitions VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, NULL)",
            rusqlite::params![
                swap.repair_id,
                campaign_id,
                REPAIR_OPERATION_KIND,
                basis_revision,
                resulting_revision,
                from_lifecycle.as_str(),
                to_lifecycle.as_str(),
                from_writer.as_str(),
                to_writer.as_str()
            ],
        )?;
        connection.execute(
            "INSERT INTO campaign_revisions \
             (campaign_id, revision, action_id, activation_id, plan_id, handoff_id, \
             construction_operation_id, lifecycle_operation_id) \
             VALUES (?, ?, NULL, NULL, NULL, NULL, NULL, ?)",
            rusqlite::params![campaign_id, resulting_revision, swap.repair_id],
        )?;
        let session_id = history_session(connection, campaign_id, to_writer.as_str())?;
        let message_id = format!("{}-history", swap.repair_id);
        SessionEntry { session_id: &session_id, message_id: &message_id, entry: swap.entry }
            .append_on(connection)?;
        crate::verify::verify_exact_schema_identity(connection, Some(CAMPAIGN_SCHEMA_VERSION))?;
        // The campaign swapped in is checked in full, whatever the one it replaced was.
        set_aside.without(campaign_id).hiding(connection, crate::stored::verify_current_authority)?;
        let swapped = CampaignLifecycleResult {
            campaign_id: campaign_id.to_owned(),
            lifecycle: to_lifecycle,
            writer: to_writer,
            resulting_revision,
            session_id: None,
        };
        if let Some(fault) = &self.faults.before_repair_swap_commit {
            fault()?;
        }
        *commit_started = true;
        connection.execute_batch("COMMIT")?;
        self.no_longer_damaged(campaign_id);
        if let Some(fault) = &self.faults.after_repair_swap_commit {
            fault()?;
        }
        Ok(swapped)
    }
}

#[cfg(test)]
mod tests {
    use super::{same, sql_value, INSERTION_ORDER};
    use crate::campaign_archive::TABLES;
    use rusqlite::types::Value;
    use serde_json::json;

    #[test]
    fn the_insert_order_names_every_recovered_table_once() {
        let mut ordered: Vec<&str> = INSERTION_ORDER.to_vec();
        ordered.sort_unstable();
        let mut archived: Vec<&str> = TABLES.iter().map(|table| table.name).collect();
        archived.sort_unstable();
        assert_eq!(ordered, archived);
    }

    #[test]
    fn staged_values_are_read_as_sqlite_stores_them() {
        // A staged `true` is the stored integer 1, so it matches a saved 1.
        assert_eq!(sql_value(&json!(true)).unwrap(), Value::Integer(1));
        assert_eq!(sql_value(&json!(7)).unwrap(), Value::Integer(7));
        assert_eq!(sql_value(&json!(1.5)).unwrap(), Value::Real(1.5));
        assert_eq!(sql_value(&json!("a")).unwrap(), Value::Text("a".into()));
        assert_eq!(sql_value(&json!(null)).unwrap(), Value::Null);
        for unstorable in [json!([1]), json!({"a": 1}), json!(u64::MAX)] {
            let refusal = sql_value(&unstorable).unwrap_err().rejection().unwrap();
            assert_eq!(refusal.code, "portable_export_invalid_authority_schema", "{unstorable}");
        }
    }

    #[test]
    fn an_integer_and_an_integral_real_are_the_same_value() {
        // A saved 1 matches a staged 1.0, as SQLite's own `=` compares them.
        assert!(same(&Value::Integer(1), &Value::Real(1.0)));
        assert!(same(&Value::Real(-3.0), &Value::Integer(-3)));
        assert!(!same(&Value::Integer(1), &Value::Real(1.5)));
        assert!(!same(&Value::Integer(i64::MAX), &Value::Real(2f64.powi(63))));
        assert!(!same(&Value::Integer(1), &Value::Text("1".into())));
        assert!(same(&Value::Null, &Value::Null));
        assert!(same(&Value::Blob(vec![1]), &Value::Blob(vec![1])));
    }
}
