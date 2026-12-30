//! Campaign continuity: the Campaign State records, the view they leave, their verifier, the
//! backfill of DM evidence saved before continuity existed, the revision-fenced commit batch,
//! and what accepted Campaign Plans give it (chapter markers, endings and the initial state).

use crate::authority_store::AuthorityStore;
use crate::error::{authority, rejected, schema_identity, value_error, StoreError, StoreResult};
use crate::json_text::{bind_json, dump, json_int, json_loads, json_string, load_payload};
use crate::json_text::{field, optional_field};
use crate::plans::{adventure_rows, PlanRow};
use crate::rows::{first as first_row, named_rows, stored_int, stored_text, value_int, value_text, Named};
use rusqlite::types::Value;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use sylvia_base::hash::sha256_hex;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{
    canonical_payload_is_safe, owned_payload, validate_authority_identity, CampaignContinuityCommand,
    CampaignContinuityReceipt, CampaignContinuityRecord, CampaignContinuityView, LifecycleState, WriterRole,
};
use sylvia_domain::campaign_ending::{
    ending_progress_id, intended_endings, required_ending_items, required_story_items, resolved_progress,
};
use sylvia_domain::no_ruleset_plan::{is_no_ruleset_plan, no_ruleset_world_records};
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::session::SessionStatus;

/// The stored text as a JSON object; `None` for anything else.
fn load_mapping(text: &str) -> Option<JsonMap> {
    match sylvia_base::json::loads(text) {
        Ok(Json::Object(map)) => Some(map),
        _ => None,
    }
}

/// The kind of a continuity record, stored as its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecordKind {
    Scene,
    Fact,
    Entity,
    Reveal,
    PlanProgress,
}

impl RecordKind {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "scene" => Self::Scene,
            "fact" => Self::Fact,
            "entity" => Self::Entity,
            "reveal" => Self::Reveal,
            "plan_progress" => Self::PlanProgress,
            _ => return None,
        })
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Scene => "scene",
            Self::Fact => "fact",
            Self::Entity => "entity",
            Self::Reveal => "reveal",
            Self::PlanProgress => "plan_progress",
        }
    }
}

/// Whether a record is in force (`active`) or withdrawn (`retired`), stored as its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecordStatus {
    Active,
    Retired,
}

impl RecordStatus {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "active" => Some(Self::Active),
            "retired" => Some(Self::Retired),
            _ => None,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Retired => "retired",
        }
    }
}

fn next_sequence(connection: &Connection, campaign_id: &str) -> StoreResult<i64> {
    Ok(connection.query_row(
        "SELECT COALESCE(MAX(sequence), 0) + 1 FROM campaign_continuity_records WHERE campaign_id = ?",
        [campaign_id],
        |row| row.get(0),
    )?)
}

/// One continuity record to append.
pub(crate) struct ContinuityAppend<'a> {
    pub campaign_id: &'a str,
    pub entry_id: &'a str,
    pub record_id: &'a str,
    pub kind: RecordKind,
    pub status: RecordStatus,
    pub payload: &'a JsonMap,
    pub basis_message_ids: &'a [String],
    pub operation_id: Option<&'a str>,
    pub admitted_revision: i64,
}

/// One immutable continuity change, inside the caller's transaction.
pub(crate) fn append_record(connection: &Connection, record: &ContinuityAppend<'_>) -> StoreResult<()> {
    let basis = Json::Array(record.basis_message_ids.iter().cloned().map(Json::String).collect());
    connection.execute(
        "INSERT INTO campaign_continuity_records \
         (campaign_id, sequence, entry_id, record_id, kind, status, payload_json, \
         basis_message_ids_json, operation_id, admitted_revision) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            record.campaign_id,
            next_sequence(connection, record.campaign_id)?,
            record.entry_id,
            record.record_id,
            record.kind.as_str(),
            record.status.as_str(),
            dump(&Json::Object(record.payload.clone())),
            dump(&basis),
            record.operation_id,
            record.admitted_revision,
        ],
    )?;
    Ok(())
}

/// The payload with the record's identity, kind and admitted revision added.
fn with_record_fields(
    payload: &JsonMap,
    record_id: &str,
    kind: RecordKind,
    revision: i64,
) -> StoreResult<JsonMap> {
    let mut merged = payload.clone();
    merged.insert("record_id".into(), record_id.into());
    merged.insert("record_kind".into(), kind.as_str().into());
    merged.insert("admitted_revision".into(), revision.into());
    Ok(owned_payload(&Json::Object(merged))?)
}

