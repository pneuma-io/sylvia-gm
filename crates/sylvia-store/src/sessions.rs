//! Sessions and messages, part 1: agent sessions, standalone Builder chats, message appends and
//! reads, and the status, model and reasoning-preference updates.
//!
//! Also here: mechanics activity on messages, activity bases, history pages, Plans and handoffs,
//! human review, and child sessions with their returned evidence.

use crate::authority_store::AuthorityStore;
use crate::campaigns::session_from_row;
use crate::error::{authority, rejected, value_error, StoreError, StoreResult};
use crate::json_text::{dump, field, json_string, session_payload};
use crate::plans::{plan_from_row, read_plan};
use crate::player_reads::{after_prefix, json_list};
use crate::rows::{
    first, named_rows, parse, require_active_campaign, stored_int, stored_text, value_int, Named,
};
use rusqlite::types::Value;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use sylvia_base::hash::sha256_hex;
use sylvia_base::{text, Json, JsonMap};
use sylvia_domain::authority::{owned_payload, LifecycleState, WriterRole};
use sylvia_domain::session::{
    agent_session_payload_sha256, builder_chat_payload_sha256, BuilderChatRecord, BuilderDMHandoff,
    CampaignPlan, ChildEvidence, ContentKind, SessionActivityBasis, SessionContext, SessionHistoryPage,
    SessionMessage, SessionMessageKind, SessionRecord, SessionRecordFields, SessionStatus,
    CANONICAL_REFERENCE_ID, COMPACTION_REQUEST_ID, COMPACTION_TERMINAL_ID, MECHANICS_ACTIVITY_ID,
};

pub(crate) fn table_exists(connection: &Connection, name: &str) -> StoreResult<bool> {
    Ok(connection
        .query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?", [name], |_| Ok(()))
        .optional()?
        .is_some())
}

fn builder_chat_from_row(row: &Named<'_>) -> StoreResult<BuilderChatRecord> {
    let preference = |column: &str| -> StoreResult<Option<String>> {
        if row.has(column) {
            row.optional_text(column)
        } else {
            Ok(None)
        }
    };
    let session = SessionRecord::new(SessionRecordFields {
        session_id: row.text("session_id")?,
        campaign_id: None,
        role: WriterRole::Builder,
        provider_id: row.text("provider_id")?,
        model_id: row.text("model_id")?,
        status: parse(&row.text("status")?, SessionStatus::parse, "SessionStatus")?,
        reasoning_effort: preference("reasoning_effort")?,
        reasoning_effort_once: preference("reasoning_effort_once")?,
        ..SessionRecordFields::default()
    })?;
    let record = BuilderChatRecord::new(session, row.text("display_name")?, row.int("created_ordinal")?)?;
    if row.text("payload_sha256")? != builder_chat_payload_sha256(&record) {
        return Err(value_error("Stored standalone Builder chat payload identity is invalid"));
    }
    Ok(record)
}

pub(crate) fn read_session(connection: &Connection, session_id: &str) -> StoreResult<SessionRecord> {
    if let Some((columns, values)) =
        first(connection, "SELECT * FROM agent_sessions WHERE session_id = ?", &[&session_id])?
    {
        return session_from_row(&Named { columns: &columns, values });
    }
    if !table_exists(connection, "standalone_builder_chats")? {
        return Err(rejected("Agent session is unavailable", "session_unavailable"));
    }
    match first(connection, "SELECT * FROM standalone_builder_chats WHERE session_id = ?", &[&session_id])? {
        Some((columns, values)) => {
            Ok(builder_chat_from_row(&Named { columns: &columns, values })?.session().clone())
        }
        None => Err(rejected("Agent session is unavailable", "session_unavailable")),
    }
}

fn read_builder_chat(connection: &Connection, session_id: &str) -> StoreResult<BuilderChatRecord> {
    match first(connection, "SELECT * FROM standalone_builder_chats WHERE session_id = ?", &[&session_id])? {
        Some((columns, values)) => builder_chat_from_row(&Named { columns: &columns, values }),
        None => Err(rejected("Builder chat is unavailable", "session_unavailable")),
    }
}

/// Newest first.
pub(crate) fn read_builder_chats(connection: &Connection) -> StoreResult<Vec<BuilderChatRecord>> {
    let (columns, rows) =
        named_rows(connection, "SELECT * FROM standalone_builder_chats ORDER BY created_ordinal DESC", &[])?;
    rows.into_iter().map(|values| builder_chat_from_row(&Named { columns: &columns, values })).collect()
}

pub(crate) fn message_from_row(row: &Named<'_>) -> StoreResult<SessionMessage> {
    let canonical_sequence = match row.get("canonical_sequence")? {
        Value::Null => None,
        _ => Some(row.int("canonical_sequence")?),
    };
    Ok(SessionMessage::new(
        row.text("session_id")?,
        row.int("sequence")?,
        row.text("message_id")?,
        parse(&row.text("kind")?, SessionMessageKind::parse, "SessionMessageKind")?,
        &Json::Object(session_payload(&row.text("content_json")?)?),
        canonical_sequence,
    )?)
}

fn message_table(session: &SessionRecord) -> &'static str {
    if session.campaign_id().is_none() {
        "standalone_builder_chat_messages"
    } else {
        "agent_session_messages"
    }
}

/// Every saved message of a session, decoded from its rows. It takes longer as a chat grows, so a
/// Game Master's reply does it once (`read_meter::whole_chats` counts it in tests).
pub(crate) fn read_messages(connection: &Connection, session_id: &str) -> StoreResult<Vec<SessionMessage>> {
    let session = read_session(connection, session_id)?;
    let (columns, rows) = named_rows(
        connection,
        &format!("SELECT * FROM {} WHERE session_id = ? ORDER BY sequence", message_table(&session)),
        &[&session_id],
    )?;
    #[cfg(feature = "read-meter")]
    crate::read_meter::whole_chat(session_id, rows.len());
    rows.into_iter().map(|values| message_from_row(&Named { columns: &columns, values })).collect()
}

pub(crate) fn append_message(
    connection: &Connection,
    session_id: &str,
    message_id: &str,
    kind: SessionMessageKind,
    content: &JsonMap,
    canonical_sequence: Option<i64>,
) -> StoreResult<SessionMessage> {
    let session = read_session(connection, session_id)?;
    if let Some(campaign) = session.campaign_id() {
        require_active_campaign(connection, campaign)?;
    }
    let table = message_table(&session);
    if let Some((columns, values)) = first(
        connection,
        &format!("SELECT * FROM {table} WHERE session_id = ? AND message_id = ?"),
        &[&session_id, &message_id],
    )? {
        let captured = message_from_row(&Named { columns: &columns, values })?;
        if captured.kind() != kind
            || Json::Object(captured.content().clone()) != Json::Object(content.clone())
            || captured.canonical_sequence() != canonical_sequence
        {
            return Err(authority("IdempotencyConflict", "Agent message identity payload does not match"));
        }
        return Ok(captured);
    }
    let status = session.fields().status;
    let terminal_kind = content.get("kind").and_then(Json::as_str);
    let stopped_terminal = status == SessionStatus::Stopped
        && kind == SessionMessageKind::Evidence
        && matches!(
            terminal_kind,
            Some("session_attempt_terminal" | "builder_attempt_terminal" | "builder_title_preference")
        );
    if status != SessionStatus::Active
        && !(status == SessionStatus::Stopped
            && (kind == SessionMessageKind::CanonicalReference || stopped_terminal))
    {
        return Err(rejected("Agent session is not active", "command_rejected"));
    }
    if let Some(sequence) = canonical_sequence {
        let Some(campaign) = session.campaign_id() else {
            return Err(rejected("Standalone Builder chats have no campaign chronology", "command_rejected"));
        };
        if first(
            connection,
            "SELECT campaign_id FROM canonical_events WHERE campaign_id = ? AND sequence = ?",
            &[&campaign, &sequence],
        )?
        .is_none()
        {
            return Err(rejected("Canonical session reference is unavailable", "command_rejected"));
        }
    }
    let next: i64 = connection.query_row(
        &format!("SELECT COALESCE(MAX(sequence), 0) + 1 FROM {table} WHERE session_id = ?"),
        [session_id],
        |row| row.get(0),
    )?;
    let record = SessionMessage::new(
        session_id,
        next,
        message_id,
        kind,
        &Json::Object(content.clone()),
        canonical_sequence,
    )?;
    crate::display_changes::inserting(&record, || {
        connection.execute(
            &format!(
                "INSERT INTO {table} (session_id, sequence, message_id, kind, content_json, canonical_sequence) \
                 VALUES (?, ?, ?, ?, ?, ?)"
            ),
            params![
                session_id,
                next,
                message_id,
                kind.as_str(),
                dump(&Json::Object(content.clone())),
                canonical_sequence
            ],
        )
    })?;
    Ok(record)
}

