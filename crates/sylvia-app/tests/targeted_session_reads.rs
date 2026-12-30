//! The targeted session reads against the whole session they stand in for. In recorded
//! databases that hold action-sequence queues, journal records, Creation Subflow links, Builder
//! chats and other evidence, every session (and one that does not exist) is read both ways:
//!
//! - `session_record` must be `session_context`'s session, or refuse the same way;
//! - `latest_session_evidence` must be the message a backwards scan of `session_context`'s
//!   messages finds first, for every content kind present and one that is not;
//! - `saved_queue` must be the latest saved version that scan finds, for each `sequence_id` present
//!   and one that is not;
//! - `session_evidence_of_kinds` must be `session_context`'s evidence messages of those kinds, in
//!   order;
//! - `narration_basis` must be the latest input `session_context` holds for each narration attempt
//!   its messages name, and for one they don't;
//! - `last_message_sequence` must be the sequence of `session_context`'s last message;
//! - `session_messages_after` must be the rest of `session_context`'s messages wherever it is cut,
//!   without the copies of what each request sent, and `session_has_messages` must know exactly
//!   the ids of all of them;
//! - `session_chat` must be `session_context` without those copies, and so must
//!   `session_context_since`, whatever part of it was read before.
//!
//! And every campaign's targeted reads against its complete snapshot: `campaign_now`,
//! `action_commit_sequence`, `action_call_events`, `latest_action`, each action's saved origin, and
//! the parts a Game Master's reply reads (`sylvia_store::history_reads`).

use flate2::read::GzDecoder;
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::player_actions::player_action_origins;
use sylvia_base::Json;
use sylvia_domain::authority::{ActionRecord, CampaignSnapshot, CanonicalEvent, CanonicalEventType};
use sylvia_domain::player_actions::PLAYER_ACTION_ORIGIN;
use sylvia_domain::session::{SessionContext, SessionMessage, SessionMessageKind};
use sylvia_store::{AuthorityStore, StoreHandle, StoreResult};

/// A campaign played in the app, among the owner's recorded databases.
const PLAYED: &str = "../../../sylvia-owner/tests/vectors/question_042";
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