/// Every record of a campaign in order, and the current Campaign State they leave.
pub(crate) fn read_view(connection: &Connection, campaign_id: &str) -> StoreResult<CampaignContinuityView> {
    let (columns, rows) = named_rows(
        connection,
        "SELECT * FROM campaign_continuity_records WHERE campaign_id = ? ORDER BY sequence",
        &[&campaign_id],
    )?;
    let mut records = Vec::with_capacity(rows.len());
    let mut current_scene = None;
    let mut facts: BTreeMap<String, JsonMap> = BTreeMap::new();
    let mut entities: BTreeMap<String, JsonMap> = BTreeMap::new();
    let mut progress: BTreeMap<String, JsonMap> = BTreeMap::new();
    let mut reveals: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for values in rows {
        let row = Named { columns: &columns, values };
        let payload_raw = load_mapping(&row.text("payload_json")?);
        let basis_raw = sylvia_base::json::loads(&row.text("basis_message_ids_json")?)
            .map_err(|_| schema_identity("Campaign continuity provenance is invalid"))?;
        let basis: Option<Vec<String>> = match &basis_raw {
            Json::Array(items) => items.iter().map(|item| item.as_str().map(str::to_owned)).collect(),
            _ => None,
        };
        let (Some(payload_raw), Some(basis)) = (payload_raw, basis) else {
            return Err(schema_identity("Campaign continuity record is invalid"));
        };
        let payload = owned_payload(&Json::Object(payload_raw.clone()))?;
        let kind = row.text("kind")?;
        let record_id = row.text("record_id")?;
        let status = row.text("status")?;
        let revision = row.int("admitted_revision")?;
        records.push(CampaignContinuityRecord {
            entry_id: row.text("entry_id")?,
            record_id: record_id.clone(),
            kind: kind.clone(),
            status: status.clone(),
            payload: payload.clone(),
            basis_message_ids: basis,
            admitted_revision: revision,
            operation_id: row.optional_text("operation_id")?,
        });
        let active = status == RecordStatus::Active.as_str();
        match RecordKind::parse(&kind) {
            Some(RecordKind::Scene) => current_scene = active.then_some(payload),
            Some(kind @ (RecordKind::Fact | RecordKind::Entity)) => {
                let target = if kind == RecordKind::Fact { &mut facts } else { &mut entities };
                if active {
                    target.insert(
                        record_id.clone(),
                        with_record_fields(&payload_raw, &record_id, kind, revision)?,
                    );
                } else {
                    target.remove(&record_id);
                }
            }
            Some(RecordKind::PlanProgress) => {
                if active {
                    let mut merged = JsonMap::new();
                    merged.insert("record_id".into(), record_id.clone().into());
                    for (key, value) in &payload_raw {
                        merged.insert(key.clone(), value.clone());
                    }
                    progress.insert(record_id.clone(), owned_payload(&Json::Object(merged))?);
                } else {
                    progress.remove(&record_id);
                }
            }
            Some(RecordKind::Reveal) if active => {
                if let Some(Json::Array(audience)) = payload_raw.get("audience") {
                    reveals
                        .entry(record_id.clone())
                        .or_default()
                        .extend(audience.iter().filter_map(Json::as_str).map(str::to_owned));
                } else if !payload_raw.contains_key("audience") {
                    // A reveal without an audience is kept, revealed to no one yet.
                    reveals.entry(record_id.clone()).or_default();
                }
            }
            _ => {}
        }
    }
    let mut reveal_map = JsonMap::new();
    for (key, audience) in reveals {
        reveal_map.insert(key, Json::Array(audience.into_iter().map(Json::String).collect()));
    }
    Ok(CampaignContinuityView {
        current_scene,
        facts: facts.into_values().chain(entities.into_values()).collect(),
        reveals: owned_payload(&Json::Object(reveal_map))?,
        plan_progress: progress.into_values().collect(),
        records,
    })
}

/// Fail closed on malformed records or broken operation ownership.
pub(crate) fn verify_authority(connection: &Connection) -> StoreResult<()> {
    let (_, campaigns) = named_rows(
        connection,
        "SELECT DISTINCT campaign_id FROM campaign_continuity_records ORDER BY campaign_id",
        &[],
    )?;
    for row in campaigns {
        let campaign_id = stored_text(&row[0])?;
        read_view(connection, &campaign_id)?;
        let (_, sequences) = named_rows(
            connection,
            "SELECT sequence FROM campaign_continuity_records WHERE campaign_id = ? ORDER BY sequence",
            &[&campaign_id],
        )?;
        for (index, row) in sequences.iter().enumerate() {
            if stored_int(&row[0])? != i64::try_from(index).unwrap_or(i64::MAX) + 1 {
                return Err(schema_identity("Campaign continuity sequence is invalid"));
            }
        }
    }
    let orphan = connection
        .query_row(
            "SELECT 1 FROM campaign_continuity_records AS record \
             LEFT JOIN campaign_operations AS operation \
             ON operation.operation_id = record.operation_id \
             WHERE record.operation_id IS NOT NULL AND (operation.operation_id IS NULL \
             OR operation.operation_kind != 'commit_campaign_continuity' \
             OR operation.campaign_id != record.campaign_id \
             OR operation.resulting_revision != record.admitted_revision) LIMIT 1",
            [],
            |_| Ok(()),
        )
        .optional()?;
    if orphan.is_some() {
        return Err(schema_identity("Campaign continuity operation authority is invalid"));
    }
    Ok(())
}

/// DM evidence saved before migration 9 becomes continuity.
pub(crate) fn backfill_legacy_messages(connection: &Connection) -> StoreResult<()> {
    let (_, rows) = named_rows(
        connection,
        "SELECT session.campaign_id, message.session_id, message.message_id, \
         message.content_json FROM agent_session_messages AS message \
         JOIN agent_sessions AS session ON session.session_id = message.session_id \
         WHERE session.role = 'dm' AND session.campaign_id IS NOT NULL \
         AND message.kind = 'evidence' ORDER BY message.rowid",
        &[],
    )?;
    for row in rows {
        let Some(content) = load_mapping(&stored_text(&row[3])?) else { continue };
        let get = |key: &str| content.get(key).cloned().unwrap_or(Json::Null);
        let text_of = |key: &str| content.get(key).and_then(Json::as_str).map(str::to_owned);
        let mut payload = JsonMap::new();
        let (kind, record_id) = match content.get("kind").and_then(Json::as_str) {
            Some("campaign_scene") if text_of("act_id").is_some() => {
                payload.insert("act_id".into(), get("act_id"));
                payload.insert("location_id".into(), get("location_id"));
                payload.insert("summary".into(), get("summary"));
                payload.insert("origin".into(), "legacy_session_evidence".into());
                (RecordKind::Scene, "current_scene".to_owned())
            }
            Some("campaign_memory") if text_of("fact_id").is_some() => {
                payload.insert("category".into(), get("category"));
                payload.insert("text".into(), get("text"));
                payload.insert("visibility".into(), get("visibility"));
                payload.insert(
                    "known_by".into(),
                    content.get("known_by").cloned().unwrap_or_else(|| Json::Array(Vec::new())),
                );
                payload.insert(
                    "subjects".into(),
                    content.get("subjects").cloned().unwrap_or_else(|| Json::Array(Vec::new())),
                );
                payload.insert("origin".into(), "legacy_session_evidence".into());
                (RecordKind::Fact, text_of("fact_id").unwrap_or_default())
            }
            Some("campaign_secret_reveal") if text_of("secret_id").is_some() => {
                let secret = text_of("secret_id").unwrap_or_default();
                payload.insert("secret_id".into(), secret.clone().into());
                payload.insert(
                    "audience".into(),
                    content.get("audience").cloned().unwrap_or_else(|| Json::Array(Vec::new())),
                );
                payload.insert("origin".into(), "legacy_session_evidence".into());
                (RecordKind::Reveal, secret)
            }
            _ => continue,
        };
        let campaign_id = stored_text(&row[0])?;
        let legacy_key = format!("{}\0{}", stored_text(&row[1])?, stored_text(&row[2])?);
        let entry_id = format!("legacy-{}", &sha256_hex(legacy_key.as_bytes())[..32]);
        let basis: Vec<String> = match content.get("basis_message_ids") {
            Some(Json::Array(items)) => items.iter().filter_map(Json::as_str).map(str::to_owned).collect(),
            _ => Vec::new(),
        };
        let revision: Value = connection.query_row(
            "SELECT revision FROM campaigns WHERE campaign_id = ?",
            [&campaign_id],
            |row| row.get(0),
        )?;
        append_record(
            connection,
            &ContinuityAppend {
                campaign_id: &campaign_id,
                entry_id: &entry_id,
                record_id: &record_id,
                kind,
                status: RecordStatus::Active,
                payload: &payload,
                basis_message_ids: &basis,
                operation_id: None,
                admitted_revision: stored_int(&revision)?,
            },
        )?;
    }
    Ok(())
}