fn with_fields(
    record: &SessionRecord,
    change: impl FnOnce(&mut SessionRecordFields),
) -> StoreResult<SessionRecord> {
    let mut fields = record.fields().clone();
    change(&mut fields);
    Ok(SessionRecord::new(fields)?)
}

/// Write one session's changed columns and its new payload identity, in whichever table holds it.
fn store_session(
    connection: &Connection,
    updated: &SessionRecord,
    assignments: &str,
    values: &[&dyn rusqlite::ToSql],
) -> StoreResult<()> {
    let session_id = updated.session_id();
    let (table, digest) = if updated.campaign_id().is_none() {
        let chat = read_builder_chat(connection, session_id)?;
        let updated_chat =
            BuilderChatRecord::new(updated.clone(), chat.display_name(), chat.created_ordinal())?;
        ("standalone_builder_chats", builder_chat_payload_sha256(&updated_chat))
    } else {
        ("agent_sessions", agent_session_payload_sha256(updated))
    };
    let mut all: Vec<&dyn rusqlite::ToSql> = values.to_vec();
    all.push(&digest);
    all.push(&session_id);
    connection.execute(
        &format!("UPDATE {table} SET {assignments}payload_sha256 = ? WHERE session_id = ?"),
        all.as_slice(),
    )?;
    Ok(())
}

pub(crate) fn update_session_status(
    connection: &Connection,
    session_id: &str,
    status: SessionStatus,
) -> StoreResult<SessionRecord> {
    let current = read_session(connection, session_id)?;
    if let Some(campaign) = current.campaign_id() {
        require_active_campaign(connection, campaign)?;
    }
    let from = current.fields().status;
    if from == status {
        return Ok(current);
    }
    if from != SessionStatus::Active
        && !(from == SessionStatus::ReviewRequired && status == SessionStatus::Stopped)
    {
        return Err(rejected("Agent session is not active", "command_rejected"));
    }
    let updated = with_fields(&current, |fields| fields.status = status)?;
    store_session(connection, &updated, "status = ?, ", &[&status.as_str()])?;
    read_session(connection, session_id)
}

pub(crate) fn restore_stopped_session(
    connection: &Connection,
    session_id: &str,
) -> StoreResult<SessionRecord> {
    let current = read_session(connection, session_id)?;
    if current.fields().status != SessionStatus::Stopped {
        return Err(rejected("Designated campaign session is not stopped", "command_rejected"));
    }
    let updated = with_fields(&current, |fields| fields.status = SessionStatus::Active)?;
    let (table, digest) = if current.campaign_id().is_none() {
        let chat = read_builder_chat(connection, session_id)?;
        let updated_chat =
            BuilderChatRecord::new(updated.clone(), chat.display_name(), chat.created_ordinal())?;
        ("standalone_builder_chats", builder_chat_payload_sha256(&updated_chat))
    } else {
        ("agent_sessions", agent_session_payload_sha256(&updated))
    };
    connection.execute(
        &format!("UPDATE {table} SET status = 'active', payload_sha256 = ? WHERE session_id = ? AND status = 'stopped'"),
        params![digest, session_id],
    )?;
    read_session(connection, session_id)
}

fn update_session_model(
    connection: &Connection,
    session_id: &str,
    provider_id: &str,
    model_id: &str,
) -> StoreResult<SessionRecord> {
    let current = read_session(connection, session_id)?;
    let updated = with_fields(&current, |fields| {
        fields.provider_id = provider_id.to_owned();
        fields.model_id = model_id.to_owned();
    })?;
    if current.campaign_id().is_some() {
        // Older openings omitted the provider from their chronology. Preserve it before
        // changing the session; the opening digest still binds its value.
        if let Some((columns, values)) = first(
            connection,
            "SELECT handoff_id, safe_payload_json FROM builder_dm_handoffs WHERE dm_session_id = ?",
            &[&session_id],
        )? {
            let row = Named { columns: &columns, values };
            let mut chronology = session_payload(&row.text("safe_payload_json")?)?;
            if !chronology.contains_key("dm_provider_id") {
                chronology
                    .insert("dm_provider_id".into(), Json::String(current.fields().provider_id.clone()));
                connection.execute(
                    "UPDATE builder_dm_handoffs SET safe_payload_json = ? WHERE handoff_id = ?",
                    params![dump(&Json::Object(chronology)), row.text("handoff_id")?],
                )?;
            }
        }
    }
    store_session(connection, &updated, "provider_id = ?, model_id = ?, ", &[&provider_id, &model_id])?;
    read_session(connection, session_id)
}

fn update_preferences(
    connection: &Connection,
    session_id: &str,
    effort: Option<&str>,
    once: Option<&str>,
) -> StoreResult<SessionRecord> {
    let current = read_session(connection, session_id)?;
    let updated = with_fields(&current, |fields| {
        fields.reasoning_effort = effort.map(str::to_owned);
        fields.reasoning_effort_once = once.map(str::to_owned);
    })?;
    store_session(
        connection,
        &updated,
        "reasoning_effort = ?, reasoning_effort_once = ?, ",
        &[&effort, &once],
    )?;
    read_session(connection, session_id)
}

pub(crate) fn insert_builder_chat(
    connection: &Connection,
    session_id: &str,
    provider_id: &str,
    model_id: &str,
    display_name: &str,
) -> StoreResult<BuilderChatRecord> {
    if first(connection, "SELECT 1 FROM agent_sessions WHERE session_id = ?", &[&session_id])?.is_some() {
        return Err(authority(
            "IdempotencyConflict",
            "Builder chat identity collides with a campaign session",
        ));
    }
    if let Some((columns, values)) =
        first(connection, "SELECT * FROM standalone_builder_chats WHERE session_id = ?", &[&session_id])?
    {
        let captured = builder_chat_from_row(&Named { columns: &columns, values })?;
        let fields = captured.session().fields();
        if fields.provider_id != provider_id
            || fields.model_id != model_id
            || captured.display_name() != display_name
        {
            return Err(authority("IdempotencyConflict", "Builder chat identity payload does not match"));
        }
        return Ok(captured);
    }
    let ordinal: i64 = connection.query_row(
        "SELECT COALESCE(MAX(created_ordinal), 0) + 1 FROM standalone_builder_chats",
        [],
        |row| row.get(0),
    )?;
    let session = SessionRecord::new(SessionRecordFields {
        session_id: session_id.to_owned(),
        campaign_id: None,
        role: WriterRole::Builder,
        provider_id: provider_id.to_owned(),
        model_id: model_id.to_owned(),
        ..SessionRecordFields::default()
    })?;
    let record = BuilderChatRecord::new(session, display_name, ordinal)?;
    connection.execute(
        "INSERT INTO standalone_builder_chats \
         (session_id, provider_id, model_id, status, display_name, created_ordinal, payload_sha256) \
         VALUES (?, ?, ?, ?, ?, ?, ?)",
        params![
            session_id,
            provider_id,
            model_id,
            record.session().fields().status.as_str(),
            display_name,
            ordinal,
            builder_chat_payload_sha256(&record)
        ],
    )?;
    Ok(record)
}