fn database(test: &str, name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/vectors/{name}.sqlite3.gz"));
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(&path).unwrap()).read_to_end(&mut bytes).unwrap();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("sylvia-app")
        .join(format!("targeted-{test}-reads-{}", name.replace('/', "-")));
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
    // The queues of these databases were written by hand, with message ids the app never gives one.
    let named_by_hand = "UPDATE agent_session_messages \
                         SET message_id = 'sequence-' || json_extract(content_json, '$.sequence_id') || '-1' \
                         WHERE message_id IN ('queue-1', 'queue-2')";
    let (mut sessions_read, mut latest_reads, mut found, mut with_sequence_ids) = (0, 0, 0, 0);
    let mut inputs = 0;
    for name in DATABASES {
        let file = database("session", name);
        let mut session_ids = {
            let connection = Connection::open(&file).unwrap();
            if name.starts_with("player_reads/") {
                assert!(connection.execute(named_by_hand, []).unwrap() > 0, "{name}");
            }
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
                    refusal(&store.latest_session_evidence(session_id, "action_sequence")),
                    refusal(&record),
                    "{name} {session_id}"
                );
                assert_eq!(
                    refusal(&store.last_message_sequence(session_id)),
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
            let last = whole.messages.last().map_or(0, SessionMessage::sequence);
            assert_eq!(store.last_message_sequence(session_id).unwrap(), last, "{name} {session_id}");
            let evidence: Vec<&SessionMessage> = whole
                .messages
                .iter()
                .filter(|message| message.kind() == SessionMessageKind::Evidence)
                .collect();
            let mut kinds: BTreeSet<&str> =
                evidence.iter().filter_map(|message| content_kind(message)).collect();
            kinds.extend(["action_sequence", "gm_wire_journal", "gm_native_records", "a_kind_nobody_wrote"]);
            for kind in &kinds {
                let mut sequence_ids: Vec<Option<String>> = vec![None];
                // Only a queue is looked for by its sequence id.
                if *kind == "action_sequence" {
                    sequence_ids.push(Some("sequence-never-recorded".to_owned()));
                    sequence_ids.extend(
                        evidence
                            .iter()
                            .filter(|message| content_kind(message) == Some(kind))
                            .filter_map(|message| message.content().get("sequence_id").and_then(Json::as_str))
                            .map(|id| Some(id.to_owned())),
                    );
                }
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
                    let (session, message) = match sequence_id {
                        Some(id) => store.saved_queue(session_id, id),
                        None => store.latest_session_evidence(session_id, kind),
                    }
                    .unwrap();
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
            let mut attempts: BTreeSet<&str> = whole
                .messages
                .iter()
                .filter_map(|message| message.content().get("attempt_id").and_then(Json::as_str))
                .collect();
            attempts.insert("attempt-never-started");
            for attempt in attempts {
                let input = |message: &&SessionMessage| {
                    let asks = match message.kind() {
                        SessionMessageKind::User => true,
                        SessionMessageKind::Evidence => {
                            matches!(content_kind(message), Some("campaign_start" | "player_action_response"))
                        }
                        _ => false,
                    };
                    asks && message.content().get("attempt_id") == Some(&Json::from(attempt))
                };
                let wanted = whole.messages.iter().rev().find(input).map(SessionMessage::message_id);
                inputs += usize::from(wanted.is_some());
                let found = store.narration_basis(session_id, attempt).unwrap();
                assert_eq!(found.as_deref(), wanted, "{name} {session_id} {attempt}");
            }
            let sequences = whole.messages.iter().map(SessionMessage::sequence);
            for after in [-1].into_iter().chain(sequences) {
                let (session, rest) = store.session_messages_after(session_id, after).unwrap();
                assert_eq!(session, whole.session, "{name} {session_id} after {after}");
                let wanted: Vec<SessionMessage> =
                    chat_of(&whole).into_iter().filter(|message| message.sequence() > after).collect();
                assert_eq!(rest, wanted, "{name} {session_id} after {after}");
            }
            let mut ids: Vec<&str> = whole.messages.iter().map(SessionMessage::message_id).collect();
            assert!(store.session_has_messages(session_id, &ids).unwrap(), "{name} {session_id}");
            ids.push("message-never-saved");
            assert!(!store.session_has_messages(session_id, &ids).unwrap(), "{name} {session_id}");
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
    assert!(inputs >= 5, "{inputs} narration attempts had an input");
}

/// The session's messages without the copies of what each request sent.
fn chat_of(whole: &SessionContext) -> Vec<SessionMessage> {
    let copy = |id: &str| id.starts_with("wire-journal-") || id.starts_with("claude-native-");
    whole.messages.iter().filter(|message| !copy(message.message_id())).cloned().collect()
}

#[tokio::test]
async fn a_chat_read_before_goes_on_to_the_whole_chat() {
    let (mut chats, mut with_interviews, mut copies) = (0, 0, 0);
    // One of them was saved by the app itself, with the copies of its requests.
    for name in DATABASES.into_iter().chain([PLAYED]) {
        let file = database("since", name);
        let ids = rows(
            &Connection::open(&file).unwrap(),
            "SELECT session_id FROM agent_sessions ORDER BY session_id",
        );
        let (store, thread) =
            StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&file, None)).unwrap();
        for id in &ids {
            let mut whole = store.session_context(id).await.unwrap();
            let all = whole.messages.len();
            whole.messages = chat_of(&whole);
            copies += all - whole.messages.len();
            assert!(store.session_chat(id).await.unwrap() == whole, "{name} {id}");
            chats += usize::from(whole.messages.len() > 1);
            with_interviews += usize::from(
                whole.messages.iter().any(|message| message.content().contains_key("interview_transcript")),
            );
            for read in 0..=whole.messages.len() {
                let earlier = SessionContext {
                    session: whole.session.clone(),
                    messages: whole.messages[..read].to_vec(),
                };
                let now = store.session_context_since(earlier).await.unwrap();
                assert!(now == whole, "{name} {id}, {read} messages read before");
            }
        }
        drop(store);
        tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    }
    assert!(chats >= 5, "{chats} chats with more than one message");
    assert!(copies >= 1, "a chat with copies of what its requests sent");
    assert!(with_interviews >= 1, "a chat with its parent's interview");
}