/// The receipt a committed continuity operation stored. Its result must name the operation row's
/// campaign and revision; the revision is compared as an integer, so a stored `5.0` or `true` is
/// refused. A result with other members is refused as 0.4.1 refused it: as a construction result
/// whose lane is invalid, or whose kind is invalid when it names a valid lane.
fn continuity_receipt_from(row: &Named<'_>) -> StoreResult<CampaignContinuityReceipt> {
    const MEMBERS: [&str; 5] = ["campaign_id", "operation_id", "record_id", "kind", "resulting_revision"];
    let result = load_payload(&row.text("result_json")?)?;
    let campaign_id = row.text("campaign_id")?;
    let resulting_revision = row.int("resulting_revision")?;
    if result.get("campaign_id").and_then(Json::as_str) != Some(campaign_id.as_str())
        || result.get("resulting_revision").and_then(json_int) != Some(resulting_revision)
    {
        return Err(schema_identity("Campaign operation result authority is invalid"));
    }
    if result.len() != MEMBERS.len() || !MEMBERS.iter().all(|member| result.contains_key(*member)) {
        let lane = result.get("lane").and_then(Json::as_str);
        return Err(schema_identity(if matches!(lane, Some("quick_start" | "customize")) {
            "Campaign operation result kind is invalid"
        } else {
            "Campaign operation lane authority is invalid"
        }));
    }
    let text = |key: &str| json_string(&result[key]);
    Ok(CampaignContinuityReceipt {
        campaign_id,
        operation_id: text("operation_id")?,
        record_id: text("record_id")?,
        kind: text("kind")?,
        resulting_revision,
    })
}

/// The receipt of a continuity operation already committed with this identity, or `None`; the
/// same identity with another kind or payload is an `IdempotencyConflict`.
fn continuity_operation_hit(
    connection: &Connection,
    operation_id: &str,
    payload_sha256: &str,
) -> StoreResult<Option<CampaignContinuityReceipt>> {
    let (columns, mut rows) =
        named_rows(connection, "SELECT * FROM campaign_operations WHERE operation_id = ?", &[&operation_id])?;
    if rows.is_empty() {
        return Ok(None);
    }
    let row = Named { columns: &columns, values: rows.swap_remove(0) };
    if row.text("operation_kind")? != "commit_campaign_continuity"
        || row.text("semantic_payload_sha256")? != payload_sha256
    {
        return Err(authority("IdempotencyConflict", "Campaign operation identity payload does not match"));
    }
    continuity_receipt_from(&row).map(Some)
}

impl AuthorityStore {
    pub fn commit_campaign_continuity(
        &self,
        command: &CampaignContinuityCommand,
    ) -> StoreResult<CampaignContinuityReceipt> {
        Ok(self.commit_campaign_continuity_batch(std::slice::from_ref(command))?.remove(0))
    }

    /// A complete Campaign File update in one transaction.
    pub fn commit_campaign_continuity_batch(
        &self,
        commands: &[CampaignContinuityCommand],
    ) -> StoreResult<Vec<CampaignContinuityReceipt>> {
        let prepared = prepare_batch(commands)?;
        let connection = self.connect()?;
        let result = connection
            .execute_batch("BEGIN IMMEDIATE")
            .map_err(StoreError::from)
            .and_then(|()| self.batch_on(&connection, &prepared, true));
        if !connection.is_autocommit() {
            let _ = connection.execute_batch("ROLLBACK");
        }
        result
    }

    /// The batch inside the caller's transaction (an action's Campaign File mechanics), which
    /// commits or rolls back with the caller's own work.
    pub(crate) fn commit_campaign_continuity_batch_in(
        &self,
        connection: &rusqlite::Connection,
        commands: &[CampaignContinuityCommand],
    ) -> StoreResult<Vec<CampaignContinuityReceipt>> {
        let prepared = prepare_batch(commands)?;
        self.batch_on(connection, &prepared, false)
    }

