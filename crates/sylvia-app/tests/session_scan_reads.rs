//! The session activity basis and a history page's mechanics activity against the plain
//! whole-history queries. In recorded databases with and without compaction requests and mechanics
//! activity, for every session (Builder chats included):
//!
//! - `session_activity_basis` must give the compaction flag and the accepted input the earlier
//!   whole-history queries give, with no attempt, with each attempt the session saved and with
//!   one it never saved;
//! - every page of `session_history_page` must carry, on each Game Master result, the activity
//!   the earlier per-result query finds, and otherwise the saved message unchanged;
//! - no saved compaction request is anything but evidence, which the narrower query relies on.

use flate2::read::GzDecoder;
use rusqlite::{Connection, OptionalExtension};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::session::SessionMessageKind;
use sylvia_store::AuthorityStore;

const DATABASES: [&str; 11] = [
    "lifecycle/seed",
    "player_reads/actions",
    "player_reads/responses",
    "purge/seed",
    "recovery/fresh",
    "sequence_owner/final",
    "guided/ruleset_runs",
    "../../../sylvia-store/tests/vectors/session_pages/activity",
    "../../../sylvia-store/tests/vectors/session_pages/pages",
    "../../../sylvia-store/tests/vectors/stored_authority/children",
    "../../../sylvia-store/tests/vectors/export_capture/story",
];

fn database(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/vectors/{name}.sqlite3.gz"));
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(&path).unwrap()).read_to_end(&mut bytes).unwrap();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("sylvia-app")
        .join(format!("session-scan-reads-{}", name.replace("../", "").replace('/', "-")));
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("authority.sqlite3");
    std::fs::write(&file, bytes).unwrap();
    // Some of these databases hold one reply link with an id written by hand. Sylvia finds a link by
    // the form every version has saved it under, so the copy read here gets an id of that form.
    let connection = Connection::open(&file).unwrap();
    let rename = "UPDATE agent_session_messages SET message_id = 'mechanics-activity-attempt-1-action-1' \
                  WHERE message_id = 'activity-1'";
    connection.execute(rename, []).unwrap();
    file
}

fn texts(connection: &Connection, query: &str, values: &[&dyn rusqlite::ToSql]) -> Vec<String> {
    let Ok(mut statement) = connection.prepare(query) else { return Vec::new() };
    statement.query_map(values, |row| row.get::<_, String>(0)).unwrap().map(Result::unwrap).collect()
}