#[test]
fn targeted_campaign_reads_match_the_whole_campaign() {
    let (mut campaigns, mut actions, mut origins, mut replies) = (0, 0, 0, 0);
    for name in DATABASES {
        let file = database("campaign", name);
        let ids =
            rows(&Connection::open(&file).unwrap(), "SELECT campaign_id FROM campaigns ORDER BY campaign_id");
        let store = AuthorityStore::open_for_application_owner(&file, None).unwrap();
        assert_eq!(
            refusal(&store.campaign_now("campaign-never-made")),
            refusal(&store.snapshot("campaign-never-made"))
        );
        // A campaign that isn't there is refused, never read as one with no history.
        let gone = "campaign-never-made";
        let refused = refusal(&store.snapshot(gone));
        assert!(refused.is_some());
        assert_eq!(refusal(&store.campaign_talk(gone)), refused);
        assert_eq!(refusal(&store.attempt_events(gone, "attempt")), refused);
        assert_eq!(refusal(&store.events_of_actions(gone, &[])), refused);
        assert_eq!(refusal(&store.results_committed_after(gone, 0)), refused);
        assert_eq!(refusal(&store.committed_action_ids(gone)), refused);
        assert_eq!(refusal(&store.actions_of(gone, &[])), refused);
        assert_eq!(refusal(&store.has_turn(gone, "turn")), refused);
        for id in &ids {
            campaigns += 1;
            let whole = store.snapshot(id).unwrap();
            let now = store.campaign_now(id).unwrap();
            assert_eq!(now.state, whole.state, "{name} {id}");
            let last = whole.events.iter().map(|event| event.sequence).max().unwrap_or(0);
            assert_eq!(now.last_event_sequence, last, "{name} {id}");
            let saved = player_action_origins(&whole);
            let mut asked: Vec<String> = Vec::new();
            let named = whole.actions.iter().map(|action| action.action_id.as_str());
            for action_id in named.chain(["action-never-made"]) {
                actions += 1;
                let of_action = |event: &&CanonicalEvent| event.action_id.as_deref() == Some(action_id);
                let commit = whole
                    .events
                    .iter()
                    .filter(of_action)
                    .filter(|event| event.event_type == CanonicalEventType::ActionCommitted)
                    .map(|event| event.sequence)
                    .max();
                assert_eq!(store.action_commit_sequence(id, action_id).unwrap(), commit.unwrap_or(0));
                let call: Vec<CanonicalEvent> = whole
                    .events
                    .iter()
                    .filter(of_action)
                    .filter(|event| {
                        matches!(
                            event.event_type,
                            CanonicalEventType::ToolCall | CanonicalEventType::ToolResult
                        )
                    })
                    .cloned()
                    .collect();
                assert_eq!(store.action_call_events(id, action_id).unwrap(), call, "{name} {action_id}");
                let origin = saved.iter().find(|(saved, _)| saved == action_id).map(|(_, origin)| origin);
                origins += usize::from(origin.is_some());
                let markers = store.player_action_markers(id, &[action_id], PLAYER_ACTION_ORIGIN).unwrap();
                let marked = markers.first().and_then(|marker| marker["origin"].as_object());
                assert_eq!(marked, origin, "{name} {action_id}");
                // The latest of the actions so far, asked for in any order.
                asked.insert(0, action_id.to_owned());
                let latest = whole.actions.iter().rev().find(|action| asked.contains(&action.action_id));
                assert_eq!(
                    store.latest_action(id, &asked).unwrap(),
                    latest.map(|action| action.action_id.clone())
                );
            }
            assert_eq!(store.latest_action(id, &[]).unwrap(), None);
            replies += the_parts_a_reply_reads(&store, id, &whole);
        }
    }
    assert!(campaigns >= 5, "{campaigns} campaigns read");
    assert!(actions >= 20, "{actions} actions read");
    assert!(origins >= 5, "{origins} actions had a saved origin");
    assert!(replies >= 5, "{replies} narration attempts had saved events");
}