    /// The batch on `connection` after its checks; `own_transaction` when this call began the
    /// transaction, and so commits it (or rolls back a replay).
    fn batch_on(
        &self,
        connection: &rusqlite::Connection,
        prepared: &[Prepared<'_>],
        own_transaction: bool,
    ) -> StoreResult<Vec<CampaignContinuityReceipt>> {
        let first = prepared[0].command;
        (|| -> StoreResult<Vec<CampaignContinuityReceipt>> {
            self.ensure_campaign_schema(connection)?;
            let hits = prepared
                .iter()
                .map(|item| continuity_operation_hit(connection, &item.command.operation_id, &item.sha256))
                .collect::<StoreResult<Vec<_>>>()?;
            if hits.iter().any(Option::is_some) {
                if !hits.iter().all(Option::is_some) {
                    return Err(schema_identity("Campaign continuity batch replay is partial"));
                }
                if own_transaction {
                    connection.execute_batch("ROLLBACK")?;
                }
                return Ok(hits.into_iter().flatten().collect());
            }
            let campaign = first_row(
                connection,
                "SELECT lifecycle, writer, revision, current_lock_id FROM campaigns WHERE campaign_id = ?",
                &[&first.campaign_id],
            )?;
            let session = first_row(
                connection,
                "SELECT campaign_id, role, status FROM agent_sessions WHERE session_id = ?",
                &[&first.session_id],
            )?;
            let turn = connection
                .query_row(
                    "SELECT 1 FROM turns WHERE campaign_id = ? AND turn_id = ?",
                    [&first.campaign_id, &first.turn_id],
                    |_| Ok(()),
                )
                .optional()?;
            let Some((campaign_columns, campaign_values)) = campaign else {
                return Err(rejected("Campaign continuity campaign is unavailable", "command_rejected"));
            };
            let campaign = Named { columns: &campaign_columns, values: campaign_values };
            if campaign.text("lifecycle")? != LifecycleState::Active.as_str()
                || campaign.text("writer")? != WriterRole::Dm.as_str()
            {
                return Err(authority("WrongWriter", "Campaign State can be changed only by the active DM"));
            }
            if campaign.int("revision")? != first.expected_revision {
                return Err(authority("StaleRevision", "Campaign continuity expected revision is stale"));
            }
            let session_ok = match &session {
                Some((columns, values)) => {
                    let row = Named { columns, values: values.clone() };
                    row.text("campaign_id")? == first.campaign_id
                        && row.text("role")? == WriterRole::Dm.as_str()
                        && row.text("status")? == SessionStatus::Active.as_str()
                }
                None => false,
            };
            if !session_ok || turn.is_none() {
                return Err(rejected("Campaign continuity basis is unavailable", "command_rejected"));
            }
            let Some(lock_id) = campaign.optional_text("current_lock_id")? else {
                return Err(rejected(
                    "Campaign continuity requires an admitted package lock",
                    "command_rejected",
                ));
            };
            let mut receipts = Vec::with_capacity(prepared.len());
            for Prepared { command, kind, status, semantic, sha256 } in prepared {
                let resulting_revision = command
                    .expected_revision
                    .checked_add(1)
                    .ok_or_else(|| StoreError::Other("campaign revision overflow".into()))?;
                let mut result = JsonMap::new();
                result.insert("campaign_id".into(), command.campaign_id.clone().into());
                result.insert("operation_id".into(), command.operation_id.clone().into());
                result.insert("record_id".into(), command.record_id.clone().into());
                result.insert("kind".into(), command.kind.clone().into());
                result.insert("resulting_revision".into(), resulting_revision.into());
                connection.execute(
                    "INSERT INTO campaign_operations \
                     (operation_id, operation_kind, campaign_id, semantic_payload_json, \
                     semantic_payload_sha256, result_json, basis_turn_id, basis_lock_id, \
                     basis_revision, resulting_revision) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    params![
                        command.operation_id,
                        "commit_campaign_continuity",
                        command.campaign_id,
                        dump(semantic),
                        sha256,
                        dump(&Json::Object(owned_payload(&Json::Object(result))?)),
                        command.turn_id,
                        lock_id,
                        command.expected_revision,
                        resulting_revision,
                    ],
                )?;
                append_record(
                    connection,
                    &ContinuityAppend {
                        campaign_id: &command.campaign_id,
                        entry_id: &command.operation_id,
                        record_id: &command.record_id,
                        kind: *kind,
                        status: *status,
                        payload: &command.payload,
                        basis_message_ids: &command.basis_message_ids,
                        operation_id: Some(&command.operation_id),
                        admitted_revision: resulting_revision,
                    },
                )?;
                connection.execute(
                    "INSERT INTO campaign_revisions (campaign_id, revision, continuity_operation_id) VALUES (?, ?, ?)",
                    params![command.campaign_id, resulting_revision, command.operation_id],
                )?;
                receipts.push(CampaignContinuityReceipt {
                    campaign_id: command.campaign_id.clone(),
                    operation_id: command.operation_id.clone(),
                    record_id: command.record_id.clone(),
                    kind: command.kind.clone(),
                    resulting_revision,
                });
            }
            let count = i64::try_from(prepared.len()).unwrap_or(i64::MAX);
            let final_revision = first
                .expected_revision
                .checked_add(count)
                .ok_or_else(|| StoreError::Other("campaign revision overflow".into()))?;
            let updated = connection.execute(
                "UPDATE campaigns SET revision = ? WHERE campaign_id = ? AND revision = ?",
                params![final_revision, first.campaign_id, first.expected_revision],
            )?;
            if updated != 1 {
                return Err(authority(
                    "StaleRevision",
                    "Campaign continuity revision fence rejected admission",
                ));
            }
            if own_transaction {
                if let Some(fault) = &self.faults.before_commit {
                    fault()?;
                }
                connection.execute_batch("COMMIT")?;
            }
            Ok(receipts)
        })()
    }

    /// The current continuity view of one campaign.
    pub fn campaign_continuity_view(&self, campaign_id: &str) -> StoreResult<CampaignContinuityView> {
        let connection = self.connect()?;
        read_view(&connection, campaign_id)
    }
}

/// The number of a Plan's acts.
fn structure_len(acts: &[Json]) -> StoreResult<i64> {
    i64::try_from(acts.len()).map_err(|_| StoreError::Other("Stored plan structure is too long".into()))
}