/// A user rename records the preference that protects it from a later automatic title.
fn rename_builder_chat(
    connection: &Connection,
    session_id: &str,
    display_name: &str,
    automatic: bool,
) -> StoreResult<BuilderChatRecord> {
    let current = read_builder_chat(connection, session_id)?;
    if automatic
        && read_messages(connection, session_id)?.iter().any(|message| {
            message.kind() == SessionMessageKind::Evidence
                && message.content().get("kind").and_then(Json::as_str) == Some("builder_title_preference")
        })
    {
        return Ok(current);
    }
    let updated = BuilderChatRecord::new(current.session().clone(), display_name, current.created_ordinal())?;
    if !automatic {
        let mut content = JsonMap::new();
        content.insert("kind".into(), "builder_title_preference".into());
        content.insert("automatic".into(), false.into());
        let message_id = format!("builder-title-user-{}", &sha256_hex(session_id.as_bytes())[..24]);
        append_message(connection, session_id, &message_id, SessionMessageKind::Evidence, &content, None)?;
    }
    connection.execute(
        "UPDATE standalone_builder_chats SET display_name = ?, payload_sha256 = ? WHERE session_id = ?",
        params![display_name, builder_chat_payload_sha256(&updated), session_id],
    )?;
    Ok(updated)
}

pub(crate) fn insert_session(connection: &Connection, record: &SessionRecord) -> StoreResult<SessionRecord> {
    let fields = record.fields();
    let Some(campaign_id) = fields.campaign_id.as_deref() else {
        return Err(value_error("Standalone Builder chats use insert_builder_chat"));
    };
    if table_exists(connection, "standalone_builder_chats")?
        && first(
            connection,
            "SELECT 1 FROM standalone_builder_chats WHERE session_id = ?",
            &[&fields.session_id],
        )?
        .is_some()
    {
        return Err(authority("IdempotencyConflict", "Agent session identity collides with a Builder chat"));
    }
    let Some((columns, values)) =
        first(connection, "SELECT lifecycle, writer FROM campaigns WHERE campaign_id = ?", &[&campaign_id])?
    else {
        return Err(rejected("Campaign is unavailable", "campaign_unavailable"));
    };
    let campaign = Named { columns: &columns, values };
    if campaign.text("lifecycle")? != LifecycleState::Active.as_str() {
        return Err(rejected(
            "Campaign lifecycle does not admit an active agent session",
            "command_rejected",
        ));
    }
    if campaign.text("writer")? != fields.role.as_str() {
        return Err(rejected("Agent session role is not the campaign writer", "wrong_writer"));
    }
    if let Some(parent_id) = fields.parent_session_id.as_deref() {
        let parent = read_session(connection, parent_id)?;
        if parent.campaign_id() != Some(campaign_id)
            || parent.role() != WriterRole::Builder
            || fields.role != WriterRole::Builder
        {
            return Err(rejected("Builder child session parent is incompatible", "command_rejected"));
        }
    }
    if let Some((columns, values)) =
        first(connection, "SELECT * FROM agent_sessions WHERE session_id = ?", &[&fields.session_id])?
    {
        let captured = session_from_row(&Named { columns: &columns, values })?;
        if &captured != record {
            return Err(authority("IdempotencyConflict", "Agent session identity payload does not match"));
        }
        return Ok(captured);
    }
    let scope = Json::Array(fields.scope.iter().cloned().map(Json::String).collect());
    connection.execute(
        "INSERT INTO agent_sessions \
         (session_id, campaign_id, role, provider_id, model_id, status, \
         parent_session_id, selected_skill, scope_json, payload_sha256) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            fields.session_id,
            campaign_id,
            fields.role.as_str(),
            fields.provider_id,
            fields.model_id,
            fields.status.as_str(),
            fields.parent_session_id,
            fields.selected_skill,
            dump(&scope),
            agent_session_payload_sha256(record)
        ],
    )?;
    if fields.reasoning_effort.is_some() || fields.reasoning_effort_once.is_some() {
        connection.execute(
            "UPDATE agent_sessions SET reasoning_effort = ?, reasoning_effort_once = ? WHERE session_id = ?",
            params![fields.reasoning_effort, fields.reasoning_effort_once, fields.session_id],
        )?;
    }
    Ok(record.clone())
}

fn is_link_or_reparse(path: &Path) -> std::io::Result<bool> {
    let metadata = std::fs::symlink_metadata(path)?;
    let link = metadata.file_type().is_symlink();
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        Ok(link || metadata.file_attributes() & 0x400 != 0)
    }
    #[cfg(not(windows))]
    {
        Ok(link)
    }
}

/// Whether an identity holding no separator or colon is a reserved Windows name: the part before
/// the first `.`, right-stripped of spaces
/// and upper-cased, is one of Windows' reserved device names.
fn is_reserved_windows_name(session_id: &str) -> bool {
    const RESERVED: [&str; 30] = [
        "AUX",
        "COM1",
        "COM2",
        "COM3",
        "COM4",
        "COM5",
        "COM6",
        "COM7",
        "COM8",
        "COM9",
        "COM\u{b2}",
        "COM\u{b3}",
        "COM\u{b9}",
        "CON",
        "CONIN$",
        "CONOUT$",
        "LPT1",
        "LPT2",
        "LPT3",
        "LPT4",
        "LPT5",
        "LPT6",
        "LPT7",
        "LPT8",
        "LPT9",
        "LPT\u{b2}",
        "LPT\u{b3}",
        "LPT\u{b9}",
        "NUL",
        "PRN",
    ];
    if session_id.is_empty() || session_id == "." {
        return false;
    }
    let name = session_id.split('.').next().unwrap_or_default().trim_end_matches(' ');
    RESERVED.contains(&text::upper(name).as_str())
}

fn builder_workspace_path(storage_root: &Path, session_id: &str) -> StoreResult<PathBuf> {
    if session_id.is_empty()
        || session_id.ends_with(['.', ' '])
        || (!session_id.contains(['/', '\\', ':']) && is_reserved_windows_name(session_id))
        || session_id.contains(['/', '\\', ':'])
    {
        return Err(rejected("Builder workspace identity is not a directory name", "command_rejected"));
    }
    let root = crate::authority_store::resolve(storage_root);
    let target = root.join("builder-chats").join(session_id);
    if !crate::authority_store::resolve(&target).starts_with(&root) {
        return Err(rejected("Builder workspace path leaves application storage", "command_rejected"));
    }
    let mut ancestor = target.clone();
    while ancestor != root {
        if std::fs::symlink_metadata(&ancestor).is_ok() && is_link_or_reparse(&ancestor)? {
            return Err(rejected(
                "Builder workspace deletion cannot follow linked directories",
                "command_rejected",
            ));
        }
        match ancestor.parent() {
            Some(parent) => ancestor = parent.to_path_buf(),
            None => break,
        }
    }
    Ok(target)
}

fn remove_builder_workspace(storage_root: &Path, session_id: &str) -> StoreResult<()> {
    let target = builder_workspace_path(storage_root, session_id)?;
    if std::fs::symlink_metadata(&target).is_err() {
        return Ok(());
    }
    let mut pending = vec![target.clone()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory)? {
            let path = entry?.path();
            if is_link_or_reparse(&path)? {
                return Err(rejected(
                    "Builder workspace deletion cannot follow linked files",
                    "command_rejected",
                ));
            }
            if std::fs::symlink_metadata(&path)?.is_dir() {
                pending.push(path);
            }
        }
    }
    std::fs::remove_dir_all(&target).map_err(|_| {
        rejected(
            "Some files could not be removed. The chat is still saved; retry deletion.",
            "builder_workspace_cleanup_incomplete",
        )
    })
}

impl AuthorityStore {
    pub fn create_agent_session(&self, record: &SessionRecord) -> StoreResult<SessionRecord> {
        self.ensure_session_schema()?;
        self.in_immediate(|connection| {
            let fields = record.fields();
            if fields.reasoning_effort.is_some() || fields.reasoning_effort_once.is_some() {
                self.ensure_campaign_schema(connection)?;
            }
            insert_session(connection, record)
        })
    }

    pub fn create_builder_chat(
        &self,
        session_id: &str,
        provider_id: &str,
        model_id: &str,
        display_name: &str,
    ) -> StoreResult<BuilderChatRecord> {
        self.in_immediate(|connection| {
            self.ensure_campaign_schema(connection)?;
            insert_builder_chat(connection, session_id, provider_id, model_id, display_name)
        })
    }