/// Each part of the history a reply reads, against the complete snapshot. The number of narration
/// attempts with saved events.
fn the_parts_a_reply_reads(store: &AuthorityStore, id: &str, whole: &CampaignSnapshot) -> usize {
    let events = |wanted: &dyn Fn(&CanonicalEvent) -> bool| -> Vec<CanonicalEvent> {
        whole.events.iter().filter(|event| wanted(event)).cloned().collect()
    };
    let of_type = |event: &CanonicalEvent, kind: CanonicalEventType| event.event_type == kind;
    assert_eq!(store.campaign_talk(id).unwrap(), events(&|event| of_type(event, CanonicalEventType::Talk)));

    let mut attempts: BTreeSet<&str> =
        whole.events.iter().filter_map(|event| event.attempt_id.as_deref()).collect();
    let saved = attempts.len();
    attempts.insert("attempt-never-started");
    for attempt in attempts {
        let wanted = events(&|event| event.attempt_id.as_deref() == Some(attempt));
        assert_eq!(store.attempt_events(id, attempt).unwrap(), wanted, "{id} {attempt}");
    }

    let committed = events(&|event| of_type(event, CanonicalEventType::ActionCommitted));
    let wanted: Vec<String> = committed.iter().filter_map(|event| event.action_id.clone()).collect();
    assert_eq!(store.committed_action_ids(id).unwrap(), wanted, "{id}");
    let last = whole.events.last().map_or(0, |event| event.sequence);
    for after in [-1, 0].into_iter().chain(whole.events.iter().map(|event| event.sequence)).chain([last + 1])
    {
        let since: BTreeSet<&str> = committed
            .iter()
            .filter(|event| event.sequence > after)
            .filter_map(|event| event.action_id.as_deref())
            .collect();
        let wanted = events(&|event| {
            of_type(event, CanonicalEventType::ToolResult)
                && event.action_id.as_deref().is_some_and(|action| since.contains(action))
        });
        assert_eq!(store.results_committed_after(id, after).unwrap(), wanted, "{id} after {after}");
    }

    // One action, every other one asked for backwards with one never made, and none.
    let all: Vec<&str> = whole.actions.iter().map(|action| action.action_id.as_str()).collect();
    let mut some: Vec<&str> = all.iter().rev().step_by(2).copied().collect();
    some.push("action-never-made");
    for asked in all.iter().map(|action| vec![*action]).chain([some, all.clone(), Vec::new()]) {
        let named = |action: Option<&str>| action.is_some_and(|action| asked.contains(&action));
        let wanted = events(&|event| named(event.action_id.as_deref()));
        assert_eq!(store.events_of_actions(id, &asked).unwrap(), wanted, "{id} {asked:?}");
        let wanted: Vec<ActionRecord> =
            whole.actions.iter().filter(|action| named(Some(&action.action_id))).cloned().collect();
        assert_eq!(store.actions_of(id, &asked).unwrap(), wanted, "{id} {asked:?}");
    }

    for (turn, _) in &whole.turns {
        assert!(store.has_turn(id, turn).unwrap(), "{id} {turn}");
    }
    assert!(!store.has_turn(id, "turn-never-opened").unwrap(), "{id}");
    saved
}
