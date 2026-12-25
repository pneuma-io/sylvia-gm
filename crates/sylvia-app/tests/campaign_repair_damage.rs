//! A repair started from a campaign that is really damaged (`docs/design/campaign-repair.md`
//! section 4): the saved rows are damaged before anything else touches them, in a way the ordinary
//! export refuses, and the player can still start, see what is wrong, cancel, or apply. The
//! campaign is the archive validation vectors' `story_exported`, recovered into a fresh store.

use flate2::read::GzDecoder;
use rusqlite::Connection;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::campaign_repair::{check_repair_folder, file_sha256, repair_changes, RepairCheck};
use sylvia_app::campaign_repair_apply::{
    apply_campaign_repair, cancel_campaign_repair, write_proposal, CancelOutcome, RepairProposal,
};
use sylvia_app::campaign_repair_sessions::{
    check_scratch, is_repairing, repair_folder, start_campaign_repair, workspace, RepairEntry, RepairRecord,
    ORIGINAL, PRIVATE_RECORDS,
};
use sylvia_domain::package_archive::zipfile::ZipArchive;
use sylvia_domain::session::SessionMessageKind;
use sylvia_store::exact_export::UNREADABLE_MEMBER;
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

fn story_archive() -> Vec<u8> {
    let vectors =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../sylvia-store/tests/vectors/archive_validation");
    let record: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("validation_runs.json")).unwrap())
            .unwrap();
    let mut data = Vec::new();
    GzDecoder::new(std::fs::File::open(vectors.join("archives.bin.gz")).unwrap())
        .read_to_end(&mut data)
        .unwrap();
    let case =
        record["cases"].as_array().unwrap().iter().find(|case| case["name"] == "story_exported").unwrap();
    let (offset, length) =
        (case["offset"].as_u64().unwrap() as usize, case["length"].as_u64().unwrap() as usize);
    data[offset..offset + length].to_vec()
}

/// A profile holding the undamaged story campaign.
struct Profile {
    root: PathBuf,
    store: Option<(StoreHandle, StoreThread)>,
    campaign_id: String,
}