    pub fn builder_chat_index(&self) -> StoreResult<Vec<BuilderChatRecord>> {
        self.in_immediate(|connection| {
            self.ensure_campaign_schema(connection)?;
            read_builder_chats(connection)
        })
    }

    /// The newest standalone Builder chat a structured No Ruleset Interview launched for its Plan:
    /// the chat whose `builder_launch_context` says `no_ruleset_plan` and names this campaign and
    /// parent Interview, found from that evidence alone, without reading any chat.
    pub fn latest_no_ruleset_plan_chat(
        &self,
        campaign_id: &str,
        parent_session_id: &str,
    ) -> StoreResult<Option<String>> {
        self.in_immediate(|connection| {
            self.ensure_campaign_schema(connection)?;
            let mut statement = connection.prepare(
                "SELECT chat.session_id FROM standalone_builder_chats AS chat \
                 WHERE EXISTS (SELECT 1 FROM standalone_builder_chat_messages AS message \
                 WHERE message.session_id = chat.session_id AND message.kind = 'evidence' \
                 AND json_extract(message.content_json, '$.kind') = 'builder_launch_context' \
                 AND json_extract(message.content_json, '$.no_ruleset_plan') = 1 \
                 AND json_extract(message.content_json, '$.launch_request.campaign_id') = ?1 \
                 AND json_extract(message.content_json, '$.launch_request.parent_session_id') = ?2) \
                 ORDER BY chat.created_ordinal DESC LIMIT 1",
            )?;
            let mut rows = statement.query([campaign_id, parent_session_id])?;
            match rows.next()? {
                Some(row) => Ok(Some(row.get::<_, String>(0)?)),
                None => Ok(None),
            }
        })
    }

    pub fn rename_builder_chat(
        &self,
        session_id: &str,
        display_name: &str,
        automatic: bool,
    ) -> StoreResult<BuilderChatRecord> {
        self.in_immediate(|connection| {
            self.ensure_campaign_schema(connection)?;
            rename_builder_chat(connection, session_id, display_name, automatic)
        })
    }

    /// The chat and its workspace go together, or neither does.
    pub fn delete_builder_chat(&self, session_id: &str) -> StoreResult<BuilderChatRecord> {
        let storage_root = self.database_path().parent().map(Path::to_path_buf).unwrap_or_default();
        self.in_immediate(|connection| {
            self.ensure_campaign_schema(connection)?;
            let current = read_builder_chat(connection, session_id)?;
            if connection
                .execute("DELETE FROM standalone_builder_chats WHERE session_id = ?", [session_id])?
                != 1
            {
                return Err(rejected("Standalone Builder chat is unavailable", "command_rejected"));
            }
            remove_builder_workspace(&storage_root, session_id)?;
            Ok(current)
        })
    }

    pub fn update_agent_session_reasoning(
        &self,
        session_id: &str,
        effort: Option<&str>,
        once: Option<&str>,
    ) -> StoreResult<SessionRecord> {
        self.in_immediate(|connection| {
            self.ensure_campaign_schema(connection)?;
            update_preferences(connection, session_id, effort, once)
        })
    }

    pub fn update_agent_session_model(
        &self,
        session_id: &str,
        provider_id: &str,
        model_id: &str,
    ) -> StoreResult<SessionRecord> {
        self.ensure_session_schema()?;
        self.in_immediate(|connection| update_session_model(connection, session_id, provider_id, model_id))
    }

    /// Reactivate the exact stopped top-level writer session; a DM session gets an open TURN, and
    /// retryable interruptions with no committed action move to it. One that follows a committed
    /// action on a completed TURN is settled.
    pub fn resume_agent_session(&self, session_id: &str) -> StoreResult<SessionRecord> {
        self.ensure_session_schema()?;
        self.in_immediate(|connection| {
            let current = read_session(connection, session_id)?;
            let fields = current.fields();
            let Some(campaign_id) = fields.campaign_id.clone() else {
                if fields.parent_session_id.is_some() {
                    return Err(rejected("Standalone Builder chat cannot be a child session", "command_rejected"));
                }
                return restore_stopped_session(connection, session_id);
            };
            let campaign = first(connection, "SELECT lifecycle, writer, revision FROM campaigns WHERE campaign_id = ?", &[&campaign_id])?;
            let owns = match &campaign {
                Some((columns, values)) => {
                    let row = Named { columns, values: values.clone() };
                    fields.parent_session_id.is_none()
                        && row.text("lifecycle")? == LifecycleState::Active.as_str()
                        && row.text("writer")? == fields.role.as_str()
                }
                None => false,
            };
            if !owns {
                return Err(rejected("Stopped session no longer owns active campaign authority", "command_rejected"));
            }
            let result = restore_stopped_session(connection, session_id)?;
            if fields.role == WriterRole::Dm {
                // A campaign stopped by an older owner can keep a stopped attempt after a committed
                // action on its completed TURN, and nothing could carry it on: settle it as Stop
                // Session does.
                crate::stopped_attempts::settle_stopped_interruptions(
                    connection,
                    &campaign_id,
                    "status != 'open'",
                    &[],
                )?;
                let open = first(connection, "SELECT turn_id FROM turns WHERE campaign_id = ? AND status = 'open'", &[&campaign_id])?;
                let active_turn_id = match open {
                    Some((columns, values)) => Named { columns: &columns, values }.text("turn_id")?,
                    None => {
                        let (columns, values) = campaign.expect("checked above");
                        let revision = Named { columns: &columns, values }.int("revision")?;
                        let mut token = [0_u8; 16];
                        getrandom::getrandom(&mut token).map_err(|error| StoreError::Other(error.to_string()))?;
                        let turn_id = format!("turn-dm-{}", hex::encode(token));
                        connection.execute(
                            "INSERT INTO turns(campaign_id, turn_id, status, created_revision) VALUES (?, ?, 'open', ?)",
                            params![campaign_id, turn_id, revision],
                        )?;
                        turn_id
                    }
                };
                connection.execute(
                    "UPDATE narration_interruptions SET turn_id = ? \
                     WHERE campaign_id = ? AND status = 'retryable' AND last_action_id IS NULL AND turn_id != ?",
                    params![active_turn_id, campaign_id, active_turn_id],
                )?;
            }
            Ok(result)
        })
    }

    /// The session and every saved message.
    pub fn session_context(&self, session_id: &str) -> StoreResult<SessionContext> {
        self.ensure_session_schema()?;
        let connection = self.connect()?;
        connection.execute_batch("BEGIN")?;
        let result = (|| {
            Ok(SessionContext {
                session: read_session(&connection, session_id)?,
                messages: read_messages(&connection, session_id)?,
            })
        })();
        let _ = connection.execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" });
        result
    }

    /// The session as it is now and the messages saved after `sequence`, in one transaction, without
    /// the copies of what each request sent ([`REQUEST_COPY_IDS`]). Messages are only ever added, so
    /// a chat read up to `sequence` and these are the whole chat.
    pub fn session_messages_after(
        &self,
        session_id: &str,
        sequence: i64,
    ) -> StoreResult<(SessionRecord, Vec<SessionMessage>)> {
        self.ensure_session_schema()?;
        let connection = self.connect()?;
        connection.execute_batch("BEGIN")?;
        let result = (|| {
            let session = read_session(&connection, session_id)?;
            let (columns, rows) = named_rows(
                &connection,
                &format!(
                    "SELECT * FROM {} WHERE session_id = ? AND sequence > ? \
                     AND message_id NOT GLOB '{}*' AND message_id NOT GLOB '{}*' ORDER BY sequence",
                    message_table(&session),
                    REQUEST_COPY_IDS[0],
                    REQUEST_COPY_IDS[1]
                ),
                &[&session_id, &sequence],
            )?;
            #[cfg(feature = "read-meter")]
            if sequence < 1 {
                crate::read_meter::whole_chat(session_id, rows.len());
            }
            let messages = rows
                .into_iter()
                .map(|values| message_from_row(&Named { columns: &columns, values }))
                .collect::<StoreResult<_>>()?;
            Ok((session, messages))
        })();
        let _ = connection.execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" });
        result
    }

