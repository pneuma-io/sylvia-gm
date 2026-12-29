//! Reads behind a GM response's saved player actions: the campaign's session contexts, the
//! actions in a response window, and the player action markers. All three read through a
//! read-only connection.

use crate::authority_store::AuthorityStore;
use crate::error::StoreResult;
use crate::json_text::load_payload;
use crate::rows::{named_rows, stored_int, stored_text, Named};
use crate::sessions::{message_from_row, read_messages, read_session, table_exists};
use rusqlite::types::Value;
use std::collections::BTreeSet;
use sylvia_base::json::{self, Dump};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::session::{SessionContext, RECORDS_SAVED_ID, RECORDS_UNSAVED_ID};

/// A list of strings as JSON text in the default form (`", "` separators, ASCII escapes).
pub(crate) fn json_list(values: &[&str]) -> String {
    json::dumps(&Json::Array(values.iter().map(|value| Json::from(*value)).collect()), Dump::DEFAULT)
}

/// The first text after every text that begins with `prefix`: `prefix` with its last character
/// raised.
fn after_prefix(prefix: &str) -> String {
    let mut characters: Vec<char> = prefix.chars().collect();
    let raised = characters.pop().and_then(|last| char::from_u32(u32::from(last) + 1));
    characters.extend(raised);
    characters.into_iter().collect()
}

impl AuthorityStore {
    /// Every session of the campaign with its messages, or, when `evidence_kinds` is given, only
    /// its evidence messages of those kinds.
    pub fn campaign_session_contexts(
        &self,
        campaign_id: &str,
        evidence_kinds: &[&str],
    ) -> StoreResult<Vec<SessionContext>> {
        let connection = self.connect_read_only()?;
        connection.execute_batch("BEGIN")?;
        if !table_exists(&connection, "agent_sessions")? {
            connection.execute_batch("ROLLBACK")?;
            return Ok(Vec::new());
        }
        let identities: Vec<String> = named_rows(
            &connection,
            "SELECT session_id FROM agent_sessions WHERE campaign_id = ?",
            &[&campaign_id],
        )?
        .1
        .iter()
        .map(|row| stored_text(&row[0]))
        .collect::<StoreResult<_>>()?;
        let kinds = json_list(evidence_kinds);
        let mut contexts = Vec::new();
        for session_id in identities {
            let session = read_session(&connection, &session_id)?;
            let messages = if evidence_kinds.is_empty() {
                read_messages(&connection, &session_id)?
            } else {
                let (columns, rows) = named_rows(
                    &connection,
                    "SELECT * FROM agent_session_messages WHERE session_id = ? AND kind = 'evidence' \
                     AND json_extract(content_json, '$.kind') IN (SELECT value FROM json_each(?)) \
                     ORDER BY sequence",
                    &[&session_id, &kinds],
                )?;
                rows.into_iter()
                    .map(|values| message_from_row(&Named { columns: &columns, values }))
                    .collect::<StoreResult<_>>()?
            };
            contexts.push(SessionContext { session, messages });
        }
        connection.execute_batch("COMMIT")?;
        Ok(contexts)
    }

    /// What the campaign's finished replies told and the game couldn't save, by its kinds: the
    /// `unsaved` of each [`ReplyRecordsUnsaved`](ContentKind::ReplyRecordsUnsaved) evidence whose
    /// [`ReplyRecordsSaved`](ContentKind::ReplyRecordsSaved) hasn't followed. Both are found by
    /// their message ids, which are indexed, so a long campaign costs no more than a new one.
    pub fn unsaved_records(&self, campaign_id: &str) -> StoreResult<Vec<String>> {
        let connection = self.connect_read_only()?;
        if !table_exists(&connection, "agent_sessions")? {
            return Ok(Vec::new());
        }
        let (columns, rows) = named_rows(
            &connection,
            "SELECT * FROM agent_session_messages AS unsaved WHERE session_id = \
             (SELECT session_id FROM agent_sessions WHERE campaign_id = ?1 AND role = 'dm' \
             ORDER BY rowid DESC LIMIT 1) AND message_id >= ?2 AND message_id < ?4 \
             AND NOT EXISTS (SELECT 1 FROM agent_session_messages AS saved \
             WHERE saved.session_id = unsaved.session_id \
             AND saved.message_id = ?3 || substr(unsaved.message_id, length(?2) + 1)) ORDER BY sequence",
            &[&campaign_id, &RECORDS_UNSAVED_ID, &RECORDS_SAVED_ID, &after_prefix(RECORDS_UNSAVED_ID)],
        )?;
        let mut unsaved = Vec::new();
        for values in rows {
            let message = message_from_row(&Named { columns: &columns, values })?;
            let kinds = message.content().get("unsaved").and_then(Json::as_array);
            unsaved.extend(kinds.into_iter().flatten().filter_map(|kind| kind.as_str().map(str::to_owned)));
        }
        Ok(unsaved)
    }