/// The sessions and the table each one's messages are in.
fn sessions(connection: &Connection) -> Vec<(String, &'static str, bool)> {
    let mut found: Vec<(String, &'static str, bool)> = Vec::new();
    for id in texts(connection, "SELECT session_id FROM agent_sessions ORDER BY session_id", &[]) {
        let role: String = connection
            .query_row("SELECT role FROM agent_sessions WHERE session_id = ?", [&id], |row| row.get(0))
            .unwrap();
        found.push((id, "agent_session_messages", role == "builder"));
    }
    for id in texts(connection, "SELECT session_id FROM standalone_builder_chats ORDER BY session_id", &[]) {
        found.push((id, "standalone_builder_chat_messages", true));
    }
    found
}

/// The compaction flag and the accepted input's message id, from whole-history queries.
fn earlier_basis(
    connection: &Connection,
    table: &str,
    builder: bool,
    session_id: &str,
    attempt_id: Option<&str>,
) -> (bool, Option<String>) {
    let compaction = "json_extract(content_json, '$.kind') = 'context_compaction_requested'";
    let has_compaction = connection
        .query_row(
            &format!("SELECT 1 FROM {table} WHERE session_id = ? AND {compaction} LIMIT 1"),
            [session_id],
            |_| Ok(()),
        )
        .optional()
        .unwrap()
        .is_some();
    let inputs = if builder {
        format!("({compaction} OR kind = 'user' OR json_extract(content_json, '$.kind') = 'builder_start')")
    } else {
        compaction.to_owned()
    };
    let matching =
        if attempt_id.is_some() { " AND json_extract(content_json, '$.attempt_id') = ?" } else { "" };
    let query = format!(
        "SELECT message_id FROM {table} WHERE session_id = ? AND {inputs} \
         AND json_type(content_json, '$.attempt_id') = 'text'{matching} ORDER BY sequence DESC LIMIT 1"
    );
    let accepted = match attempt_id {
        None => texts(connection, &query, &[&session_id]),
        Some(attempt) => texts(connection, &query, &[&session_id, &attempt]),
    };
    (has_compaction, accepted.into_iter().next())
}

/// Each tool result's first saved activity, by canonical sequence, as the per-result query read it.
fn earlier_activity(connection: &Connection, session_id: &str, campaign_id: &str) -> BTreeMap<i64, String> {
    let mut statement = connection
        .prepare(
            "SELECT event.sequence, (SELECT json_extract(message.content_json, '$.activity') \
             FROM agent_session_messages AS message WHERE message.session_id = ?1 \
             AND message.kind = 'evidence' \
             AND json_extract(message.content_json, '$.kind') = 'mechanics_activity' \
             AND json_extract(message.content_json, '$.action_id') = event.action_id \
             ORDER BY message.sequence LIMIT 1) AS activity \
             FROM canonical_events AS event WHERE event.campaign_id = ?2 AND event.event_type = 'tool_result'",
        )
        .unwrap();
    let rows = statement
        .query_map([session_id, campaign_id], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .unwrap();
    rows.map(Result::unwrap).filter_map(|(sequence, activity)| Some((sequence, activity?))).collect()
}

#[test]
fn the_narrower_session_reads_match_the_earlier_queries() {
    let (mut sessions_read, mut bases, mut compacting, mut accepted_found, mut pages, mut activities) =
        (0, 0, 0, 0, 0, 0);
    for name in DATABASES {
        let file = database(name);
        let connection = Connection::open(&file).unwrap();
        let wrong_kind: i64 = connection
            .query_row(
                "SELECT count(*) FROM agent_session_messages WHERE kind != 'evidence' \
                 AND json_extract(content_json, '$.kind') = 'context_compaction_requested'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(wrong_kind, 0, "{name}: a compaction request that is not evidence");
        let store = match AuthorityStore::open_for_application_owner(&file, None) {
            Ok(store) => store,
            Err(error) => panic!("{name}: {error}"),
        };
        for (session_id, table, builder) in sessions(&connection) {
            sessions_read += 1;
            let mut attempts: Vec<Option<String>> = vec![None, Some("attempt-never-saved".into())];
            attempts.extend(
                texts(
                    &connection,
                    &format!(
                        "SELECT DISTINCT json_extract(content_json, '$.attempt_id') FROM {table} \
                         WHERE session_id = ? AND json_type(content_json, '$.attempt_id') = 'text' ORDER BY 1"
                    ),
                    &[&session_id],
                )
                .into_iter()
                .map(Some),
            );
            for attempt in &attempts {
                bases += 1;
                let basis = store.session_activity_basis(&session_id, attempt.as_deref()).unwrap();
                let (has_compaction, accepted) =
                    earlier_basis(&connection, table, builder, &session_id, attempt.as_deref());
                assert_eq!(basis.has_compaction, has_compaction, "{name}: {session_id} {attempt:?}");
                assert_eq!(
                    basis.accepted.as_ref().map(|message| message.message_id().to_owned()),
                    accepted,
                    "{name}: {session_id} {attempt:?}"
                );
                compacting += usize::from(has_compaction);
                accepted_found += usize::from(accepted.is_some());
            }
            // A Builder chat has no Game Master results; a session the whole read refuses has no pages.
            let Ok(context) = store.session_context(&session_id) else { continue };
            let Some(campaign_id) = context.session.campaign_id().map(str::to_owned) else { continue };
            let whole: BTreeMap<i64, JsonMap> = context
                .messages
                .iter()
                .map(|message| (message.sequence(), message.content().clone()))
                .collect();
            let activity = earlier_activity(&connection, &session_id, &campaign_id);
            for limit in [1, 3, 200] {
                let mut before = None;
                loop {
                    let page = store.session_history_page(&session_id, before, limit).unwrap();
                    pages += 1;
                    for message in &page.messages {
                        let mut expected = whole[&message.sequence()].clone();
                        let found = (message.kind() == SessionMessageKind::CanonicalReference
                            && expected.get("event_type") == Some(&Json::from("tool_result")))
                        .then(|| message.canonical_sequence().and_then(|sequence| activity.get(&sequence)))
                        .flatten();
                        if let Some(saved) = found {
                            expected.insert("activity".into(), serde_json::from_str(saved).unwrap());
                            activities += 1;
                        }
                        assert_eq!(
                            message.content(),
                            &expected,
                            "{name}: {session_id} message {} (page limit {limit})",
                            message.sequence()
                        );
                    }
                    match page.next_before_sequence {
                        Some(next) => before = Some(next),
                        None => break,
                    }
                }
            }
        }
    }
    let counts = format!(
        "{sessions_read} sessions, {bases} bases ({compacting} compacting, {accepted_found} accepted), \
         {pages} pages, {activities} activities"
    );
    println!("{counts}");
    assert!(sessions_read >= 20 && compacting >= 5 && accepted_found >= 5 && activities >= 5, "{counts}");
}