/// A Plan's acts: `campaign_plan.structure` of its content. A Plan without one, or with one that
/// is not a list, has none.
fn plan_structure(row: &PlanRow) -> StoreResult<Vec<Json>> {
    let content = row.content()?;
    let Some(plan) = optional_field(&content, "campaign_plan")? else { return Ok(Vec::new()) };
    Ok(match optional_field(plan, "structure")? {
        Some(Json::Array(items)) => items.clone(),
        _ => Vec::new(),
    })
}

/// A stored value as JSON; bytes have no JSON form.
fn sql_json(value: &Value) -> StoreResult<Json> {
    Ok(match value {
        Value::Null => Json::Null,
        Value::Integer(number) => Json::from(*number),
        Value::Real(number) => Json::from(*number),
        Value::Text(text) => Json::String(text.clone()),
        Value::Blob(_) => {
            return Err(StoreError::Other("Safe payload values must be JSON compatible".into()))
        }
    })
}

/// Where the session holds the last of these messages, if it holds any.
fn last_place(connection: &Connection, session_id: &str, message_ids_json: &str) -> StoreResult<Option<i64>> {
    let place: Value = connection.query_row(
        "SELECT MAX(sequence) FROM agent_session_messages WHERE session_id = ? \
         AND message_id IN (SELECT value FROM json_each(?))",
        params![session_id, message_ids_json],
        |row| row.get(0),
    )?;
    Ok(value_int(&place))
}

/// The saved narration after a committed response basis, if any.
fn act_marker_anchor(
    connection: &Connection,
    session_id: &str,
    basis_json: &str,
) -> StoreResult<Option<String>> {
    let Some(basis) = last_place(connection, session_id, basis_json)? else { return Ok(None) };
    let next_input: Value = connection.query_row(
        "SELECT MIN(sequence) FROM agent_session_messages WHERE session_id = ? \
         AND sequence > ? AND (kind = 'user' OR json_extract(content_json, '$.kind') \
         IN ('campaign_start', 'player_action_response'))",
        params![session_id, &basis],
        |row| row.get(0),
    )?;
    let anchor: Option<Value> = connection
        .query_row(
            "SELECT message_id FROM agent_session_messages WHERE session_id = ? \
             AND sequence >= ? AND (? IS NULL OR sequence < ?) \
             AND kind = 'canonical_reference' \
             AND json_extract(content_json, '$.event_type') = 'talk' \
             ORDER BY sequence DESC LIMIT 1",
            params![session_id, &basis, &next_input, &next_input],
            |row| row.get(0),
        )
        .optional()?;
    anchor.map(|value| stored_text(&value)).transpose()
}

/// Saved chapter boundaries as ordinals, never private Plan titles or summaries. Completion
/// needs an explicit resolved act; beginning needs a saved scene in it.
pub fn read_act_markers(
    connection: &Connection,
    session_id: &str,
    campaign_id: &str,
) -> StoreResult<Vec<JsonMap>> {
    let mut structure = Vec::new();
    for row in adventure_rows(connection, campaign_id)? {
        structure.extend(plan_structure(&row)?);
    }
    // A repeated act id keeps its last ordinal.
    let mut ordinals: HashMap<String, i64> = HashMap::new();
    for (index, act) in structure.iter().enumerate() {
        if let Json::Object(map) = act {
            if let Some(Json::String(id)) = map.get("id") {
                let ordinal = i64::try_from(index).ok().and_then(|index| index.checked_add(1));
                ordinals.insert(
                    id.clone(),
                    ordinal.ok_or_else(|| StoreError::Other("act ordinal overflow".into()))?,
                );
            }
        }
    }
    if ordinals.is_empty() {
        return Ok(Vec::new());
    }
    let (columns, rows) = named_rows(
        connection,
        "SELECT kind, record_id, operation_id, basis_message_ids_json, \
         json_extract(payload_json, '$.act_id') AS act_id \
         FROM campaign_continuity_records WHERE campaign_id = ? AND status = 'active' \
         AND (kind = 'scene' OR (kind = 'plan_progress' \
         AND json_extract(payload_json, '$.status') = 'resolved')) ORDER BY sequence",
        &[&campaign_id],
    )?;
    let mut begun: HashSet<String> = HashSet::new();
    let mut completed: HashSet<String> = HashSet::new();
    let mut anchors: HashMap<String, Option<String>> = HashMap::new();
    let mut markers = Vec::new();
    for values in rows {
        let row = Named { columns: &columns, values };
        let is_scene = value_text(row.get("kind")?) == Some("scene");
        let act_id = row.get(if is_scene { "act_id" } else { "record_id" })?;
        let Some(act_id) = value_text(act_id).map(str::to_owned) else { continue };
        let Some(&ordinal) = ordinals.get(&act_id) else { continue };
        let seen = if is_scene { &mut begun } else { &mut completed };
        if seen.contains(&act_id) {
            continue;
        }
        // The initial seeded scene establishes the first act without an announcement.
        if row.get("operation_id")? == &Value::Null {
            if is_scene {
                seen.insert(act_id);
            }
            continue;
        }
        let basis_json = stored_text(row.get("basis_message_ids_json")?)?;
        if !anchors.contains_key(&basis_json) {
            let anchor = act_marker_anchor(connection, session_id, &basis_json)?;
            anchors.insert(basis_json.clone(), anchor);
        }
        let Some(anchor) = anchors[&basis_json].clone() else { continue };
        seen.insert(act_id);
        let status = if is_scene { "begins" } else { "complete" };
        let mut marker = JsonMap::new();
        marker.insert("marker_id".into(), format!("act-{ordinal}-{status}").into());
        marker.insert("after_message_id".into(), anchor.into());
        marker.insert("act_number".into(), ordinal.into());
        marker.insert("status".into(), status.into());
        markers.push(marker);
    }
    Ok(markers)
}