    /// The actions since the last ordinary TALK at the cursor, a TALK of a response attempt not
    /// counting.
    pub fn response_window_actions(
        &self,
        campaign_id: &str,
        response_attempts: &[String],
        through: Option<i64>,
    ) -> StoreResult<Vec<String>> {
        let mut attempts: Vec<&str> = response_attempts.iter().map(String::as_str).collect();
        attempts.sort_unstable();
        attempts.dedup();
        let connection = self.connect_read_only()?;
        let rows = named_rows(
            &connection,
            "SELECT DISTINCT action_id FROM canonical_events WHERE campaign_id = ?1 \
             AND action_id IS NOT NULL AND (?2 IS NULL OR sequence <= ?2) \
             AND sequence > (SELECT COALESCE(MAX(sequence), 0) FROM canonical_events \
             WHERE campaign_id = ?1 AND event_type = 'talk' \
             AND (?2 IS NULL OR sequence <= ?2) AND (attempt_id IS NULL OR \
             attempt_id NOT IN (SELECT value FROM json_each(?3))))",
            &[&campaign_id, &through, &json_list(&attempts)],
        )?
        .1;
        rows.iter().map(|row| stored_text(&row[0])).collect::<StoreResult<_>>()
    }

    /// The last narration of none of these attempts: its sequence and its own attempt.
    pub fn last_talk_outside(
        &self,
        campaign_id: &str,
        attempts: &BTreeSet<String>,
    ) -> StoreResult<Option<(i64, Option<String>)>> {
        let attempts: Vec<&str> = attempts.iter().map(String::as_str).collect();
        let rows = named_rows(
            &*self.connect_read_only()?,
            "SELECT sequence, attempt_id FROM canonical_events WHERE campaign_id = ?1 AND event_type = 'talk' \
             AND (attempt_id IS NULL OR attempt_id NOT IN (SELECT value FROM json_each(?2))) \
             ORDER BY sequence DESC LIMIT 1",
            &[&campaign_id, &json_list(&attempts)],
        )?
        .1;
        let Some(row) = rows.first() else { return Ok(None) };
        let attempt = if row[1] == Value::Null { None } else { Some(stored_text(&row[1])?) };
        Ok(Some((stored_int(&row[0])?, attempt)))
    }

    /// The actions with events after this sequence.
    pub fn actions_since(&self, campaign_id: &str, sequence: i64) -> StoreResult<Vec<String>> {
        let rows = named_rows(
            &*self.connect_read_only()?,
            "SELECT DISTINCT action_id FROM canonical_events WHERE campaign_id = ? \
             AND action_id IS NOT NULL AND sequence > ?",
            &[&campaign_id, &sequence],
        )?
        .1;
        rows.iter().map(|row| stored_text(&row[0])).collect()
    }

    /// The actions with events of this TURN after one sequence, up to another when it is given.
    pub fn actions_of_turn_between(
        &self,
        campaign_id: &str,
        turn_id: &str,
        after: i64,
        through: Option<i64>,
    ) -> StoreResult<Vec<String>> {
        let rows = named_rows(
            &*self.connect_read_only()?,
            "SELECT DISTINCT action_id FROM canonical_events WHERE campaign_id = ?1 AND sequence > ?2 \
             AND sequence <= ?3 AND turn_id = ?4 AND action_id IS NOT NULL",
            &[&campaign_id, &after, &through.unwrap_or(i64::MAX), &turn_id],
        )?
        .1;
        rows.iter().map(|row| stored_text(&row[0])).collect()
    }

