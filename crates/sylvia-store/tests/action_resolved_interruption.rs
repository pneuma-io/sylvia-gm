//! A Retry's interruption resolved by its action's event reopens (an intended difference,
//! `docs/rust-port/differences.md`).
//!
//! `resolve_interruption` accepts an event of the interruption's `last_action_id`, which is how
//! a Retry that ends without TALK is resolved. 0.4.1's startup verifier then refused the
//! database ("Saved campaign records failed an integrity check"). The `story` seed (the
//! `stored_authority` vectors' base) has one action, `action-1`, in `turn-2`: its events are
//! sequences 3 to 8, and the two TALK events 1 and 2 belong to attempts `att-1` and `att-2`.

mod common;

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_store::AuthorityStore;

/// The story seed with one interruption row added.
fn profile(name: &str, interruption: &str) -> PathBuf {
    let mut bytes = Vec::new();
    let seed = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/session_pages/seed.sqlite3.gz");
    GzDecoder::new(std::fs::File::open(seed).unwrap()).read_to_end(&mut bytes).unwrap();
    let database = common::work_folder(&format!("action-resolved-{name}")).join("authority.sqlite3");
    std::fs::write(&database, bytes).unwrap();
    let connection = rusqlite::Connection::open(&database).unwrap();
    // As the `stored_authority` vectors write their rows.
    connection.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON").unwrap();
    connection
        .execute_batch(&format!(
            "INSERT INTO narration_interruptions VALUES ('campaign-story', {interruption})"
        ))
        .unwrap();
    database
}

/// Whether the owner opens the profile; a refusal must be the integrity check's.
fn opens(database: &Path) -> bool {
    match AuthorityStore::open_for_application_owner(database, None) {
        Ok(mut store) => {
            store.close();
            true
        }
        Err(error) => {
            assert_eq!(error.at_startup().message, "Saved campaign records failed an integrity check");
            false
        }
    }
}

#[test]
fn an_interruption_resolved_by_its_action_reopens() {
    // The Retry `att-9` saved no events; the last action event resolves it. Any of the action's
    // events is accepted, as `resolve_interruption` accepts any.
    for sequence in [8, 3] {
        let database = profile(
            &format!("last-{sequence}"),
            &format!("'int-1', 'turn-2', 'action-1', 'att-2', 'resolved', 'att-9', {sequence}"),
        );
        assert!(opens(&database), "resolved on action-1's event {sequence}");
    }
    // A Retry whose own TALK was saved before it ended at a choice.
    let database =
        profile("with-retry-talk", "'int-1', 'turn-2', 'action-1', 'att-1', 'resolved', 'att-2', 8");
    assert!(opens(&database), "resolved on the action after the Retry's own TALK");
}

#[test]
fn other_resolutions_are_still_refused() {
    // An action event without a last action (as the `interruption_resolved_on_action_event`
    // vector), and a TALK event that is not the Retry's.
    for (name, row) in [
        ("no-last-action", "'int-1', 'turn-2', NULL, 'att-1', 'resolved', 'att-9', 8"),
        ("other-talk", "'int-1', 'turn-2', 'action-1', 'att-1', 'resolved', 'att-9', 2"),
    ] {
        assert!(!opens(&profile(name, row)), "{name}");
    }
}
