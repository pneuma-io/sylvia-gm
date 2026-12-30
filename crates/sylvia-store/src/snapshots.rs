//! Campaign snapshots, complete and for display. Both read one campaign's current authority in one transaction: the campaign, its lock, state,
//! participants and turns, its continuity at schema 12, and its history. A complete snapshot has
//! every action, event, mutation and consequence; a display snapshot has only the actions and
//! events a [`DisplayQuery`] asks for, and never mutations or consequences. A campaign head is the
//! same read without any history, plus the last event's sequence. [`CampaignNow`] is less again: a
//! player's press reads it several times, so nothing in it may grow with the campaign's history.

use crate::authority_store::AuthorityStore;
use crate::error::StoreResult;
use crate::json_text::{load_json, load_payload};
use crate::rows::{named_rows, parse, stored_int, stored_text, Named};
use crate::schema::CAMPAIGN_SCHEMA_VERSION;
use rusqlite::types::Value;
use rusqlite::Connection;
use std::collections::BTreeSet;
use sylvia_base::JsonMap;
use sylvia_domain::authority::{
    ActionRecord, ActionStatus, CampaignContinuityView, CampaignDisplaySnapshot, CampaignHead,
    CampaignSnapshot, CampaignState, CanonicalEvent, CanonicalEventType, ConsequenceRecord, EventVisibility,
    MutationRecord, Participant, ParticipantFields, TurnStatus, WriterRole,
};

/// What a display snapshot reads of the history (`display_snapshot`'s keyword arguments).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisplayQuery {
    /// `event_after`: the events after this sequence (and the tool calls of their actions).
    pub event_after: Option<i64>,
    /// `actions_after_revision`: the actions after this revision.
    pub actions_after_revision: Option<i64>,
    /// `action_ids`: these actions too.
    pub action_ids: Vec<String>,
    /// `include_continuity`: the continuity view (at schema 12).
    pub include_continuity: bool,
}

/// The campaign as it stands: its state and its last event's sequence (0 before any), without its
/// turns, continuity or history.
#[derive(Debug, Clone, PartialEq)]
pub struct CampaignNow {
    pub state: CampaignState,
    pub last_event_sequence: i64,
}

/// What a snapshot read.
struct Read {
    state: CampaignState,
    actions: Vec<ActionRecord>,
    events: Vec<CanonicalEvent>,
    mutations: Vec<MutationRecord>,
    consequences: Vec<ConsequenceRecord>,
    turns: Vec<(String, TurnStatus)>,
    continuity: CampaignContinuityView,
}

fn rows(
    connection: &Connection,
    query: &str,
    values: &[&dyn rusqlite::ToSql],
) -> StoreResult<Vec<Vec<Value>>> {
    Ok(named_rows(connection, query, values)?.1)
}

