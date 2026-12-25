//! A labelled entry (something that happened to the campaign outside play) in a session's saved
//! history: it needs no turn to be possible, and the same entry sent twice is saved once.

mod common;

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::Path;
use sylvia_base::hash::sha256_hex;
use sylvia_base::{json, Json, JsonMap};
use sylvia_domain::authority::WriterRole;
use sylvia_domain::session::{
    LabelledEntry, LabelledEntryContent, SessionMessageKind, SessionRecord, SessionRecordFields,
    SessionStatus,
};
use sylvia_store::labelled_entries::SessionEntry;
use sylvia_store::lifecycle::LifecycleCommit;
use sylvia_store::{AuthorityStore, StoreError};

/// A store with a campaign, and its Game Master's session `gm`.
fn store(name: &str) -> AuthorityStore {
    let database = common::work_folder(name).join("authority.sqlite3");
    let seed = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/sessions/seed.sqlite3.gz");
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(seed).unwrap()).read_to_end(&mut bytes).unwrap();
    std::fs::write(&database, bytes).unwrap();
    let store = AuthorityStore::open_for_application_owner(&database, None).unwrap();
    let session = SessionRecord::new(SessionRecordFields {
        session_id: "gm".into(),
        campaign_id: Some("campaign-sessions".into()),
        role: WriterRole::Dm,
        provider_id: "stand-in".into(),
        model_id: "stand-in".into(),
        status: SessionStatus::Active,
        parent_session_id: None,
        selected_skill: None,
        scope: Default::default(),
        reasoning_effort: None,
        reasoning_effort_once: None,
    });
    store.create_agent_session(&session.unwrap()).unwrap();
    store
}

fn repair(summary: &str) -> LabelledEntryContent {
    LabelledEntryContent::new(LabelledEntry::BuilderRepair {
        summary: summary.into(),
        backup_id: "backup-1".into(),
        changed_files: vec!["runtime/ruleset.yaml".into()],
    })
}

#[test]
fn a_stopped_session_takes_a_labelled_entry_and_nothing_else_new() {
    let store = store("labelled-entry-stopped");
    store.update_agent_session_status("gm", SessionStatus::Stopped).unwrap();
    let content = repair("unlocked the vault");
    let entry = SessionEntry { session_id: "gm", message_id: "repair-1", entry: &content };
    let saved = store.append_labelled_entry(&entry).unwrap();
    assert_eq!(saved.kind(), SessionMessageKind::Evidence);
    // The same entry again is the same entry; other words under its identity are refused.
    assert_eq!(store.append_labelled_entry(&entry).unwrap().sequence(), saved.sequence());
    let other = repair("something else");
    assert!(store.append_labelled_entry(&SessionEntry { entry: &other, ..entry }).is_err());

    let context = store.session_context("gm").unwrap();
    assert_eq!(context.session.fields().status, SessionStatus::Stopped, "the session stays stopped");
    let entries: Vec<_> =
        context.messages.iter().filter_map(|message| LabelledEntryContent::read(message.content())).collect();
    assert_eq!(entries, [content]);

    assert!(play(&store).unwrap_err().to_string().contains("not active"));
}

/// A message of play, not of what happened outside it.
fn play(store: &AuthorityStore) -> Result<(), StoreError> {
    let Json::Object(note) = serde_json::json!({"kind": "tool_note", "text": "x"}) else { unreachable!() };
    store.append_agent_message("gm", "note-1", SessionMessageKind::Evidence, &note, None).map(drop)
}

/// The campaign archived or deleted, as the player's own command does it.
fn put_away(store: &AuthorityStore, kind: &str, session: Option<&str>) {
    let mut payload = JsonMap::new();
    payload.insert("operation_id".into(), kind.into());
    payload.insert("operation_kind".into(), kind.into());
    payload.insert("campaign_id".into(), "campaign-sessions".into());
    if kind == "archive_campaign" {
        payload.insert("designated_session_id".into(), session.into());
    }
    let sha256 = sha256_hex(json::canonical_bytes(&Json::Object(payload.clone())));
    let revision = store.snapshot("campaign-sessions").unwrap().state.revision;
    let commit = LifecycleCommit {
        operation_id: kind,
        operation_kind: kind,
        semantic_payload: &payload,
        payload_sha256: &sha256,
        campaign_id: "campaign-sessions",
        expected_revision: revision,
        display_name: None,
        designated_session_id: session,
    };
    store.commit_lifecycle_operation(&commit).unwrap();
}

#[test]
fn an_archived_campaign_takes_a_labelled_entry_and_a_deleted_one_does_not() {
    let store = store("labelled-entry-archived");
    put_away(&store, "archive_campaign", Some("gm"));
    let content = repair("unlocked the vault");
    let entry = SessionEntry { session_id: "gm", message_id: "repair-1", entry: &content };
    store.append_labelled_entry(&entry).unwrap();
    assert!(play(&store).unwrap_err().to_string().contains("lifecycle"), "play still can't be written");

    put_away(&store, "trash_campaign", None);
    let later = SessionEntry { message_id: "repair-2", ..entry };
    assert!(store.append_labelled_entry(&later).unwrap_err().to_string().contains("lifecycle"));
    let kept = store.session_context("gm").unwrap().messages;
    assert_eq!(kept.iter().filter(|message| message.message_id().starts_with("repair")).count(), 1);
}