    /// Whether the session has saved a message under every one of these ids.
    pub fn session_has_messages(&self, session_id: &str, message_ids: &[&str]) -> StoreResult<bool> {
        self.ensure_session_schema()?;
        let connection = self.connect()?;
        let table = message_table(&read_session(&connection, session_id)?);
        let (_, missing) = named_rows(
            &connection,
            &format!(
                "SELECT 1 FROM json_each(?) AS wanted WHERE NOT EXISTS (SELECT 1 FROM {table} \
                 WHERE session_id = ? AND message_id = wanted.value) LIMIT 1"
            ),
            &[&crate::player_reads::json_list(message_ids), &session_id],
        )?;
        Ok(missing.is_empty())
    }

    /// The session without its messages: [`AuthorityStore::session_context`]'s `session`, refused
    /// as that read refuses a missing session.
    pub fn session_record(&self, session_id: &str) -> StoreResult<SessionRecord> {
        self.ensure_session_schema()?;
        let connection = self.connect()?;
        read_session(&connection, session_id)
    }

    /// The session and its latest evidence message whose content `kind` is `content_kind`, in one
    /// transaction: the message a backwards scan of [`AuthorityStore::session_context`]'s messages
    /// finds first, read without decoding the others.
    pub fn latest_session_evidence(
        &self,
        session_id: &str,
        content_kind: &str,
    ) -> StoreResult<(SessionRecord, Option<SessionMessage>)> {
        self.ensure_session_schema()?;
        let connection = self.connect()?;
        connection.execute_batch("BEGIN")?;
        let result = (|| {
            let session = read_session(&connection, session_id)?;
            let table = message_table(&session);
            let mut newest = evidence_of_kinds(&connection, table, session_id, &[content_kind], true)?;
            Ok((session, newest.pop()))
        })();
        let _ = connection.execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" });
        result
    }

    /// The session and the latest saved version of this queue, in one transaction. A version is
    /// saved as message `sequence-<sequence id>-<version>`, and message ids are indexed, so a queue
    /// nobody has saved yet is not looked for in every message.
    pub fn saved_queue(
        &self,
        session_id: &str,
        sequence_id: &str,
    ) -> StoreResult<(SessionRecord, Option<SessionMessage>)> {
        // '.' follows '-'. `+sequence` keeps SQLite on the index of message ids.
        let (first, after) = (format!("sequence-{sequence_id}-"), format!("sequence-{sequence_id}."));
        self.session_and_message(
            session_id,
            "message_id >= ? AND message_id < ? AND kind = 'evidence' \
             AND json_extract(content_json, '$.kind') = 'action_sequence' \
             AND json_type(content_json, '$.sequence_id') = 'text' \
             AND json_extract(content_json, '$.sequence_id') = ? ORDER BY +sequence DESC LIMIT 1",
            &[&first, &after, &sequence_id],
        )
    }

    /// The session and the first of its messages that `wanted` (what follows `session_id = ? AND`)
    /// finds, in one transaction.
    fn session_and_message(
        &self,
        session_id: &str,
        wanted: &str,
        values: &[&dyn rusqlite::ToSql],
    ) -> StoreResult<(SessionRecord, Option<SessionMessage>)> {
        self.ensure_session_schema()?;
        let connection = self.connect()?;
        connection.execute_batch("BEGIN")?;
        let result = (|| {
            let session = read_session(&connection, session_id)?;
            let table = message_table(&session);
            let mut bound: Vec<&dyn rusqlite::ToSql> = vec![&session_id];
            bound.extend(values);
            let (columns, rows) = named_rows(
                &connection,
                &format!("SELECT * FROM {table} WHERE session_id = ? AND {wanted}"),
                &bound,
            )?;
            let message = rows
                .into_iter()
                .next()
                .map(|values| message_from_row(&Named { columns: &columns, values }))
                .transpose()?;
            Ok((session, message))
        })();
        let _ = connection.execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" });
        result
    }

    /// The input this narration attempt answers, by message id: the session's latest player message,
    /// campaign start or player action response that names the attempt.
    pub fn narration_basis(&self, session_id: &str, attempt_id: &str) -> StoreResult<Option<String>> {
        self.ensure_session_schema()?;
        let connection = self.connect()?;
        let table = message_table(&read_session(&connection, session_id)?);
        let (_, rows) = named_rows(
            &connection,
            &format!(
                "SELECT message_id FROM {table} WHERE session_id = ? \
                 AND (kind = 'user' OR (kind = 'evidence' AND json_extract(content_json, '$.kind') \
                 IN ('campaign_start', 'player_action_response'))) \
                 AND json_type(content_json, '$.attempt_id') = 'text' \
                 AND json_extract(content_json, '$.attempt_id') = ? ORDER BY sequence DESC LIMIT 1"
            ),
            &[&session_id, &attempt_id],
        )?;
        rows.first().map(|row| stored_text(&row[0])).transpose()
    }

    /// The sequence of the session's last saved message, 0 before its first.
    pub fn last_message_sequence(&self, session_id: &str) -> StoreResult<i64> {
        self.ensure_session_schema()?;
        let connection = self.connect()?;
        let table = message_table(&read_session(&connection, session_id)?);
        let query = format!("SELECT MAX(sequence) FROM {table} WHERE session_id = ?");
        Ok(optional_int(&connection, &query, &[&session_id])?.unwrap_or(0))
    }

    /// The session's evidence messages whose content `kind` is one of `content_kinds`, in sequence
    /// order: those of [`AuthorityStore::session_context`]'s messages, read without decoding the
    /// others.
    pub fn session_evidence_of_kinds(
        &self,
        session_id: &str,
        content_kinds: &[&str],
    ) -> StoreResult<Vec<SessionMessage>> {
        self.ensure_session_schema()?;
        let connection = self.connect()?;
        connection.execute_batch("BEGIN")?;
        let result = (|| -> StoreResult<Vec<SessionMessage>> {
            let session = read_session(&connection, session_id)?;
            let found =
                evidence_of_kinds(&connection, message_table(&session), session_id, content_kinds, false)?;
            #[cfg(feature = "read-meter")]
            crate::read_meter::saved_evidence(session_id, content_kinds, found.len());
            Ok(found)
        })();
        let _ = connection.execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" });
        result
    }

    pub fn update_agent_session_status(
        &self,
        session_id: &str,
        status: SessionStatus,
    ) -> StoreResult<SessionRecord> {
        self.ensure_session_schema()?;
        self.in_immediate(|connection| update_session_status(connection, session_id, status))
    }

    pub fn append_agent_message(
        &self,
        session_id: &str,
        message_id: &str,
        kind: SessionMessageKind,
        content: &JsonMap,
        canonical_sequence: Option<i64>,
    ) -> StoreResult<SessionMessage> {
        self.ensure_session_schema()?;
        self.in_immediate(|connection| {
            append_message(connection, session_id, message_id, kind, content, canonical_sequence)
        })
    }
}

// ---- Sessions part 2: display pages, activity bases, plans, review and child sessions ----

/// How the ids begin of the copies of what each request sent, most of a long chat's bytes. Only a
/// request that starts its journal reads them ([`AuthorityStore::session_evidence_of_kinds`]).
const REQUEST_COPY_IDS: [&str; 2] = ["claude-native-", "wire-journal-"];

/// How the ids begin of the records every request, call and event leaves in a chat, sorted. They are
/// most of a long chat, and nothing else is saved under such an id.
const EVERY_REQUEST_IDS: [&str; 8] = [
    CANONICAL_REFERENCE_ID,
    "claude-native-",
    "context-",
    "gm-system-contract-",
    "inference-",
    "local-window-",
    MECHANICS_ACTIVITY_ID,
    "wire-journal-",
];

/// What the player pressed or queued, and the replies to it: never saved under one of those ids.
const PRESSES_AND_REPLIES: [ContentKind; 4] = [
    ContentKind::ActionSequence,
    ContentKind::GmTurnActivity,
    ContentKind::PlayerActionResponse,
    ContentKind::PlayerActionResponseRetry,
];