/// One adventure's earned ending and the player's choice, without private ending prose; its
/// acts are numbered after `act_offset`.
fn campaign_ending(
    connection: &Connection,
    session_id: &str,
    campaign_id: &str,
    plan_row: &PlanRow,
    act_offset: i64,
) -> StoreResult<Option<JsonMap>> {
    let content = plan_row.content()?;
    let Some(Json::Object(plan)) = optional_field(&content, "campaign_plan")? else { return Ok(None) };
    let plan_json = Json::Object(plan.clone());
    // A repeated progress id keeps its first position and its last ending.
    let mut endings: Vec<(String, JsonMap)> = Vec::new();
    for item in intended_endings(plan) {
        let key = ending_progress_id(item)?;
        match endings.iter_mut().find(|(existing, _)| *existing == key) {
            Some(entry) => entry.1 = item.clone(),
            None => endings.push((key, item.clone())),
        }
    }
    if endings.is_empty() {
        return Ok(None);
    }
    let (columns, rows) = named_rows(
        connection,
        "SELECT record_id, payload_json, basis_message_ids_json FROM campaign_continuity_records \
         WHERE campaign_id = ? AND kind = 'plan_progress' AND status = 'active' ORDER BY sequence",
        &[&campaign_id],
    )?;
    let rows: Vec<Named<'_>> = rows.into_iter().map(|values| Named { columns: &columns, values }).collect();
    let progress = rows
        .iter()
        .map(|row| json_loads(&stored_text(row.get("payload_json")?)?))
        .collect::<StoreResult<Vec<_>>>()?;
    let resolved = resolved_progress(progress.iter())?;
    let ending_of = |id: &str| endings.iter().find(|(key, _)| key == id).map(|(_, ending)| ending);
    let mut reached = None;
    for row in rows.iter().rev() {
        if let Some(id) = value_text(row.get("record_id")?) {
            if ending_of(id).is_some() && resolved.contains(id) {
                reached = Some(id.to_owned());
                break;
            }
        }
    }
    let Some(reached) = reached else { return Ok(None) };
    let ending = ending_of(&reached).cloned().expect("the reached ending is declared");
    if !required_ending_items(plan, &ending)?.is_subset(&resolved) {
        return Ok(None);
    }
    let mut first = None;
    for row in &rows {
        if value_text(row.get("record_id")?) == Some(reached.as_str()) {
            let payload = json_loads(&stored_text(row.get("payload_json")?)?)?;
            if optional_field(&payload, "status")?.is_some_and(|status| status == &Json::from("resolved")) {
                first = Some(row);
                break;
            }
        }
    }
    let Some(first) = first else {
        return Err(StoreError::Other("The reached ending has no resolved progress".into()));
    };
    let basis_json = stored_text(first.get("basis_message_ids_json")?)?;
    let Some(anchor) = act_marker_anchor(connection, session_id, &basis_json)? else { return Ok(None) };
    let reached_at = last_place(connection, session_id, &basis_json)?;
    let ending_json = Json::Object(ending);
    let ending_id = field(&ending_json, "id")?.clone();
    // An ending is chosen once, after it was reached: nothing before it is looked at.
    let choice: Option<Value> = connection
        .query_row(
            "SELECT json_extract(content_json, '$.campaign_ending_choice.choice') \
             FROM agent_session_messages WHERE session_id = ? AND sequence > ? AND kind = 'user' \
             AND json_extract(content_json, '$.campaign_ending_choice.ending_id') = ? \
             ORDER BY sequence LIMIT 1",
            params![session_id, reached_at, bind_json(&ending_id)?],
            |row| row.get(0),
        )
        .optional()?;
    let act_number = if required_story_items(plan)?.is_subset(&resolved) {
        // A structure that is not a list has no acts.
        let acts = field(&plan_json, "structure")?.as_array().map_or(&[][..], Vec::as_slice);
        let length = structure_len(acts)?;
        Json::from(
            act_offset.checked_add(length).ok_or_else(|| StoreError::Other("act number overflow".into()))?,
        )
    } else {
        Json::Null
    };
    let mut result = JsonMap::new();
    result.insert("ending_id".into(), ending_id);
    result.insert("after_message_id".into(), anchor.into());
    result.insert("act_number".into(), act_number);
    result.insert("plan_title".into(), field(&plan_json, "title")?.clone());
    result.insert("open_world".into(), field(&ending_json, "open_world")?.clone());
    result.insert("has_after_story".into(), Json::Bool(!field(&ending_json, "after_story")?.is_null()));
    result.insert(
        "choice".into(),
        match choice {
            Some(value) => sql_json(&value)?,
            None => Json::Null,
        },
    );
    Ok(Some(owned_payload(&Json::Object(result))?))
}

/// The current adventure's ending, its acts numbered after the earlier adventures'.
pub fn read_campaign_ending(
    connection: &Connection,
    session_id: &str,
    campaign_id: &str,
) -> StoreResult<Option<JsonMap>> {
    let adventures = adventure_rows(connection, campaign_id)?;
    let Some((current, earlier)) = adventures.split_last() else { return Ok(None) };
    let mut offset: i64 = 0;
    for row in earlier {
        offset = offset
            .checked_add(structure_len(&plan_structure(row)?)?)
            .ok_or_else(|| StoreError::Other("act offset overflow".into()))?;
    }
    campaign_ending(connection, session_id, campaign_id, current, offset)
}

/// Earlier adventures' completion cards (marked `historical`) and the current one's.
pub fn read_campaign_endings(
    connection: &Connection,
    session_id: &str,
    campaign_id: &str,
) -> StoreResult<Vec<JsonMap>> {
    let adventures = adventure_rows(connection, campaign_id)?;
    let mut result = Vec::new();
    let mut offset: i64 = 0;
    for (index, row) in adventures.iter().enumerate() {
        if let Some(mut ending) = campaign_ending(connection, session_id, campaign_id, row, offset)? {
            if index + 1 < adventures.len() {
                ending.insert("historical".into(), Json::Bool(true));
            }
            result.push(owned_payload(&Json::Object(ending))?);
        }
        offset = offset
            .checked_add(structure_len(&plan_structure(row)?)?)
            .ok_or_else(|| StoreError::Other("act offset overflow".into()))?;
    }
    Ok(result)
}