impl Profile {
    async fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("repair-damage").join(name);
        if root.exists() {
            std::fs::remove_dir_all(&root).unwrap();
        }
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("story.sylvia-gm-campaign");
        std::fs::write(&source, story_archive()).unwrap();
        let database = root.join("authority.sqlite3");
        let (store, thread) =
            StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
        let campaign_id =
            sylvia_app::authority::portable::recover_campaign(&store, "recovery-story", &source)
                .await
                .unwrap()
                .campaign_id;
        Self { root, store: Some((store, thread)), campaign_id }
    }

    fn store(&self) -> &StoreHandle {
        &self.store.as_ref().unwrap().0
    }

    /// Close Sylvia and start her again, as the application starts.
    fn restart(&mut self) {
        let (store, thread) = self.store.take().unwrap();
        drop(store);
        thread.join();
        let database = self.root.join("authority.sqlite3");
        self.store = Some(
            StoreHandle::spawn(move || AuthorityStore::open_setting_damaged_aside(&database, None)).unwrap(),
        );
    }

    /// The campaigns Sylvia put to one side.
    fn set_aside(&self) -> Vec<String> {
        let set_aside = self.store().damage().set_aside();
        set_aside.campaigns().iter().map(|damaged| damaged.campaign_id.clone()).collect()
    }

    fn database(&self) -> Connection {
        Connection::open(self.root.join("authority.sqlite3")).unwrap()
    }

    /// A saved chat message: its session, its id and its content's bytes.
    fn message(&self, message_id: Option<&str>) -> (String, String, Vec<u8>) {
        self.database()
            .query_row(
                "SELECT m.session_id, m.message_id, CAST(m.content_json AS BLOB) FROM agent_session_messages m \
                 JOIN agent_sessions s ON s.session_id = m.session_id \
                 WHERE s.campaign_id = ?1 AND (?2 IS NULL OR m.message_id = ?2) \
                 ORDER BY m.session_id, m.sequence LIMIT 1",
                rusqlite::params![self.campaign_id, message_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap()
    }

    /// Save `content`'s bytes as the message's text, whatever they are.
    fn damage_message(&self, message_id: &str, content: &[u8]) {
        let changed = self
            .database()
            .execute(
                "UPDATE agent_session_messages SET content_json = CAST(?1 AS TEXT) WHERE message_id = ?2",
                rusqlite::params![content, message_id],
            )
            .unwrap();
        assert_eq!(changed, 1);
    }

    /// The ordinary export refuses the campaign, so a repair that used it couldn't start.
    async fn assert_ordinary_export_refuses(&self) {
        let target = self.root.join("ordinary.sylvia-gm-campaign");
        sylvia_app::authority::portable::export_campaign(
            self.store(),
            "operation-export",
            &self.campaign_id,
            &target,
            true,
        )
        .await
        .unwrap_err();
    }

    async fn start(&self) -> RepairRecord {
        start_campaign_repair(
            self.store(),
            &self.root,
            &self.campaign_id,
            RepairEntry::OpenFailed,
            "operation-repair",
            "fixture",
            "model",
        )
        .await
        .unwrap()
    }

    fn folder(&self, record: &RepairRecord) -> PathBuf {
        repair_folder(&self.root, &self.campaign_id, &record.repair_id)
    }

    async fn check(&self, record: &RepairRecord) -> RepairCheck {
        let folder = self.folder(record);
        check_repair_folder(
            &workspace(&self.root, &record.session_id),
            &folder.join(ORIGINAL),
            &folder.join(PRIVATE_RECORDS),
            &check_scratch(&self.root, &record.repair_id, "chat"),
            None,
        )
        .await
        .unwrap()
    }

    /// Write `content` as the message's saved content in the repair copy, as Builder would.
    fn mend_message(&self, record: &RepairRecord, message_id: &str, content: &str) {
        let path =
            workspace(&self.root, &record.session_id).join("authority").join("agent_session_messages.jsonl");
        let mut mended = 0;
        let lines: Vec<String> = std::fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(|line| {
                let mut value: serde_json::Value = serde_json::from_str(line).unwrap();
                if value["row"]["message_id"] != message_id {
                    return line.to_owned();
                }
                value["row"]["content_json"] = content.into();
                mended += 1;
                value.to_string()
            })
            .collect();
        assert_eq!(mended, 1);
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
    }

    async fn propose_and_apply(&self, record: &RepairRecord) {
        let check = self.check(record).await;
        assert!(check.passes(), "{check:#?}");
        let proposal =
            RepairProposal { summary: "Mended".into(), archive_sha256: check.archive_sha256.unwrap() };
        write_proposal(&self.folder(record), &proposal).unwrap();
        apply_campaign_repair(self.store(), &self.root, &self.campaign_id).await.unwrap();
        assert!(!is_repairing(&self.root, &self.campaign_id));
        let original = self.folder(record).join(ORIGINAL);
        assert_eq!(file_sha256(&original).unwrap(), record.original_sha256, "the backup is untouched");
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        if let Some((store, thread)) = self.store.take() {
            drop(store);
            thread.join();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn archive_member(archive: &Path, name: &str) -> Option<Vec<u8>> {
    let file = std::fs::File::open(archive).unwrap();
    let zip = ZipArchive::open_file(&file).unwrap();
    let info = zip.infos().iter().find(|info| info.filename == name)?;
    let mut data = Vec::new();
    let read = zip.read_chunks(info, 65_536, |chunk| {
        data.extend_from_slice(chunk);
        Ok::<(), std::io::Error>(())
    });
    assert!(read.is_ok(), "{name} reads");
    Some(data)
}

/// Every file under `folder`, read whole.
fn folder_bytes(folder: &Path) -> Vec<u8> {
    let mut data = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        data.extend(if path.is_dir() { folder_bytes(&path) } else { std::fs::read(&path).unwrap() });
    }
    data
}

fn contains(data: &[u8], text: &str) -> bool {
    data.windows(text.len()).any(|window| window == text.as_bytes())
}

/// Damage a saved message with `bytes`, then start, see it named, cancel, start again, mend, apply.
async fn a_damaged_message_is_repaired(name: &str, bytes: &[u8], unreadable: bool) {
    let profile = Profile::new(name).await;
    let (_, message_id, healthy) = profile.message(None);
    profile.damage_message(&message_id, bytes);
    profile.assert_ordinary_export_refuses().await;

    let record = profile.start().await;
    assert!(is_repairing(&profile.root, &profile.campaign_id));
    let original = profile.folder(&record).join(ORIGINAL);
    assert_eq!(archive_member(&original, UNREADABLE_MEMBER).is_some(), unreadable);
    let check = profile.check(&record).await;
    assert!(!check.passes());

    let outcome = cancel_campaign_repair(profile.store(), &profile.root, &profile.campaign_id).await.unwrap();
    assert!(matches!(outcome, CancelOutcome::Cancelled(_)), "{outcome:?}");
    assert!(!is_repairing(&profile.root, &profile.campaign_id));
    assert_eq!(profile.message(Some(&message_id)).2, bytes, "cancelling leaves the campaign as it was");

    let record = start_campaign_repair(
        profile.store(),
        &profile.root,
        &profile.campaign_id,
        RepairEntry::OpenFailed,
        "operation-repair-again",
        "fixture",
        "model",
    )
    .await
    .unwrap();
    let healthy = String::from_utf8(healthy).unwrap();
    profile.mend_message(&record, &message_id, &healthy);
    profile.propose_and_apply(&record).await;
    assert_eq!(profile.message(Some(&message_id)).2, healthy.as_bytes());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_cut_off_in_the_middle() {
    a_damaged_message_is_repaired("cut-off", br#"{"text": "The door op"#, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_whose_bytes_are_not_text() {
    a_damaged_message_is_repaired("not-text", b"{\"text\": \"\xff\xfe\"}", true).await;
}

/// Sylvia starts without the damaged campaign, which is repaired from there: applying it brings the
/// campaign back without a restart, and it opens at every start after. The profile holds none of
/// what the campaign was made from (its Plan and characters in the library), as after a player
/// deleted them; the campaign has its own copies, so nothing of the repair asks for them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_put_to_one_side_at_start_up_is_repaired() {
    let mut profile = Profile::new("start-up").await;
    let (_, message_id, healthy) = profile.message(None);
    profile.damage_message(&message_id, b"{\"text\": ");
    profile.restart();
    let campaign_id = profile.campaign_id.clone();
    assert_eq!(profile.set_aside(), std::slice::from_ref(&campaign_id));

    // Cancelling leaves it damaged and to one side.
    let record = profile.start().await;
    assert!(!profile.check(&record).await.passes());
    cancel_campaign_repair(profile.store(), &profile.root, &campaign_id).await.unwrap();
    assert_eq!(profile.set_aside(), std::slice::from_ref(&campaign_id));

    // A repair open over a restart goes on.
    let record = start_campaign_repair(
        profile.store(),
        &profile.root,
        &campaign_id,
        RepairEntry::OpenFailed,
        "operation-repair-again",
        "fixture",
        "model",
    )
    .await
    .unwrap();
    profile.mend_message(&record, &message_id, std::str::from_utf8(&healthy).unwrap());
    profile.restart();
    assert!(is_repairing(&profile.root, &campaign_id));
    assert_eq!(profile.set_aside(), std::slice::from_ref(&campaign_id));
    profile.propose_and_apply(&record).await;
    assert!(profile.set_aside().is_empty());
    sylvia_app::authority::snapshots::snapshot(profile.store(), &campaign_id).await.unwrap();
    profile.restart();
    assert!(profile.set_aside().is_empty());
    sylvia_app::authority::snapshots::snapshot(profile.store(), &campaign_id).await.unwrap();
}

/// An archived campaign can be repaired too: it stays archived, with the repair in its history.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_damaged_archived_campaign_is_repaired_and_stays_archived() {
    let profile = Profile::new("archived").await;
    let revision: i64 = profile
        .database()
        .query_row("SELECT revision FROM campaigns WHERE campaign_id = ?", [&profile.campaign_id], |row| {
            row.get(0)
        })
        .unwrap();
    sylvia_app::authority::lifecycle::archive_campaign(
        profile.store(),
        "operation-archive",
        &profile.campaign_id,
        revision,
        None,
    )
    .await
    .unwrap();
    let (_, message_id, healthy) = profile.message(None);
    profile.damage_message(&message_id, b"{\"text\": ");

    let record = profile.start().await;
    profile.mend_message(&record, &message_id, std::str::from_utf8(&healthy).unwrap());
    profile.propose_and_apply(&record).await;
    assert_eq!(profile.message(Some(&message_id)).2, healthy);
    let (lifecycle, entries): (String, i64) = profile
        .database()
        .query_row(
            "SELECT c.lifecycle, (SELECT COUNT(*) FROM agent_session_messages m WHERE m.message_id = ?2) \
             FROM campaigns c WHERE c.campaign_id = ?1",
            [&profile.campaign_id, &format!("{}-history", record.repair_id)],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((lifecycle.as_str(), entries), ("archived", 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_package_file_is_named_and_cancelling_changes_nothing() {
    let profile = Profile::new("missing-file").await;
    let blob: String = profile
        .database()
        .query_row(
            "SELECT f.blob_sha256 FROM package_manifest_files f JOIN package_blobs b \
             ON b.blob_sha256 = f.blob_sha256 JOIN campaign_lock_memberships l \
             ON l.package_id = f.package_id AND l.version = f.version AND l.content_sha256 = f.content_sha256 \
             JOIN campaign_locks c ON c.lock_id = l.lock_id \
             WHERE c.campaign_id = ? AND b.byte_count > 0 LIMIT 1",
            [&profile.campaign_id],
            |row| row.get(0),
        )
        .unwrap();
    let database = profile.database();
    let removed = database.execute("DELETE FROM package_blob_chunks WHERE blob_sha256 = ?", [&blob]).unwrap();
    assert!(removed > 0);
    drop(database);
    profile.assert_ordinary_export_refuses().await;

    let record = profile.start().await;
    let check = profile.check(&record).await;
    assert!(check.problems.iter().any(|problem| problem.message.contains(&blob)), "{check:#?}");
    cancel_campaign_repair(profile.store(), &profile.root, &profile.campaign_id).await.unwrap();
    assert!(!is_repairing(&profile.root, &profile.campaign_id));
    assert!(!profile.folder(&record).exists());
}

/// The GM's own provider records stay out of Builder's folder, which another provider may read,
/// and the repaired campaign still has them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_gms_own_records_are_kept_and_never_shown_to_builder() {
    const SECRET: &str = "native-record-only-the-gm-may-read";
    let profile = Profile::new("withheld").await;
    let (session_id, message_id, healthy) = profile.message(None);
    let content = serde_json::json!({"kind": "gm_native_records", "records": [SECRET]});
    let content = serde_json::from_value(content).unwrap();
    profile
        .store()
        .append_agent_message(&session_id, "native-records", SessionMessageKind::Evidence, &content)
        .await
        .unwrap();
    let saved = profile.message(Some("native-records")).2;
    assert!(contains(&saved, SECRET));
    profile.damage_message(&message_id, b"{\"text\": ");

    let record = profile.start().await;
    let folder = profile.folder(&record);
    let copy = workspace(&profile.root, &record.session_id);
    assert!(contains(&archive_member(&folder.join(ORIGINAL), "authority.jsonl").unwrap(), SECRET));
    assert!(!contains(&folder_bytes(&copy), SECRET), "Builder's folder holds the GM's own records");

    profile.mend_message(&record, &message_id, std::str::from_utf8(&healthy).unwrap());
    let changes = repair_changes(&folder.join(ORIGINAL), &copy, &folder.join(PRIVATE_RECORDS)).unwrap();
    assert_eq!(changes.rows.len(), 1, "only the mended message is a change: {changes:?}");
    profile.propose_and_apply(&record).await;
    assert_eq!(profile.message(Some("native-records")).2, saved);
}

/// The campaign's own row is what is damaged: its revision or its status reads as nothing Sylvia
/// knows. The repair starts, cancels and applies, and the campaign goes on from where it was.
async fn a_damaged_campaign_row_is_repaired(name: &str, column: &str, damaged: &str) {
    let profile = Profile::new(name).await;
    let read = |column: &str| -> String {
        let query = format!("SELECT CAST({column} AS TEXT) FROM campaigns WHERE campaign_id = ?");
        profile.database().query_row(&query, [&profile.campaign_id], |row| row.get(0)).unwrap()
    };
    let (healthy, revision) = (read(column), read("revision").parse::<i64>().unwrap());
    {
        let database = profile.database();
        // Sylvia never saves such a value; a damaged file can hold one.
        database.execute_batch("PRAGMA ignore_check_constraints = ON").unwrap();
        let query = format!("UPDATE campaigns SET {column} = ?1 WHERE campaign_id = ?2");
        assert_eq!(database.execute(&query, [damaged, &profile.campaign_id]).unwrap(), 1);
    }
    profile.assert_ordinary_export_refuses().await;

    let record = profile.start().await;
    assert_eq!(record.captured_revision, revision, "the newest recorded revision stands in for a lost one");
    let check = profile.check(&record).await;
    assert!(!check.passes());
    let outcome = cancel_campaign_repair(profile.store(), &profile.root, &profile.campaign_id).await.unwrap();
    assert!(matches!(outcome, CancelOutcome::Cancelled(_)), "{outcome:?}");
    assert_eq!(read(column), damaged, "cancelling leaves the campaign as it was");

    let record = start_campaign_repair(
        profile.store(),
        &profile.root,
        &profile.campaign_id,
        RepairEntry::OpenFailed,
        "operation-repair-again",
        "fixture",
        "model",
    )
    .await
    .unwrap();
    let path = workspace(&profile.root, &record.session_id).join("authority").join("campaigns.jsonl");
    let mut row: serde_json::Value =
        serde_json::from_str(std::fs::read_to_string(&path).unwrap().trim_end()).unwrap();
    assert_eq!(row["row"][column], damaged);
    row["row"][column] =
        if column == "revision" { serde_json::json!(revision) } else { healthy.as_str().into() };
    std::fs::write(&path, row.to_string() + "\n").unwrap();
    profile.propose_and_apply(&record).await;
    assert_eq!(read("revision").parse::<i64>().unwrap(), revision + 1);
    if column != "revision" {
        assert_eq!(read(column), healthy);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_whose_revision_is_lost() {
    a_damaged_campaign_row_is_repaired("revision", "revision", "eight").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_whose_status_is_lost() {
    a_damaged_campaign_row_is_repaired("lifecycle", "lifecycle", "act").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_whose_writer_is_lost() {
    a_damaged_campaign_row_is_repaired("writer", "writer", "d").await;
}

/// A damaged request journal is the GM's own, so Builder is never shown it. The repaired campaign
/// goes on without it, and the change list says that message changed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_damaged_journal_is_left_out_and_never_shown_to_builder() {
    const SECRET: &str = "journal-only-the-gm-may-read";
    let profile = Profile::new("journal").await;
    let (session_id, _, _) = profile.message(None);
    let content = serde_json::json!({"kind": "gm_wire_journal", "entries": [SECRET]});
    let content = serde_json::from_value(content).unwrap();
    profile
        .store()
        .append_agent_message(&session_id, "journal", SessionMessageKind::Evidence, &content)
        .await
        .unwrap();
    let mut cut = profile.message(Some("journal")).2;
    // Cut off before its kind, which is saved after its entries.
    let end =
        cut.windows(SECRET.len()).position(|window| window == SECRET.as_bytes()).unwrap() + SECRET.len();
    cut.truncate(end);
    profile.damage_message("journal", &cut);
    profile.assert_ordinary_export_refuses().await;

    let record = profile.start().await;
    let folder = profile.folder(&record);
    let copy = workspace(&profile.root, &record.session_id);
    assert!(contains(&archive_member(&folder.join(ORIGINAL), "authority.jsonl").unwrap(), SECRET));
    assert!(!contains(&folder_bytes(&copy), SECRET), "Builder's folder holds the GM's journal");
    let changes = repair_changes(&folder.join(ORIGINAL), &copy, &folder.join(PRIVATE_RECORDS)).unwrap();
    assert_eq!(changes.rows.len(), 1, "{changes:?}");
    assert_eq!(changes.rows[0].table, "agent_session_messages");
    profile.propose_and_apply(&record).await;
    let saved: serde_json::Value = serde_json::from_slice(&profile.message(Some("journal")).2).unwrap();
    assert_eq!(saved, serde_json::json!({"kind": "gm_wire_journal", "omitted_from_export": true}));
}