    /// The actions of the events at these sequences.
    pub fn actions_at(&self, campaign_id: &str, sequences: &BTreeSet<i64>) -> StoreResult<Vec<String>> {
        let sequences = Json::Array(sequences.iter().map(|sequence| Json::from(*sequence)).collect());
        let rows = named_rows(
            &*self.connect_read_only()?,
            "SELECT DISTINCT action_id FROM canonical_events WHERE campaign_id = ? \
             AND sequence IN (SELECT value FROM json_each(?)) AND action_id IS NOT NULL",
            &[&campaign_id, &json::dumps(&sequences, Dump::DEFAULT)],
        )?
        .1;
        rows.iter().map(|row| stored_text(&row[0])).collect()
    }

    /// Each selected action's identity, turn, status and saved origin marker (its last of
    /// `marker_kind`), in commit order.
    pub fn player_action_markers(
        &self,
        campaign_id: &str,
        action_ids: &[&str],
        marker_kind: &str,
    ) -> StoreResult<Vec<JsonMap>> {
        if action_ids.is_empty() {
            return Ok(Vec::new());
        }
        let connection = self.connect_read_only()?;
        let (columns, rows) = named_rows(
            &connection,
            "SELECT a.action_id, a.turn_id, a.status, (\
             SELECT json_extract(c.payload_json, '$.origin') FROM consequences c \
             WHERE c.campaign_id = a.campaign_id AND c.action_id = a.action_id \
             AND json_extract(c.payload_json, '$.kind') = ? \
             AND json_type(c.payload_json, '$.origin') = 'object' \
             ORDER BY c.ordinal DESC LIMIT 1) AS origin FROM actions a \
             WHERE a.campaign_id = ? AND a.action_id IN (SELECT value FROM json_each(?)) \
             ORDER BY a.resulting_revision",
            &[&marker_kind, &campaign_id, &json_list(action_ids)],
        )?;
        rows.into_iter()
            .map(|values| {
                let row = Named { columns: &columns, values };
                let mut marker = JsonMap::new();
                for key in ["action_id", "turn_id", "status"] {
                    marker.insert(key.into(), Json::from(row.text(key)?));
                }
                let origin = match row.get("origin")? {
                    Value::Null => Json::Null,
                    _ => Json::Object(load_payload(&row.text("origin")?)?),
                };
                marker.insert("origin".into(), origin);
                Ok(marker)
            })
            .collect()
    }
}

impl AuthorityStore {
    /// Each entity record's latest active version, for panels (not the action or audit history). A
    /// predecessor before migration 9 has none, and reading a panel never migrates it.
    pub fn current_campaign_entities(&self, campaign_id: &str) -> StoreResult<Vec<JsonMap>> {
        let connection = self.connect()?;
        let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version < 9 {
            return Ok(Vec::new());
        }
        let (columns, rows) = named_rows(
            &connection,
            "SELECT record.record_id, record.payload_json FROM campaign_continuity_records AS record              JOIN (SELECT record_id, MAX(sequence) AS sequence FROM campaign_continuity_records              WHERE campaign_id = ? AND kind = 'entity' GROUP BY record_id) AS latest              ON latest.record_id = record.record_id AND latest.sequence = record.sequence              WHERE record.campaign_id = ? AND record.kind = 'entity' AND record.status = 'active'              ORDER BY record.record_id",
            &[&campaign_id, &campaign_id],
        )?;
        rows.into_iter()
            .map(|values| {
                let row = Named { columns: &columns, values };
                // `{"record_id": ..., **payload}`: the payload's own `record_id` keeps the first place.
                let mut entity = JsonMap::new();
                entity.insert("record_id".into(), stored_text(row.get("record_id")?)?.into());
                entity.extend(load_payload(&row.text("payload_json")?)?);
                Ok(entity)
            })
            .collect()
    }
}