fn initial_entry_id(campaign_id: &str, record_id: &str, kind: &str) -> String {
    let digest = sha256_hex(format!("{campaign_id}\0{kind}\0{record_id}").as_bytes());
    format!("initial-{}", &digest[..32])
}

fn append_initial(
    connection: &Connection,
    campaign_id: &str,
    record_id: &str,
    kind: RecordKind,
    payload: &JsonMap,
    admitted_revision: i64,
) -> StoreResult<()> {
    append_record(
        connection,
        &ContinuityAppend {
            campaign_id,
            entry_id: &initial_entry_id(campaign_id, record_id, kind.as_str()),
            record_id,
            kind,
            status: RecordStatus::Active,
            payload,
            basis_message_ids: &[],
            operation_id: None,
            admitted_revision,
        },
    )
}

/// One record a handoff seeds beside the accepted Plan's: its identity, its kind (`entity` or
/// `fact`) and payload. A No Ruleset campaign's party arrives this way.
#[derive(Debug, Clone, PartialEq)]
pub struct InitialRecord {
    pub record_id: String,
    pub kind: &'static str,
    pub payload: JsonMap,
}

/// Seed `records` as accepted initial state, after the Plan's own (which may be none).
pub fn seed_initial_records(
    connection: &Connection,
    campaign_id: &str,
    records: &[InitialRecord],
    admitted_revision: i64,
) -> StoreResult<()> {
    for record in records {
        let kind = match record.kind {
            "entity" => RecordKind::Entity,
            "fact" => RecordKind::Fact,
            _ => return Err(value_error("An initial record must be an entity or a fact")),
        };
        append_initial(connection, campaign_id, &record.record_id, kind, &record.payload, admitted_revision)?;
    }
    Ok(())
}

