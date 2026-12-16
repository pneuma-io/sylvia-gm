//! `campaign_events_after` against the complete snapshot it stands in for when a narration attempt
//! is presented (#1012). In recorded databases with canonical history, every campaign (and one that
//! does not exist) is read after every sequence from before its first event to past its last: the
//! read must be the snapshot's head with the snapshot's events after that sequence, or refuse as
//! the snapshot does.

use flate2::read::GzDecoder;
use rusqlite::Connection;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_domain::authority::{CampaignHead, CanonicalEvent};
use sylvia_store::AuthorityStore;

const DATABASES: [&str; 7] = [
    "card_action/final",
    "sequence_owner/final",
    "recovery/fresh",
    "guided/ruleset_runs",
    "narration_retry/final",
    "player_reads/mismatch",
    "session_operation/final",
];

fn database(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/vectors/{name}.sqlite3.gz"));
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(&path).unwrap()).read_to_end(&mut bytes).unwrap();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("sylvia-app")
        .join(format!("campaign-events-after-{}", name.replace('/', "-")));
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("authority.sqlite3");
    std::fs::write(&file, bytes).unwrap();
    file
}

#[test]
fn campaign_events_after_matches_the_snapshot() {
    let (mut reads, mut events_read) = (0, 0);
    for name in DATABASES {
        let file = database(name);
        let mut campaign_ids: Vec<String> = {
            let connection = Connection::open(&file).unwrap();
            let mut statement =
                connection.prepare("SELECT campaign_id FROM campaigns ORDER BY campaign_id").unwrap();
            statement.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
        };
        campaign_ids.push("campaign-never-recorded".to_owned());
        let store = AuthorityStore::open_for_application_owner(&file, None).unwrap();
        for campaign_id in &campaign_ids {
            let full = store.snapshot(campaign_id);
            let Ok(full) = full else {
                let refused = store.campaign_events_after(campaign_id, 0);
                assert_eq!(
                    refused.err().map(|error| error.to_string()),
                    full.err().map(|error| error.to_string()),
                    "{name} {campaign_id}"
                );
                continue;
            };
            let last = full.events.last().map_or(0, |event| event.sequence);
            for after in -1..=last + 1 {
                reads += 1;
                let wanted: Vec<CanonicalEvent> =
                    full.events.iter().filter(|event| event.sequence > after).cloned().collect();
                events_read += wanted.len();
                let read = store.campaign_events_after(campaign_id, after).unwrap();
                assert_eq!(
                    read,
                    (CampaignHead::from(full.clone()), wanted),
                    "{name} {campaign_id} after {after}"
                );
            }
        }
    }
    assert!(reads >= 50, "{reads} reads");
    assert!(events_read >= 200, "{events_read} events read");
}
