//! Stop Session and Resume Session after a crash during a Retry leave data that opens
//! (`docs/rust-port/differences/a-campaign-opens-after-a-crash-during-retry.md`).
//!
//! Resume Session moves a stopped attempt to the campaign's open turn. The Retry reserved for it
//! may already have spoken on the turn before, and the integrity check at the start wants a
//! Retry's events on its interruption's turn. The `story` seed (the `stored_authority` vectors'
//! base) has the GM session `dm-1` on the open turn `turn-2`, where attempt `att-2` spoke last.

mod common;

use flate2::read::GzDecoder;
use rusqlite::Connection;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_domain::authority::{NarrationInterruption, ProseChannel};
use sylvia_domain::session::SessionStatus;
use sylvia_store::interruptions::NarrationSegment;
use sylvia_store::AuthorityStore;

const CAMPAIGN: &str = "campaign-story";
const SAID: &str = "The tide draws back, and";

fn story(name: &str) -> PathBuf {
    let mut bytes = Vec::new();
    let seed = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/session_pages/seed.sqlite3.gz");
    GzDecoder::new(std::fs::File::open(seed).unwrap()).read_to_end(&mut bytes).unwrap();
    let database = common::work_folder(&format!("resume-after-crash-{name}")).join("authority.sqlite3");
    std::fs::write(&database, bytes).unwrap();
    database
}

/// A start of Sylvia: the whole integrity check runs.
fn open(database: &Path) -> AuthorityStore {
    AuthorityStore::open_for_application_owner(database, None)
        .unwrap_or_else(|error| panic!("Sylvia does not open: {}", error.at_startup().message))
}

fn segment(attempt: &str, turn: &str, text: &str) -> NarrationSegment {
    NarrationSegment {
        campaign_id: CAMPAIGN.into(),
        turn_id: turn.into(),
        attempt_id: attempt.into(),
        ordinal: 0,
        channel: ProseChannel::Talk,
        text: text.into(),
        response_blocks: None,
    }
}

/// A Retry that said something and ended without an answer: what a crash leaves.
fn crash_during_a_retry(database: &Path) {
    let mut store = open(database);
    store.record_interruption(CAMPAIGN, "int-1", "turn-2", None, "att-2").unwrap();
    store.reserve_retry(CAMPAIGN, "int-1", "retry-1").unwrap();
    store.append_narration_segment(&segment("retry-1", "turn-2", SAID)).unwrap();
    store.close();
}

/// Stop Session, then Resume Session.
fn stop_and_resume(store: &AuthorityStore) {
    store.stop_turn(CAMPAIGN, "turn-2").unwrap();
    store.update_agent_session_status("dm-1", SessionStatus::Stopped).unwrap();
    store.resume_agent_session("dm-1").unwrap();
}

fn interruption(store: &AuthorityStore) -> NarrationInterruption {
    store.interruption(CAMPAIGN, "int-1").unwrap()
}

/// What the story says, by attempt.
fn said_by(database: &Path, attempt: &str) -> Vec<String> {
    let connection = Connection::open(database).unwrap();
    let mut statement = connection
        .prepare(
            "SELECT json_extract(safe_payload_json, '$.text') FROM canonical_events \
             WHERE attempt_id = ? ORDER BY sequence",
        )
        .unwrap();
    let said = statement.query_map([attempt], |row| row.get(0)).unwrap();
    said.collect::<Result<_, _>>().unwrap()
}

/// The next Retry answers on the campaign's open turn, and the story opens with it.
fn retry_answers(database: &Path) {
    let mut store = open(database);
    let resumed = interruption(&store);
    assert!(resumed.retryable, "the stopped turn can still be retried");
    assert_eq!(resumed.failed_attempt_id, "att-2");
    assert_eq!(resumed.resolving_retry_id, None, "the ended Retry no longer holds it");
    assert_ne!(resumed.turn_id, "turn-2", "it goes on on the open turn");
    store.reserve_retry(CAMPAIGN, "int-1", "retry-2").unwrap();
    store
        .append_retry_resolution("int-1", &segment("retry-2", &resumed.turn_id, "The bell answers."))
        .unwrap();
    store.close();
    let mut store = open(database);
    assert!(!interruption(&store).retryable);
    store.close();
    assert_eq!(said_by(database, "retry-1"), [SAID], "what the ended Retry said stays in the story");
    assert_eq!(said_by(database, "retry-2"), ["The bell answers."]);
}

#[test]
fn stop_and_resume_after_a_crash_during_a_retry_opens_again() {
    let database = story("stop-and-resume");
    crash_during_a_retry(&database);
    let mut store = open(&database);
    stop_and_resume(&store);
    store.close();
    retry_answers(&database);
}

#[test]
fn data_saved_before_the_repair_opens() {
    let database = story("saved-before");
    crash_during_a_retry(&database);
    let mut store = open(&database);
    stop_and_resume(&store);
    store.close();
    // As Resume Session saved it: moved, with its Retry still named.
    let connection = Connection::open(&database).unwrap();
    connection.execute("UPDATE narration_interruptions SET resolving_retry_id = 'retry-1'", []).unwrap();
    connection.close().unwrap();
    retry_answers(&database);
}

#[test]
fn a_retry_that_was_not_moved_keeps_its_name() {
    let database = story("not-moved");
    crash_during_a_retry(&database);
    let mut store = open(&database);
    assert_eq!(interruption(&store).resolving_retry_id.as_deref(), Some("retry-1"));
    store.close();
}

#[test]
fn a_moved_attempt_does_not_go_on_under_its_own_name() {
    let database = story("own-name");
    let mut store = open(&database);
    store.record_interruption(CAMPAIGN, "int-1", "turn-2", None, "att-2").unwrap();
    stop_and_resume(&store);
    let refused = store.reserve_retry(CAMPAIGN, "int-1", "att-2").unwrap_err().rejection().unwrap();
    assert_eq!(refused.message, "Retry identity already belongs to another narration attempt");
    store.close();
    open(&database).close();
}