/// Materialise the accepted Plan's initial facts without promoting future preparation. A
/// campaign that already has continuity is left as it is.
pub fn seed_initial_state(
    connection: &Connection,
    campaign_id: &str,
    plan: &JsonMap,
    admitted_revision: i64,
) -> StoreResult<()> {
    if connection
        .query_row(
            "SELECT 1 FROM campaign_continuity_records WHERE campaign_id = ? LIMIT 1",
            [campaign_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some()
    {
        return Ok(());
    }
    let mut first_act_id = Json::Null;
    if let Some(Json::Array(items)) = plan.get("structure") {
        if let Some(Json::Object(first)) = items.iter().find(|item| item.is_object()) {
            if let Some(Json::String(id)) = first.get("id") {
                first_act_id = Json::String(id.clone());
            }
        }
    }
    if let Some(Json::Object(start)) = plan.get("starting_location") {
        let mut payload = JsonMap::new();
        payload.insert("act_id".into(), first_act_id);
        payload.insert("location_id".into(), start.get("id").cloned().unwrap_or(Json::Null));
        payload.insert("starting_location".into(), Json::Object(start.clone()));
        payload.insert("summary".into(), Json::Null);
        payload.insert("origin".into(), "accepted_initial_state".into());
        append_initial(
            connection,
            campaign_id,
            "current_scene",
            RecordKind::Scene,
            &payload,
            admitted_revision,
        )?;
    }
    if is_no_ruleset_plan(plan) {
        for (record_id, payload) in no_ruleset_world_records(plan)? {
            append_initial(
                connection,
                campaign_id,
                &record_id,
                RecordKind::Entity,
                &payload,
                admitted_revision,
            )?;
        }
    }
    let facts = match plan.get("initial_state") {
        Some(Json::Object(state)) => state.get("facts"),
        _ => None,
    };
    let Some(Json::Array(facts)) = facts else { return Ok(()) };
    for (index, raw) in facts.iter().enumerate() {
        let fallback = || format!("initial-fact-{index}");
        let (text, known_by, record_id) = match raw {
            Json::String(text) => (text.clone(), vec!["player".to_owned()], fallback()),
            Json::Object(fact) => match fact.get("fact") {
                Some(Json::String(text)) => {
                    let known_by = match fact.get("known_by") {
                        Some(Json::Array(items)) => {
                            items.iter().filter_map(|item| item.as_str().map(str::to_owned)).collect()
                        }
                        _ => Vec::new(),
                    };
                    let record_id = match fact.get("id") {
                        Some(Json::String(id)) => id.clone(),
                        _ => fallback(),
                    };
                    (text.clone(), known_by, record_id)
                }
                _ => continue,
            },
            _ => continue,
        };
        let visibility =
            if known_by.iter().any(|item| item == "player") { "player_known" } else { "gm_private" };
        let mut payload = JsonMap::new();
        payload.insert("category".into(), "continuity".into());
        payload.insert("text".into(), text.into());
        payload.insert("visibility".into(), visibility.into());
        payload.insert("known_by".into(), Json::Array(known_by.into_iter().map(Json::String).collect()));
        payload.insert("subjects".into(), Json::Array(Vec::new()));
        payload.insert("origin".into(), "accepted_initial_state".into());
        append_initial(connection, campaign_id, &record_id, RecordKind::Fact, &payload, admitted_revision)?;
    }
    Ok(())
}

/// Migration 9's seeding step: each campaign's latest accepted Plan, if its content holds a
/// structured `campaign_plan`.
pub(crate) fn seed_accepted_plans(connection: &Connection) -> StoreResult<()> {
    let (columns, rows) = named_rows(
        connection,
        "SELECT plan.campaign_id, plan.content_json, plan.resulting_campaign_revision \
         FROM campaign_plans AS plan JOIN (\
         SELECT campaign_id, MAX(plan_revision) AS plan_revision FROM campaign_plans \
         WHERE acceptance_status = 'accepted' GROUP BY campaign_id\
         ) AS accepted ON accepted.campaign_id = plan.campaign_id \
         AND accepted.plan_revision = plan.plan_revision ORDER BY plan.campaign_id",
        &[],
    )?;
    for values in rows {
        let row = Named { columns: &columns, values };
        let Some(content) = load_mapping(&stored_text(row.get("content_json")?)?) else { continue };
        if let Some(Json::Object(plan)) = content.get("campaign_plan") {
            seed_initial_state(
                connection,
                &row.text("campaign_id")?,
                plan,
                row.int("resulting_campaign_revision")?,
            )?;
        }
    }
    Ok(())
}

/// One checked command of a batch, with its parsed kind and status and its semantic payload and
/// that payload's SHA-256.
struct Prepared<'a> {
    command: &'a CampaignContinuityCommand,
    kind: RecordKind,
    status: RecordStatus,
    semantic: Json,
    sha256: String,
}

/// A batch's checks before any connection: each command's identities, kind, status, payload and
/// shared basis.
fn prepare_batch(commands: &[CampaignContinuityCommand]) -> StoreResult<Vec<Prepared<'_>>> {
    let Some(first) = commands.first() else {
        return Err(rejected("Campaign continuity batch is empty", "command_rejected"));
    };
    if commands.len() > 64 {
        return Err(rejected("Campaign continuity batch is too large", "command_rejected"));
    }
    let mut operation_ids = BTreeSet::new();
    let mut prepared = Vec::with_capacity(commands.len());
    for (index, command) in commands.iter().enumerate() {
        for (value, label) in [
            (&command.campaign_id, "Campaign continuity campaign"),
            (&command.operation_id, "Campaign continuity operation"),
            (&command.session_id, "Campaign continuity session"),
            (&command.turn_id, "Campaign continuity turn"),
            (&command.record_id, "Campaign continuity record"),
        ] {
            validate_authority_identity(value, label, false)?;
        }
        for message_id in &command.basis_message_ids {
            validate_authority_identity(message_id, "Campaign continuity basis message", false)?;
        }
        let Some(kind) = RecordKind::parse(&command.kind) else {
            return Err(rejected("Campaign continuity kind is unsupported", "command_rejected"));
        };
        let Some(status) = RecordStatus::parse(&command.status) else {
            return Err(rejected("Campaign continuity status is unsupported", "command_rejected"));
        };
        if command.expected_revision < 0 || !canonical_payload_is_safe(&Json::Object(command.payload.clone()))
        {
            return Err(rejected("Campaign continuity payload is invalid", "command_rejected"));
        }
        let offset = i64::try_from(index).unwrap_or(i64::MAX);
        if command.campaign_id != first.campaign_id
            || command.session_id != first.session_id
            || command.turn_id != first.turn_id
            || Some(command.expected_revision) != first.expected_revision.checked_add(offset)
        {
            return Err(rejected("Campaign continuity batch basis is inconsistent", "command_rejected"));
        }
        if !operation_ids.insert(command.operation_id.clone()) {
            return Err(rejected("Campaign continuity batch operation is duplicated", "command_rejected"));
        }
        let mut semantic = JsonMap::new();
        semantic.insert("operation_id".into(), command.operation_id.clone().into());
        semantic.insert("operation_kind".into(), "commit_campaign_continuity".into());
        semantic.insert("campaign_id".into(), command.campaign_id.clone().into());
        semantic.insert("session_id".into(), command.session_id.clone().into());
        semantic.insert("turn_id".into(), command.turn_id.clone().into());
        semantic.insert("kind".into(), command.kind.clone().into());
        semantic.insert("record_id".into(), command.record_id.clone().into());
        semantic.insert("status".into(), command.status.clone().into());
        semantic.insert("payload".into(), Json::Object(command.payload.clone()));
        semantic.insert(
            "basis_message_ids".into(),
            Json::Array(command.basis_message_ids.iter().cloned().map(Json::String).collect()),
        );
        let semantic = Json::Object(owned_payload(&Json::Object(semantic))?);
        let sha256 = sha256_hex(canonical_json_bytes(&semantic));
        prepared.push(Prepared { command, kind, status, semantic, sha256 });
    }
    Ok(prepared)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn receipt(result: &str) -> StoreResult<CampaignContinuityReceipt> {
        let columns = ["result_json", "campaign_id", "resulting_revision"].map(String::from);
        let values = vec![Value::Text(result.into()), Value::Text("c".into()), Value::Integer(5)];
        continuity_receipt_from(&Named { columns: &columns, values })
    }

    #[test]
    fn a_stored_receipt_with_other_members_is_refused_as_0_4_1_refused_it() {
        let exact =
            r#"{"campaign_id":"c","kind":"fact","operation_id":"o","record_id":"r","resulting_revision":5}"#;
        assert_eq!(receipt(exact).unwrap().record_id, "r");
        let message = |result: &str| receipt(result).unwrap_err().rejection().unwrap().message;
        let extra = r#"{"campaign_id":"c","extra":1,"kind":"fact","operation_id":"o","record_id":"r","resulting_revision":5}"#;
        let missing = r#"{"campaign_id":"c","kind":"fact","operation_id":"o","resulting_revision":5}"#;
        let lane = r#"{"campaign_id":"c","kind":"fact","lane":"customize","operation_id":"o","record_id":"r","resulting_revision":5}"#;
        let float = r#"{"campaign_id":"c","kind":"fact","operation_id":"o","record_id":"r","resulting_revision":5.0}"#;
        assert_eq!(message(extra), "Campaign operation lane authority is invalid");
        assert_eq!(message(missing), "Campaign operation lane authority is invalid");
        assert_eq!(message(lane), "Campaign operation result kind is invalid");
        assert_eq!(message(float), "Campaign operation result authority is invalid");
        assert_eq!(receipt(extra).unwrap_err().rejection().unwrap().error_type, Some("SchemaIdentityError"));
    }
}