/// The chat's evidence of these content kinds, in sequence order, or only the newest of it. Presses
/// and the replies to them are looked for between the ids of [`EVERY_REQUEST_IDS`], which are
/// indexed, so the records of every request are not read for them.
pub(crate) fn evidence_of_kinds(
    connection: &Connection,
    table: &str,
    session_id: &str,
    kinds: &[&str],
    newest: bool,
) -> StoreResult<Vec<SessionMessage>> {
    let wanted = "kind = 'evidence' AND json_type(content_json, '$.kind') = 'text' \
                  AND json_extract(content_json, '$.kind') IN (SELECT value FROM json_each(?2))";
    let names = json_list(kinds);
    if !kinds.iter().all(|kind| PRESSES_AND_REPLIES.iter().any(|known| known.as_str() == *kind)) {
        let last = if newest { " DESC LIMIT 1" } else { "" };
        let query =
            format!("SELECT * FROM {table} WHERE session_id = ?1 AND {wanted} ORDER BY sequence{last}");
        return messages_of(connection, &query, &[&session_id, &names]);
    }
    let mut sequences: Vec<i64> = Vec::new();
    let mut from = String::new();
    for upto in EVERY_REQUEST_IDS.iter().copied().chain(["\u{10FFFF}"]) {
        let (_, rows) = named_rows(
            connection,
            &format!(
                "SELECT sequence FROM {table} WHERE session_id = ? AND message_id >= ? AND message_id < ? \
                 AND kind = 'evidence'"
            ),
            &[&session_id, &from, &upto],
        )?;
        for row in &rows {
            sequences.push(stored_int(&row[0])?);
        }
        from = after_prefix(upto);
    }
    sequences.sort_unstable();
    // CROSS JOIN: each of the messages is looked up by its place.
    let query = format!(
        "SELECT message.* FROM json_each(?3) AS place CROSS JOIN {table} AS message \
         ON message.session_id = ?1 AND message.sequence = place.value WHERE {wanted} \
         ORDER BY message.sequence"
    );
    let read = |places: &[i64]| {
        let places = Json::from(places.to_vec()).to_string();
        messages_of(connection, &query, &[&session_id, &names, &places])
    };
    if !newest {
        return read(&sequences);
    }
    for sequence in sequences.iter().rev() {
        let found = read(&[*sequence])?;
        if !found.is_empty() {
            return Ok(found);
        }
    }
    Ok(Vec::new())
}

fn places(count: usize) -> String {
    vec!["?"; count].join(",")
}

/// The activity first saved for each of these actions. The session's ids of this kind are read from
/// the index of message ids, and then only the messages whose id ends with one of the actions.
fn saved_activity(
    connection: &Connection,
    session_id: &str,
    actions: HashSet<&str>,
) -> StoreResult<HashMap<String, Option<String>>> {
    let (_, ids) = named_rows(
        connection,
        "SELECT message_id FROM agent_session_messages \
         WHERE session_id = ? AND message_id >= ? AND message_id < ?",
        &[&session_id, &MECHANICS_ACTIVITY_ID, &after_prefix(MECHANICS_ACTIVITY_ID)],
    )?;
    let ids: Vec<String> = ids.iter().map(|row| stored_text(&row[0])).collect::<StoreResult<_>>()?;
    let of_an_action = |id: &&String| id.match_indices('-').any(|(at, _)| actions.contains(&id[at + 1..]));
    let ids: Vec<&String> = ids.iter().filter(of_an_action).collect();
    let mut found = HashMap::new();
    if ids.is_empty() {
        return Ok(found);
    }
    let mut values: Vec<&dyn rusqlite::ToSql> = vec![&session_id];
    values.extend(ids.iter().map(|id| *id as &dyn rusqlite::ToSql));
    // `+sequence` keeps SQLite on the index of message ids.
    let (columns, rows) = named_rows(
        connection,
        &format!(
            "SELECT json_extract(content_json, '$.action_id') AS action_id, \
             json_extract(content_json, '$.activity') AS activity FROM agent_session_messages \
             WHERE session_id = ? AND message_id IN ({}) AND kind = 'evidence' \
             AND json_extract(content_json, '$.kind') = 'mechanics_activity' ORDER BY +sequence",
            places(ids.len())
        ),
        &values,
    )?;
    for values in rows {
        let row = Named { columns: &columns, values };
        let Value::Text(action_id) = row.get("action_id")? else { continue };
        let activity = match row.get("activity")? {
            Value::Null => None,
            _ => Some(row.text("activity")?),
        };
        found.entry(action_id.clone()).or_insert(activity);
    }
    Ok(found)
}

/// Attach the saved execution link to each `tool_result` row, even when its evidence is on an older
/// page.
fn with_mechanics_activity(
    connection: &Connection,
    session: &SessionRecord,
    messages: Vec<SessionMessage>,
) -> StoreResult<Vec<SessionMessage>> {
    let sequences: Vec<i64> = messages
        .iter()
        .filter(|message| {
            message.kind() == SessionMessageKind::CanonicalReference
                && message.content().get("event_type") == Some(&Json::from("tool_result"))
        })
        .filter_map(SessionMessage::canonical_sequence)
        .collect();
    let Some(campaign_id) = session.campaign_id() else { return Ok(messages) };
    if sequences.is_empty() {
        return Ok(messages);
    }
    let session_id = &session.fields().session_id;
    let mut values: Vec<&dyn rusqlite::ToSql> = vec![&campaign_id];
    values.extend(sequences.iter().map(|sequence| sequence as &dyn rusqlite::ToSql));
    let mut results: Vec<(i64, String)> = Vec::new();
    let (columns, rows) = named_rows(
        connection,
        &format!(
            "SELECT sequence, action_id FROM canonical_events WHERE campaign_id = ? \
             AND sequence IN ({}) AND event_type = 'tool_result' AND action_id IS NOT NULL",
            places(sequences.len())
        ),
        &values,
    )?;
    for values in rows {
        let row = Named { columns: &columns, values };
        results.push((row.int("sequence")?, row.text("action_id")?));
    }
    let saved = saved_activity(connection, session_id, results.iter().map(|(_, id)| id.as_str()).collect())?;
    let mut activity: Vec<(i64, JsonMap)> = Vec::new();
    for (sequence, action_id) in &results {
        if let Some(Some(saved)) = saved.get(action_id) {
            activity.push((*sequence, session_payload(saved)?));
        }
    }
    messages
        .into_iter()
        .map(|message| {
            let found = message
                .canonical_sequence()
                .and_then(|sequence| activity.iter().rev().find(|(key, _)| *key == sequence));
            let Some((_, saved)) = found else { return Ok(message) };
            let mut content = message.content().clone();
            content.insert("activity".into(), Json::Object(saved.clone()));
            Ok(SessionMessage::new(
                message.session_id().to_owned(),
                message.sequence(),
                message.message_id().to_owned(),
                message.kind(),
                &Json::Object(owned_payload(&Json::Object(content))?),
                message.canonical_sequence(),
            )?)
        })
        .collect()
}

fn messages_of(
    connection: &Connection,
    query: &str,
    values: &[&dyn rusqlite::ToSql],
) -> StoreResult<Vec<SessionMessage>> {
    let (columns, rows) = named_rows(connection, query, values)?;
    rows.into_iter().map(|values| message_from_row(&Named { columns: &columns, values })).collect()
}

fn optional_int(
    connection: &Connection,
    query: &str,
    values: &[&dyn rusqlite::ToSql],
) -> StoreResult<Option<i64>> {
    let value: Value = connection.query_row(query, values, |row| row.get(0))?;
    Ok(value_int(&value))
}

