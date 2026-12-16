//! The targeted session reads against the whole session they stand in for (#1012). In recorded
//! databases that hold action-sequence queues, journal records, Creation Subflow links, Builder
//! chats and other evidence, every session (and one that does not exist) is read both ways:
//!
//! - `session_record` must be `session_context`'s session, or refuse the same way;
//! - `latest_session_evidence` must be the message a backwards scan of `session_context`'s
//!   messages finds first, for every content kind present and one that is not, with and without
//!   each `sequence_id` present (and one that is not);
//! - `session_evidence_of_kinds` must be `session_context`'s evidence messages of those kinds, in
//!   order.

use flate2::read::GzDecoder;
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_base::Json;
use sylvia_domain::session::{SessionMessage, SessionMessageKind};
use sylvia_store::{AuthorityStore, StoreResult};

const DATABASES: [&str; 9] = [
    "sequence_owner/final",
    "player_reads/mismatch",
    "player_reads/responses",
    "recovery/fresh",
    "lifecycle/seed",
    "creation_subflow/characters/final",
    "guided/ruleset_runs",
    "narration_retry/final",
    "session_operation/final",
];

fn database(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/vectors/{name}.sqlite3.gz"));
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(&path).unwrap()).read_to_end(&mut bytes).unwrap();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("sylvia-app")
        .join(format!("targeted-session-reads-{}", name.replace('/', "-")));
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("authority.sqlite3");
    std::fs::write(&file, bytes).unwrap();
    file
}

fn rows(connection: &Connection, query: &str) -> Vec<String> {
    let Ok(mut statement) = connection.prepare(query) else { return Vec::new() };
    statement.query_map([], |row| row.get::<_, String>(0)).unwrap().map(Result::unwrap).collect()
}

fn refusal<T>(result: &StoreResult<T>) -> Option<String> {
    result.as_ref().err().map(ToString::to_string)
}

fn content_kind(message: &SessionMessage) -> Option<&str> {
    message.content().get("kind").and_then(Json::as_str)
}

#[test]
fn targeted_session_reads_match_the_whole_session() {
    let (mut sessions_read, mut latest_reads, mut found, mut with_sequence_ids) = (0, 0, 0, 0);
    for name in DATABASES {
        let file = database(name);
        let mut session_ids = {
            let connection = Connection::open(&file).unwrap();
            let mut ids = rows(&connection, "SELECT session_id FROM agent_sessions ORDER BY session_id");
            ids.extend(rows(
                &connection,
                "SELECT session_id FROM standalone_builder_chats ORDER BY session_id",
            ));
            ids
        };
        session_ids.push("session-never-recorded".to_owned());
        let store = AuthorityStore::open_for_application_owner(&file, None).unwrap();
        for session_id in &session_ids {
            sessions_read += 1;
            let whole = store.session_context(session_id);
            let record = store.session_record(session_id);
            match (&whole, &record) {
                (Ok(whole), Ok(record)) => assert_eq!(&whole.session, record, "{name} {session_id}"),
                _ => assert_eq!(refusal(&whole), refusal(&record), "{name} {session_id}"),
            }
            let Ok(whole) = whole else {
                assert_eq!(
                    refusal(&store.latest_session_evidence(session_id, "action_sequence", None)),
                    refusal(&record),
                    "{name} {session_id}"
                );
                assert_eq!(
                    refusal(&store.session_evidence_of_kinds(session_id, &["gm_wire_journal"])),
                    refusal(&record),
                    "{name} {session_id}"
                );
                continue;
            };
            let evidence: Vec<&SessionMessage> = whole
                .messages
                .iter()
                .filter(|message| message.kind() == SessionMessageKind::Evidence)
                .collect();
            let mut kinds: BTreeSet<&str> =
                evidence.iter().filter_map(|message| content_kind(message)).collect();
            kinds.extend(["action_sequence", "gm_wire_journal", "gm_native_records", "a_kind_nobody_wrote"]);
            for kind in &kinds {
                let mut sequence_ids: Vec<Option<String>> =
                    vec![None, Some("sequence-never-recorded".to_owned())];
                sequence_ids.extend(
                    evidence
                        .iter()
                        .filter(|message| content_kind(message) == Some(kind))
                        .filter_map(|message| message.content().get("sequence_id").and_then(Json::as_str))
                        .map(|id| Some(id.to_owned())),
                );
                for sequence_id in &sequence_ids {
                    latest_reads += 1;
                    with_sequence_ids += usize::from(sequence_id.is_some());
                    let wanted = whole
                        .messages
                        .iter()
                        .rev()
                        .find(|message| {
                            message.kind() == SessionMessageKind::Evidence
                                && content_kind(message) == Some(kind)
                                && sequence_id.as_deref().is_none_or(|id| {
                                    message.content().get("sequence_id") == Some(&Json::from(id))
                                })
                        })
                        .cloned();
                    found += usize::from(wanted.is_some());
                    let (session, message) =
                        store.latest_session_evidence(session_id, kind, sequence_id.as_deref()).unwrap();
                    assert_eq!(session, whole.session, "{name} {session_id} {kind}");
                    assert_eq!(message, wanted, "{name} {session_id} {kind} {sequence_id:?}");
                }
                let wanted: Vec<SessionMessage> = evidence
                    .iter()
                    .filter(|message| content_kind(message) == Some(kind))
                    .map(|m| (*m).clone())
                    .collect();
                assert_eq!(
                    store.session_evidence_of_kinds(session_id, &[kind]).unwrap(),
                    wanted,
                    "{name} {kind}"
                );
            }
            let all: Vec<&str> = kinds.iter().copied().collect();
            let wanted: Vec<SessionMessage> = evidence
                .iter()
                .filter(|message| content_kind(message).is_some_and(|kind| all.contains(&kind)))
                .map(|message| (*message).clone())
                .collect();
            assert_eq!(
                store.session_evidence_of_kinds(session_id, &all).unwrap(),
                wanted,
                "{name} {session_id}"
            );
        }
    }
    // The databases must exercise what the reads replace: queues found by sequence id among them.
    assert!(sessions_read >= 30, "{sessions_read} sessions read");
    assert!(found >= 40, "{found} of {latest_reads} latest reads found a message");
    assert!(with_sequence_ids >= 20, "{with_sequence_ids} reads asked for a sequence id");
}