/// Each row of `query` by column name, through `build`.
pub(crate) fn each<T>(
    connection: &Connection,
    query: &str,
    values: &[&dyn rusqlite::ToSql],
    mut build: impl FnMut(&Named<'_>) -> StoreResult<T>,
) -> StoreResult<Vec<T>> {
    let (columns, found) = named_rows(connection, query, values)?;
    found.into_iter().map(|values| build(&Named { columns: &columns, values })).collect()
}

/// `str(row[column])` of a column that may be `NULL`.
fn optional_int(row: &Named<'_>, column: &str) -> StoreResult<Option<i64>> {
    match row.get(column)? {
        Value::Null => Ok(None),
        _ => row.int(column).map(Some),
    }
}

/// Every state value by `namespace.state_key`, in key order.
pub(crate) fn read_state(connection: &Connection, campaign_id: &str) -> StoreResult<JsonMap> {
    let mut state = JsonMap::new();
    for row in rows(
        connection,
        "SELECT namespace, state_key, value_json FROM campaign_state \
         WHERE campaign_id = ? ORDER BY namespace, state_key",
        &[&campaign_id],
    )? {
        let key = format!("{}.{}", stored_text(&row[0])?, stored_text(&row[1])?);
        state.insert(key, load_json(&stored_text(&row[2])?)?);
    }
    Ok(state)
}

pub(crate) fn participant(row: &Named<'_>, has_f5: bool) -> StoreResult<Participant> {
    let f5_text = |column: &str| -> StoreResult<Option<String>> {
        if has_f5 {
            row.optional_text(column)
        } else {
            Ok(None)
        }
    };
    Ok(Participant::new(ParticipantFields {
        participant_id: row.text("participant_id")?,
        kind: row.text("kind")?,
        package_id: row.text("package_id")?,
        package_version: row.text("package_version")?,
        data: load_payload(&row.text("data_json")?)?,
        package_sha256: f5_text("package_sha256")?,
        schema_id: f5_text("schema_id")?,
        schema_sha256: f5_text("schema_sha256")?,
        validation_status: if has_f5 { row.text("validation_status")? } else { "quarantined".to_owned() },
        adaptation_id: f5_text("adaptation_id")?,
    })?)
}

pub(crate) fn action(row: &Named<'_>) -> StoreResult<ActionRecord> {
    Ok(ActionRecord {
        action_id: row.text("action_id")?,
        turn_id: row.text("turn_id")?,
        status: parse(&row.text("status")?, ActionStatus::parse, "ActionStatus")?,
        expected_revision: row.int("expected_revision")?,
        resulting_revision: row.int("resulting_revision")?,
        writer: parse(&row.text("writer")?, WriterRole::parse, "WriterRole")?,
        package_id: row.text("package_id")?,
        package_version: row.text("package_version")?,
        package_sha256: row.text("package_sha256")?,
        tool_name: row.text("tool_name")?,
        parameters: load_payload(&row.text("payload_json")?)?,
        result: load_payload(&row.text("result_json")?)?,
    })
}

pub(crate) fn event(row: &Named<'_>) -> StoreResult<CanonicalEvent> {
    Ok(CanonicalEvent {
        sequence: row.int("sequence")?,
        event_type: parse(&row.text("event_type")?, CanonicalEventType::parse, "CanonicalEventType")?,
        turn_id: row.text("turn_id")?,
        action_id: row.optional_text("action_id")?,
        safe_payload: load_payload(&row.text("safe_payload_json")?)?,
        visibility: parse(&row.text("visibility")?, EventVisibility::parse, "EventVisibility")?,
        attempt_id: row.optional_text("attempt_id")?,
        attempt_ordinal: optional_int(row, "attempt_ordinal")?,
    })
}

impl AuthorityStore {
    /// The campaign with its whole history. It takes longer as the campaign grows, so nothing a
    /// player waits for in play may ask for it (`read_meter::whole_histories` counts it in tests).
    #[cfg_attr(feature = "read-meter", track_caller)]
    pub fn snapshot(&self, campaign_id: &str) -> StoreResult<CampaignSnapshot> {
        #[cfg(feature = "read-meter")]
        crate::read_meter::whole_history(std::panic::Location::caller());
        let read = self.read_snapshot(campaign_id, None)?;
        Ok(CampaignSnapshot {
            state: read.state,
            actions: read.actions,
            events: read.events,
            mutations: read.mutations,
            consequences: read.consequences,
            turns: read.turns,
            continuity: read.continuity,
        })
    }

    /// Current state plus the requested history.
    pub fn display_snapshot(
        &self,
        campaign_id: &str,
        query: &DisplayQuery,
    ) -> StoreResult<CampaignDisplaySnapshot> {
        let read = self.read_snapshot(campaign_id, Some(query))?;
        Ok(CampaignDisplaySnapshot {
            state: read.state,
            actions: read.actions,
            events: read.events,
            turns: read.turns,
            continuity: read.continuity,
        })
    }

    /// The campaign head and its canonical events after `sequence` in sequence order, in one
    /// transaction: a complete snapshot's head and the tail of its events, without reading the
    /// rest of the history.
    pub fn campaign_events_after(
        &self,
        campaign_id: &str,
        sequence: i64,
    ) -> StoreResult<(CampaignHead, Vec<CanonicalEvent>)> {
        let connection = self.connect()?;
        connection.execute_batch("BEGIN")?;
        let result = (|| {
            let head = read_head_on(&connection, campaign_id, true)?;
            let last_event_sequence = last_event_sequence(&connection, campaign_id)?;
            let events = each(
                &connection,
                "SELECT * FROM canonical_events WHERE campaign_id = ? AND sequence > ? ORDER BY sequence",
                &[&campaign_id, &sequence],
                event,
            )?;
            let head = CampaignHead {
                state: head.state,
                turns: head.turns,
                continuity: head.continuity,
                last_event_sequence,
            };
            Ok((head, events))
        })();
        let _ = connection.execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" });
        result
    }

    /// A complete snapshot's head without its history, plus the last event's sequence, in one
    /// transaction: the same reads as [`AuthorityStore::snapshot`] for those fields.
    pub fn campaign_head(&self, campaign_id: &str) -> StoreResult<CampaignHead> {
        let connection = self.connect()?;
        connection.execute_batch("BEGIN")?;
        let head = read_head_on(&connection, campaign_id, true)?;
        let last_event_sequence = last_event_sequence(&connection, campaign_id)?;
        connection.execute_batch("COMMIT")?;
        Ok(CampaignHead {
            state: head.state,
            turns: head.turns,
            continuity: head.continuity,
            last_event_sequence,
        })
    }

    /// The campaign as it stands, in one transaction: a complete snapshot's state and its last
    /// event's sequence.
    pub fn campaign_now(&self, campaign_id: &str) -> StoreResult<CampaignNow> {
        let connection = self.connect()?;
        connection.execute_batch("BEGIN")?;
        let state = read_campaign_on(&connection, campaign_id)?;
        let last_event_sequence = last_event_sequence(&connection, campaign_id)?;
        connection.execute_batch("COMMIT")?;
        Ok(CampaignNow { state, last_event_sequence })
    }

    /// The event that committed this action, by sequence; 0 when none did. Read from the newest
    /// event back: no index names an event's action, and the actions asked about are recent.
    pub fn action_commit_sequence(&self, campaign_id: &str, action_id: &str) -> StoreResult<i64> {
        let connection = self.connect()?;
        let found = rows(
            &connection,
            "SELECT sequence FROM canonical_events WHERE campaign_id = ? AND action_id = ? \
             AND event_type = 'action_committed' ORDER BY sequence DESC LIMIT 1",
            &[&campaign_id, &action_id],
        )?;
        found.first().map_or(Ok(0), |row| stored_int(&row[0]))
    }

    /// An action's tool call and its result, in sequence order. Every action saves exactly one of
    /// each, with its commit, so the read goes from the newest event back and stops at the pair.
    pub fn action_call_events(&self, campaign_id: &str, action_id: &str) -> StoreResult<Vec<CanonicalEvent>> {
        let connection = self.connect()?;
        let mut events = each(
            &connection,
            "SELECT * FROM canonical_events WHERE campaign_id = ? AND action_id = ? \
             AND event_type IN ('tool_call', 'tool_result') ORDER BY sequence DESC LIMIT 2",
            &[&campaign_id, &action_id],
            event,
        )?;
        events.reverse();
        Ok(events)
    }

    /// Of these actions, the one the campaign committed last.
    pub fn latest_action(&self, campaign_id: &str, action_ids: &[String]) -> StoreResult<Option<String>> {
        let ids = json_list(action_ids);
        let connection = self.connect()?;
        let found = rows(
            &connection,
            "SELECT action_id FROM actions WHERE campaign_id = ? \
             AND action_id IN (SELECT value FROM json_each(?)) ORDER BY resulting_revision DESC LIMIT 1",
            &[&campaign_id, &ids],
        )?;
        found.first().map(|row| stored_text(&row[0])).transpose()
    }

    /// One of the campaign's actions, built as a complete snapshot builds it; `None` when the
    /// campaign has no such action.
    pub fn campaign_action(&self, campaign_id: &str, action_id: &str) -> StoreResult<Option<ActionRecord>> {
        let connection = self.connect()?;
        let found = each(
            &connection,
            "SELECT * FROM actions WHERE campaign_id = ? AND action_id = ?",
            &[&campaign_id, &action_id],
            action,
        )?;
        Ok(found.into_iter().next())
    }

    /// The campaign head and one action's canonical events in sequence order, in one transaction:
    /// a complete snapshot's head and its events with that `action_id`, without reading the rest
    /// of the history.
    pub fn campaign_action_events(
        &self,
        campaign_id: &str,
        action_id: &str,
    ) -> StoreResult<(CampaignHead, Vec<CanonicalEvent>)> {
        let connection = self.connect()?;
        connection.execute_batch("BEGIN")?;
        let result = (|| {
            let head = read_head_on(&connection, campaign_id, true)?;
            let last_event_sequence = last_event_sequence(&connection, campaign_id)?;
            let events = each(
                &connection,
                "SELECT * FROM canonical_events WHERE campaign_id = ? AND action_id = ? ORDER BY sequence",
                &[&campaign_id, &action_id],
                event,
            )?;
            let head = CampaignHead {
                state: head.state,
                turns: head.turns,
                continuity: head.continuity,
                last_event_sequence,
            };
            Ok((head, events))
        })();
        let _ = connection.execute_batch(if result.is_ok() { "COMMIT" } else { "ROLLBACK" });
        result
    }

    /// One snapshot read, in one transaction.
    fn read_snapshot(&self, campaign_id: &str, display: Option<&DisplayQuery>) -> StoreResult<Read> {
        let connection = self.connect()?;
        connection.execute_batch("BEGIN")?;
        let read = read_snapshot_on(&connection, campaign_id, display)?;
        connection.execute_batch("COMMIT")?;
        Ok(read)
    }
}

/// What every snapshot reads besides its history.
struct Head {
    state: CampaignState,
    turns: Vec<(String, TurnStatus)>,
    continuity: CampaignContinuityView,
}

/// The campaign's last event, by sequence; 0 before any.
fn last_event_sequence(connection: &Connection, campaign_id: &str) -> StoreResult<i64> {
    Ok(connection.query_row(
        "SELECT COALESCE(MAX(sequence), 0) FROM canonical_events WHERE campaign_id = ?",
        [campaign_id],
        |row| row.get(0),
    )?)
}

fn has_f5(connection: &Connection) -> StoreResult<bool> {
    let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    Ok(version == CAMPAIGN_SCHEMA_VERSION)
}

/// The campaign, its participants, lock and state.
fn read_campaign_on(connection: &Connection, campaign_id: &str) -> StoreResult<CampaignState> {
    let campaign =
        each(connection, "SELECT * FROM campaigns WHERE campaign_id = ?", &[&campaign_id], |row| {
            crate::guided::campaign_record(row)
        })?
        .into_iter()
        .next()
        .ok_or_else(|| {
            crate::error::rejected("Campaign is unavailable: missing or purged", "command_rejected")
        })?;
    let has_f5 = has_f5(connection)?;
    let participants = each(
        connection,
        "SELECT * FROM participants WHERE campaign_id = ? ORDER BY participant_id",
        &[&campaign_id],
        |row| participant(row, has_f5),
    )?;
    let package_lock = crate::stored::read_lock(connection, campaign_id)?;
    let state = read_state(connection, campaign_id)?;
    Ok(CampaignState {
        campaign_id: campaign.campaign_id,
        display_name: campaign.display_name,
        lifecycle: campaign.lifecycle,
        writer: campaign.writer,
        revision: campaign.revision,
        package_lock,
        state,
        participants,
    })
}

/// The campaign with its turns, and its continuity (at schema 12, when asked for).
fn read_head_on(connection: &Connection, campaign_id: &str, include_continuity: bool) -> StoreResult<Head> {
    let state = read_campaign_on(connection, campaign_id)?;
    // `MappingProxyType({...})`: a repeated turn identity keeps its first position, last value.
    let mut turns: Vec<(String, TurnStatus)> = Vec::new();
    for row in rows(
        connection,
        "SELECT turn_id, status FROM turns WHERE campaign_id = ? ORDER BY turn_id",
        &[&campaign_id],
    )? {
        let turn_id = stored_text(&row[0])?;
        let status = parse(&stored_text(&row[1])?, TurnStatus::parse, "TurnStatus")?;
        match turns.iter_mut().find(|(known, _)| *known == turn_id) {
            Some(entry) => entry.1 = status,
            None => turns.push((turn_id, status)),
        }
    }
    let continuity = if include_continuity && has_f5(connection)? {
        crate::continuity::read_view(connection, campaign_id)?
    } else {
        CampaignContinuityView::default()
    };
    Ok(Head { state, turns, continuity })
}

fn json_list(ids: &[String]) -> String {
    crate::player_reads::json_list(&ids.iter().map(String::as_str).collect::<Vec<_>>())
}

/// The events after this one, led by the earlier calls of the actions they belong to. An action has one
/// call, and the actions asked about are recent, so those are looked for from here back.
fn events_after(connection: &Connection, campaign_id: &str, after: i64) -> StoreResult<Vec<CanonicalEvent>> {
    let recent = each(
        connection,
        "SELECT * FROM canonical_events WHERE campaign_id = ? AND sequence > ? ORDER BY sequence",
        &[&campaign_id, &after],
        event,
    )?;
    let of = |calls: bool| -> BTreeSet<String> {
        let events = recent.iter().filter(|event| !calls || event.event_type == CanonicalEventType::ToolCall);
        events.filter_map(|event| event.action_id.clone()).collect()
    };
    let earlier: Vec<String> = of(false).difference(&of(true)).cloned().collect();
    if earlier.is_empty() {
        return Ok(recent);
    }
    let count = i64::try_from(earlier.len()).unwrap_or(i64::MAX);
    let mut events = each(
        connection,
        "SELECT * FROM canonical_events WHERE campaign_id = ? AND sequence <= ? AND event_type = 'tool_call' \
         AND action_id IN (SELECT value FROM json_each(?)) ORDER BY sequence DESC LIMIT ?",
        &[&campaign_id, &after, &json_list(&earlier), &count],
        event,
    )?;
    events.reverse();
    events.extend(recent);
    Ok(events)
}

fn read_snapshot_on(
    connection: &Connection,
    campaign_id: &str,
    display: Option<&DisplayQuery>,
) -> StoreResult<Read> {
    let head = read_head_on(connection, campaign_id, display.is_none_or(|query| query.include_continuity))?;
    let mut actions = Vec::new();
    let mut events = Vec::new();
    match display {
        None => {
            actions = each(
                connection,
                "SELECT * FROM actions WHERE campaign_id = ? ORDER BY resulting_revision",
                &[&campaign_id],
                action,
            )?;
            events = each(
                connection,
                "SELECT * FROM canonical_events WHERE campaign_id = ? ORDER BY sequence",
                &[&campaign_id],
                event,
            )?;
        }
        Some(query) => {
            if query.actions_after_revision.is_none()
                && (query.event_after.is_some() || !query.action_ids.is_empty())
            {
                // CROSS JOIN: each action is looked up by its id.
                actions = each(
                    connection,
                    "SELECT actions.* FROM (SELECT action_id FROM canonical_events WHERE campaign_id = ?1 \
                     AND sequence > ?2 UNION SELECT value FROM json_each(?3)) AS wanted \
                     CROSS JOIN actions ON actions.campaign_id = ?1 AND actions.action_id = wanted.action_id \
                     ORDER BY actions.resulting_revision, actions.action_id",
                    &[&campaign_id, &query.event_after, &json_list(&query.action_ids)],
                    action,
                )?;
            } else if query.actions_after_revision.is_some() {
                let ids = json_list(&query.action_ids);
                actions = each(
                    connection,
                    "SELECT * FROM actions WHERE campaign_id = ? AND (action_id IN (SELECT action_id FROM \
                     canonical_events WHERE campaign_id = ? AND sequence > ?) OR resulting_revision > ? \
                     OR action_id IN (SELECT value FROM json_each(?))) ORDER BY resulting_revision",
                    &[&campaign_id, &campaign_id, &query.event_after, &query.actions_after_revision, &ids],
                    action,
                )?;
            }
            if let Some(after) = query.event_after {
                events = events_after(connection, campaign_id, after)?;
            }
        }
    }
    let (mutations, consequences) = if display.is_some() {
        (Vec::new(), Vec::new())
    } else {
        let mutations = each(
            connection,
            "SELECT * FROM mutations WHERE campaign_id = ? ORDER BY action_id, ordinal",
            &[&campaign_id],
            |row| {
                Ok(MutationRecord {
                    action_id: row.text("action_id")?,
                    ordinal: row.int("ordinal")?,
                    namespace: row.text("namespace")?,
                    key: row.text("state_key")?,
                    before: load_json(&row.text("before_json")?)?,
                    after: load_json(&row.text("after_json")?)?,
                })
            },
        )?;
        let consequences = each(
            connection,
            "SELECT * FROM consequences WHERE campaign_id = ? ORDER BY action_id, ordinal",
            &[&campaign_id],
            |row| {
                Ok(ConsequenceRecord {
                    action_id: row.text("action_id")?,
                    ordinal: row.int("ordinal")?,
                    payload: load_payload(&row.text("payload_json")?)?,
                })
            },
        )?;
        (mutations, consequences)
    };
    Ok(Read {
        state: head.state,
        actions,
        events,
        mutations,
        consequences,
        turns: head.turns,
        continuity: head.continuity,
    })
}