/// Only the selected accepted input and its terminal outcome.
fn read_activity_basis(
    connection: &Connection,
    session_id: &str,
    attempt_id: Option<&str>,
) -> StoreResult<SessionActivityBasis> {
    let session = read_session(connection, session_id)?;
    let table = message_table(&session);
    let builder = session.role() == WriterRole::Builder;
    // A compaction request is always evidence; the kind column spares the JSON of every other
    // message. A Game Master's chat grows as long as the campaign, so there it is found by its id.
    let requested =
        "kind = 'evidence' AND json_extract(content_json, '$.kind') = 'context_compaction_requested'";
    let compaction = if builder {
        format!("({requested})")
    } else {
        format!(
            "(message_id >= '{COMPACTION_REQUEST_ID}' AND message_id < '{}' AND {requested})",
            after_prefix(COMPACTION_REQUEST_ID)
        )
    };
    let has_compaction = first(
        connection,
        &format!("SELECT 1 FROM {table} WHERE session_id = ? AND {compaction} LIMIT 1"),
        &[&session_id],
    )?
    .is_some();
    let inputs = if builder {
        format!("({compaction} OR kind = 'user' OR json_extract(content_json, '$.kind') = 'builder_start')")
    } else {
        compaction
    };
    // `+sequence` keeps SQLite on the index of message ids.
    let newest = if builder { "sequence" } else { "+sequence" };
    let matching =
        if attempt_id.is_some() { " AND json_extract(content_json, '$.attempt_id') = ?" } else { "" };
    let query = format!(
        "SELECT * FROM {table} WHERE session_id = ? AND {inputs} \
         AND json_type(content_json, '$.attempt_id') = 'text'{matching} ORDER BY {newest} DESC LIMIT 1"
    );
    // Outside the Builder only a compaction request is an input: with none saved, none matches.
    let accepted = match attempt_id {
        _ if !builder && !has_compaction => Vec::new(),
        None => messages_of(connection, &query, &[&session_id])?,
        Some(attempt) => messages_of(connection, &query, &[&session_id, &attempt])?,
    }
    .into_iter()
    .next();
    let selected = match (attempt_id, &accepted) {
        (Some(attempt), _) => Some(attempt.to_owned()),
        (None, Some(message)) => {
            Some(json_string(field(&Json::Object(message.content().clone()), "attempt_id")?)?)
        }
        (None, None) => None,
    };
    let outcome =
        if builder { String::new() } else { format!(" AND message_id = '{COMPACTION_TERMINAL_ID}' || ?2") };
    let terminal = match &selected {
        None => None,
        Some(attempt) => messages_of(
            connection,
            &format!(
                "SELECT * FROM {table} WHERE session_id = ?1{outcome} AND kind = 'evidence' \
                 AND json_extract(content_json, '$.kind') IN \
                 ('builder_attempt_terminal', 'context_compaction_terminal') \
                 AND json_extract(content_json, '$.attempt_id') = ?2 ORDER BY sequence DESC LIMIT 1"
            ),
            &[&session_id, attempt],
        )?
        .into_iter()
        .next(),
    };
    Ok(SessionActivityBasis { session, accepted, terminal, has_compaction })
}

/// The newest rows before a stable cursor, without decoding the rest of history.
fn read_history_page(
    connection: &Connection,
    session_id: &str,
    before_sequence: Option<i64>,
    limit: i64,
) -> StoreResult<SessionHistoryPage> {
    if !(1..=200).contains(&limit) {
        return Err(value_error("History page limit must be an integer from 1 to 200"));
    }
    if before_sequence.is_some_and(|cursor| cursor <= 0) {
        return Err(value_error("History cursor must be a positive integer"));
    }
    let session = read_session(connection, session_id)?;
    let table = message_table(&session);
    let fetch = limit + 1;
    let rows = match before_sequence {
        None => messages_of(
            connection,
            &format!("SELECT * FROM {table} WHERE session_id = ? ORDER BY sequence DESC LIMIT ?"),
            &[&session_id, &fetch],
        )?,
        Some(cursor) => messages_of(
            connection,
            &format!(
                "SELECT * FROM {table} WHERE session_id = ? AND sequence < ? ORDER BY sequence DESC LIMIT ?"
            ),
            &[&session_id, &cursor, &fetch],
        )?,
    };
    let more = i64::try_from(rows.len()).unwrap_or(i64::MAX) > limit;
    let mut page: Vec<SessionMessage> =
        rows.into_iter().take(usize::try_from(limit).unwrap_or(usize::MAX)).collect();
    page.reverse();
    let messages = with_mechanics_activity(connection, &session, page)?;
    let latest = optional_int(
        connection,
        &format!("SELECT MAX(sequence) FROM {table} WHERE session_id = ?"),
        &[&session_id],
    )?;
    let latest_user = optional_int(
        connection,
        &format!("SELECT MAX(sequence) FROM {table} WHERE session_id = ? AND kind = ?"),
        &[&session_id, &SessionMessageKind::User.as_str()],
    )?;
    // A display cursor must not truncate the current form: decode only its tool evidence.
    let builder_question_messages = if session.role() == WriterRole::Builder {
        messages_of(
            connection,
            &format!(
                "SELECT * FROM {table} WHERE session_id = ? AND sequence > ? \
                 AND kind = 'evidence' \
                 AND json_extract(content_json, '$.kind') = 'builder_tool_result' \
                 AND json_extract(content_json, '$.tool_name') = 'ask_question' ORDER BY sequence"
            ),
            &[&session_id, &latest_user.unwrap_or(0)],
        )?
    } else {
        Vec::new()
    };
    // What a Builder chat was opened for; only Builder chats save it.
    let launch_messages = if session.role() == WriterRole::Builder {
        messages_of(
            connection,
            &format!(
                "SELECT * FROM {table} WHERE session_id = ? AND kind = 'evidence' \
                 AND json_extract(content_json, '$.kind') IN \
                 ('creation_subflow_link', 'builder_launch_context') ORDER BY sequence DESC LIMIT 2"
            ),
            &[&session_id],
        )?
    } else {
        Vec::new()
    };
    // The campaign's newest event the chat holds, found by its id there. A chat with no campaign
    // holds none.
    let latest_canonical = match session.campaign_id() {
        Some(campaign_id) => optional_int(
            connection,
            &format!(
                "SELECT (SELECT event.sequence FROM canonical_events AS event WHERE event.campaign_id = ? \
                 AND EXISTS (SELECT 1 FROM {table} AS message WHERE message.session_id = ? \
                 AND message.message_id = '{CANONICAL_REFERENCE_ID}' || event.sequence) \
                 ORDER BY event.sequence DESC LIMIT 1)"
            ),
            &[&campaign_id, &session_id],
        )?,
        None => None,
    };
    let story = match session.campaign_id() {
        Some(campaign_id) if session.role() == WriterRole::Dm => Some(campaign_id.to_owned()),
        _ => None,
    };
    let (act_markers, campaign_ending, campaign_endings) = match &story {
        Some(campaign_id) => (
            crate::continuity::read_act_markers(connection, session_id, campaign_id)?,
            crate::continuity::read_campaign_ending(connection, session_id, campaign_id)?,
            crate::continuity::read_campaign_endings(connection, session_id, campaign_id)?,
        ),
        None => (Vec::new(), None, Vec::new()),
    };
    Ok(SessionHistoryPage {
        next_before_sequence: if more { messages.first().map(SessionMessage::sequence) } else { None },
        session,
        messages,
        latest_sequence: latest,
        latest_user_sequence: latest_user,
        launch_messages,
        latest_canonical_sequence: latest_canonical,
        act_markers,
        campaign_ending,
        campaign_endings,
        builder_question_messages,
    })
}

pub(crate) fn read_handoff(
    connection: &Connection,
    handoff_id: &str,
) -> StoreResult<Option<BuilderDMHandoff>> {
    match first(connection, "SELECT * FROM builder_dm_handoffs WHERE handoff_id = ?", &[&handoff_id])? {
        Some((columns, values)) => {
            crate::campaigns::handoff_from_row(&Named { columns: &columns, values }).map(Some)
        }
        None => Ok(None),
    }
}

fn require_human_review(
    connection: &Connection,
    session_id: &str,
    review_id: &str,
    content: &JsonMap,
) -> StoreResult<SessionRecord> {
    let current = read_session(connection, session_id)?;
    if current.role() != WriterRole::Builder {
        return Err(rejected("Only Builder sessions can require construction review", "command_rejected"));
    }
    if !matches!(current.fields().status, SessionStatus::Active | SessionStatus::ReviewRequired) {
        return Err(rejected("Builder session is not review-admissible", "command_rejected"));
    }
    append_message(connection, session_id, review_id, SessionMessageKind::HumanReview, content, None)?;
    update_session_status(connection, session_id, SessionStatus::ReviewRequired)
}

/// A child session, at most three per parent.
fn insert_child_session(connection: &Connection, record: &SessionRecord) -> StoreResult<SessionRecord> {
    const MAXIMUM_CHILDREN: i64 = 3;
    let fields = record.fields();
    if let Some((columns, values)) =
        first(connection, "SELECT * FROM agent_sessions WHERE session_id = ?", &[&fields.session_id])?
    {
        let captured = session_from_row(&Named { columns: &columns, values })?;
        if &captured != record {
            return Err(authority("IdempotencyConflict", "Agent session identity payload does not match"));
        }
        return Ok(captured);
    }
    let Some(parent_id) = fields.parent_session_id.as_deref() else {
        return Err(value_error("Child session requires a parent_session_id"));
    };
    let parent = read_session(connection, parent_id)?;
    if parent.fields().parent_session_id.is_some() {
        return Err(rejected("Builder child sessions cannot create nested children", "command_rejected"));
    }
    if parent.role() != WriterRole::Builder || parent.fields().status != SessionStatus::Active {
        return Err(rejected("Builder parent session is not active", "command_rejected"));
    }
    let children = optional_int(
        connection,
        "SELECT COUNT(*) FROM agent_sessions WHERE parent_session_id = ?",
        &[&parent.fields().session_id],
    )?
    .unwrap_or(0);
    if children >= MAXIMUM_CHILDREN {
        return Err(rejected("Builder child sessions are bounded at three", "command_rejected"));
    }
    insert_session(connection, record)
}

fn return_child_evidence(
    connection: &Connection,
    evidence: &ChildEvidence,
) -> StoreResult<(ChildEvidence, SessionRecord)> {
    let child = read_session(connection, &evidence.child_session_id)?;
    if child.fields().parent_session_id.as_deref() != Some(evidence.parent_session_id.as_str()) {
        return Err(rejected("Child evidence parent identity does not match", "command_rejected"));
    }
    if child.role() != WriterRole::Builder {
        return Err(rejected("Only Builder children return construction evidence", "command_rejected"));
    }
    if !matches!(child.fields().status, SessionStatus::Active | SessionStatus::Completed) {
        return Err(rejected("Builder child session cannot return evidence", "command_rejected"));
    }
    append_message(
        connection,
        &evidence.parent_session_id,
        &evidence.evidence_id,
        SessionMessageKind::Evidence,
        &evidence.payload(),
        None,
    )?;
    let completed = update_session_status(connection, &evidence.child_session_id, SessionStatus::Completed)?;
    Ok((evidence.clone(), completed))
}

impl AuthorityStore {
    /// Attempt recovery facts from one consistent saved state.
    pub fn session_activity_basis(
        &self,
        session_id: &str,
        attempt_id: Option<&str>,
    ) -> StoreResult<SessionActivityBasis> {
        self.ensure_session_schema()?;
        let connection = self.connect()?;
        connection.execute_batch("BEGIN")?;
        let result = read_activity_basis(&connection, session_id, attempt_id);
        let _ = connection.execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" });
        result
    }

    /// Page rows and current sequence metadata in one read transaction.
    pub fn session_history_page(
        &self,
        session_id: &str,
        before_sequence: Option<i64>,
        limit: i64,
    ) -> StoreResult<SessionHistoryPage> {
        self.ensure_session_schema()?;
        let connection = self.connect()?;
        connection.execute_batch("BEGIN")?;
        let result = read_history_page(&connection, session_id, before_sequence, limit);
        let _ = connection.execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" });
        result
    }

    /// Whether a reply handed the story back to the player since they last had a say in the session:
    /// wrote, or pressed something. Only the messages since then are looked at.
    pub fn story_went_back(&self, session_id: &str) -> StoreResult<bool> {
        let connection = self.connect_read_only()?;
        let mut messages = connection.prepare(
            "SELECT kind, json_extract(content_json, '$.kind') FROM agent_session_messages \
             WHERE session_id = ? AND kind != 'canonical_reference' ORDER BY sequence DESC",
        )?;
        let mut rows = messages.query([session_id])?;
        while let Some(row) = rows.next()? {
            let (kind, content): (String, Option<String>) = (row.get(0)?, row.get(1)?);
            match content.as_deref() {
                Some("provider_story_goes_back") => return Ok(true),
                Some("campaign_start" | "player_action_response") => return Ok(false),
                _ if kind == "user" => return Ok(false),
                _ => {}
            }
        }
        Ok(false)
    }

    pub fn require_agent_human_review(
        &self,
        session_id: &str,
        review_id: &str,
        content: &JsonMap,
    ) -> StoreResult<SessionRecord> {
        self.ensure_session_schema()?;
        self.in_immediate(|connection| require_human_review(connection, session_id, review_id, content))
    }

    pub fn create_builder_child_session(&self, record: &SessionRecord) -> StoreResult<SessionRecord> {
        self.ensure_session_schema()?;
        self.in_immediate(|connection| insert_child_session(connection, record))
    }

    /// The evidence on the parent, and the completed child.
    pub fn return_builder_child_evidence(
        &self,
        evidence: &ChildEvidence,
    ) -> StoreResult<(ChildEvidence, SessionRecord)> {
        self.ensure_session_schema()?;
        self.in_immediate(|connection| return_child_evidence(connection, evidence))
    }

    pub fn campaign_plan_hit(&self, plan_id: &str) -> StoreResult<Option<CampaignPlan>> {
        self.ensure_session_schema()?;
        read_plan(&*self.connect()?, plan_id)
    }

    pub fn handoff_hit(&self, handoff_id: &str) -> StoreResult<Option<BuilderDMHandoff>> {
        self.ensure_session_schema()?;
        read_handoff(&*self.connect()?, handoff_id)
    }

    /// The latest accepted revision.
    pub fn accepted_campaign_plan(&self, campaign_id: &str) -> StoreResult<Option<CampaignPlan>> {
        self.ensure_session_schema()?;
        let connection = self.connect()?;
        match first(
            &connection,
            "SELECT * FROM campaign_plans WHERE campaign_id = ? \
             AND acceptance_status = 'accepted' ORDER BY plan_revision DESC LIMIT 1",
            &[&campaign_id],
        )? {
            Some((columns, values)) => plan_from_row(&Named { columns: &columns, values }).map(Some),
            None => Ok(None),
        }
    }

    /// The accepted adventure lineage, oldest first.
    pub fn campaign_adventures(&self, campaign_id: &str) -> StoreResult<Vec<CampaignPlan>> {
        let connection = self.connect_read_only()?;
        crate::plans::adventure_rows(&connection, campaign_id)?
            .iter()
            .map(|row| plan_from_row(&row.named()))
            .collect()
    }
}

impl AuthorityStore {
    /// Each canonical event placed in the session as its `canonical_reference` message
    /// (`canonical-<sequence>`), in one transaction.
    pub fn append_canonical_references(
        &self,
        session_id: &str,
        events: &[sylvia_domain::authority::CanonicalEvent],
    ) -> StoreResult<Vec<SessionMessage>> {
        self.ensure_session_schema()?;
        let connection = self.connect()?;
        let appended = (|| -> StoreResult<Vec<SessionMessage>> {
            connection.execute_batch("BEGIN IMMEDIATE")?;
            let mut messages = Vec::with_capacity(events.len());
            for event in events {
                let mut content = JsonMap::new();
                content.insert("event_type".into(), event.event_type.as_str().into());
                content.insert("visibility".into(), event.visibility.as_str().into());
                content.insert("safe_payload".into(), Json::Object(event.safe_payload.clone()));
                messages.push(append_message(
                    &connection,
                    session_id,
                    &format!("{CANONICAL_REFERENCE_ID}{}", event.sequence),
                    SessionMessageKind::CanonicalReference,
                    &owned_payload(&Json::Object(content))?,
                    Some(event.sequence),
                )?);
            }
            connection.execute_batch("COMMIT")?;
            Ok(messages)
        })();
        if !connection.is_autocommit() {
            let _ = connection.execute_batch("ROLLBACK");
        }
        appended
    }
}
