//! The versions a campaign's repairs keep (`docs/design/campaign-repair.md` section 4, "Restoring the
//! original"): listed with whether each can be put back, put back, repaired again and deleted. A
//! restore cut short anywhere leaves the campaign as it was or fully restored. The campaign is the
//! archive validation vectors' `story_exported`, recovered into a fresh store.

use flate2::read::GzDecoder;
use rusqlite::Connection;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::campaign_repair::file_sha256;
use sylvia_app::campaign_repair_apply::{
    apply_campaign_repair, cancel_campaign_repair, finish_applied_repairs, write_proposal, CancelOutcome,
    RepairProposal,
};
use sylvia_app::campaign_repair_backups::{
    delete_backup, list_backups, restore_backup, restore_backup_until, Backup, BackupState, ReplacedBy,
    RestoreStep, DAMAGED,
};
use sylvia_app::campaign_repair_sessions::{
    check_open_repair, check_scratch, is_repairing, repair_folder, start_campaign_repair, workspace,
    RepairEntry, RepairRecord, CURRENT, ORIGINAL,
};
use sylvia_store::store::Faults;
use sylvia_store::{AuthorityStore, StoreError, StoreHandle, StoreThread};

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

fn open(database: &Path, faults: Faults) -> (StoreHandle, StoreThread) {
    let database = database.to_path_buf();
    StoreHandle::spawn(move || {
        let mut store = AuthorityStore::open_for_application_owner(&database, None)?;
        store.set_faults(faults);
        Ok(store)
    })
    .unwrap()
}

/// A profile holding the story campaign.
struct Profile {
    root: PathBuf,
    database: PathBuf,
    store: Option<(StoreHandle, StoreThread)>,
    campaign_id: String,
}

impl Profile {
    async fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("repair-backups").join(name);
        if root.exists() {
            std::fs::remove_dir_all(&root).unwrap();
        }
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("story.sylvia-gm-campaign");
        std::fs::write(&source, story_archive()).unwrap();
        let database = root.join("authority.sqlite3");
        let (store, thread) = open(&database, Faults::default());
        let campaign_id =
            sylvia_app::authority::portable::recover_campaign(&store, "recovery-story", &source)
                .await
                .unwrap()
                .campaign_id;
        Self { root, database, store: Some((store, thread)), campaign_id }
    }

    fn store(&self) -> &StoreHandle {
        &self.store.as_ref().unwrap().0
    }

    fn database(&self) -> Connection {
        Connection::open(&self.database).unwrap()
    }

    /// Close the store as Sylvia closing would, and open it again with `faults`.
    fn restart(&mut self, faults: Faults) {
        if let Some((store, thread)) = self.store.take() {
            drop(store);
            thread.join();
        }
        self.store = Some(open(&self.database, faults));
    }

    /// The campaign's name and revision.
    fn campaign(&self) -> (String, i64) {
        let query = "SELECT display_name, revision FROM campaigns WHERE campaign_id = ?";
        self.database().query_row(query, [&self.campaign_id], |row| Ok((row.get(0)?, row.get(1)?))).unwrap()
    }

    async fn start(&self, entry: RepairEntry, nonce: &str) -> RepairRecord {
        let store = self.store();
        start_campaign_repair(store, &self.root, &self.campaign_id, entry, nonce, "fixture", "model")
            .await
            .unwrap()
    }

    fn table(&self, record: &RepairRecord, table: &str) -> PathBuf {
        workspace(&self.root, &record.session_id).join("authority").join(format!("{table}.jsonl"))
    }

    /// Replace `from` in a table of the repair's copy, as Builder's file tools would.
    fn edit(&self, record: &RepairRecord, table: &str, from: &str, to: &str) {
        let path = self.table(record, table);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{table} has no {from:?}:\n{text}");
        std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
    }

    async fn propose_and_apply(&self, record: &RepairRecord, summary: &str) {
        let folder = self.folder(&record.repair_id);
        let check = check_open_repair(
            self.store(),
            &record.entry,
            &workspace(&self.root, &record.session_id),
            &folder,
            &check_scratch(&self.root, &record.repair_id, "chat"),
        )
        .await
        .unwrap();
        assert!(check.passes(), "{check:#?}");
        let proposal =
            RepairProposal { summary: summary.into(), archive_sha256: check.archive_sha256.unwrap() };
        write_proposal(&folder, &proposal).unwrap();
        apply_campaign_repair(self.store(), &self.root, &self.campaign_id).await.unwrap();
    }

    /// Repair the healthy campaign by giving it the name `to`; the version it had is the backup.
    async fn renamed(&self, to: &str) -> String {
        let (from, _) = self.campaign();
        let menu = RepairEntry::Menu { description: "The name is wrong".into() };
        let record = self.start(menu, to).await;
        let name = |name: &str| format!("\"display_name\":\"{name}\"");
        self.edit(&record, "campaigns", &name(&from), &name(to));
        self.propose_and_apply(&record, &format!("Named it {to}")).await;
        assert_eq!(self.campaign().0, to);
        record.repair_id
    }

    fn folder(&self, backup_id: &str) -> PathBuf {
        repair_folder(&self.root, &self.campaign_id, backup_id)
    }

    async fn list(&self) -> Vec<Backup> {
        list_backups(self.store(), &self.root, &self.campaign_id).await.unwrap()
    }

    async fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.list().await.into_iter().map(|backup| backup.backup_id).collect();
        ids.sort();
        ids
    }

    async fn restore(&self, backup_id: &str, nonce: &str) -> Result<String, StoreError> {
        restore_backup(self.store(), &self.root, &self.campaign_id, backup_id, nonce)
            .await
            .map(|restored| restored.new_backup_id)
    }

    /// The folders kept for the campaign, whatever they are.
    fn folders(&self) -> Vec<String> {
        let folder = self.root.join("campaign-repairs").join(&self.campaign_id);
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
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

fn code(error: &StoreError) -> String {
    error.rejection().map_or_else(String::new, |coded| coded.code)
}

/// A repair's backup is listed with what replaced it, goes back in place of the repaired version,
/// and that version goes back in its turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_version_is_put_back_and_the_one_it_replaced_is_kept() {
    let profile = Profile::new("round-trip").await;
    let (story, revision) = profile.campaign();
    assert!(profile.list().await.is_empty());
    let first = profile.renamed("Story repaired").await;
    let listed = profile.list().await;
    let [backup] = listed.as_slice() else { panic!("one backup: {listed:?}") };
    assert_eq!((backup.backup_id.as_str(), backup.state), (first.as_str(), BackupState::Ready));
    assert_eq!(backup.replaced_by, ReplacedBy::Repair { summary: "Named it Story repaired".into() });
    assert_eq!(backup.byte_count, std::fs::metadata(profile.folder(&first).join(ORIGINAL)).unwrap().len());

    let second = profile.restore(&first, "press-1").await.unwrap();
    // The history goes on from the version put back.
    assert_eq!(profile.campaign(), (story.clone(), revision + 1));
    let entry: String = profile
        .database()
        .query_row(
            "SELECT content_json FROM agent_session_messages WHERE message_id = ?",
            [format!("{second}-history")],
            |row| row.get(0),
        )
        .unwrap();
    assert!(entry.contains("repair_restored"), "{entry}");
    let again = restore_backup(profile.store(), &profile.root, &profile.campaign_id, &first, "press-1");
    assert!(again.await.unwrap().already_restored, "the same press twice restores once");
    assert_eq!(profile.campaign(), (story, revision + 1));

    let listed = profile.list().await;
    assert_eq!(listed.len(), 2, "{listed:?}");
    let replaced = listed.iter().find(|backup| backup.backup_id == second).unwrap();
    assert_eq!(replaced.state, BackupState::Ready);
    assert!(matches!(&replaced.replaced_by, ReplacedBy::Restore { .. }), "{replaced:?}");
    profile.restore(&second, "press-2").await.unwrap();
    assert_eq!(profile.campaign().0, "Story repaired");
    assert_eq!(profile.ids().await.len(), 3);
    // And the campaign can be repaired after all that.
    profile.renamed("Story once more").await;
    assert_eq!(profile.ids().await.len(), 4);
}

/// A restore cut short before its swap changed nothing and leaves nothing; one cut short after it is
/// finished at start-up, with the replaced version kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restore_cut_short_is_undone_or_finished_at_start_up() {
    for step in [RestoreStep::BackedUp, RestoreStep::Swapped] {
        let mut profile = Profile::new(&format!("cut-{step:?}")).await;
        let backup = profile.renamed("Story repaired").await;
        let before = profile.campaign();
        let (root, id) = (profile.root.clone(), profile.campaign_id.clone());
        restore_backup_until(profile.store(), &root, &id, &backup, "press", Some(step)).await.unwrap_err();
        assert_eq!(profile.folders().len(), 2);
        profile.restart(Faults::default());
        finish_applied_repairs(profile.store(), &root).await.unwrap();
        if step == RestoreStep::BackedUp {
            assert_eq!(profile.campaign(), before);
            assert_eq!(profile.folders(), [backup.clone()]);
            assert_eq!(profile.ids().await, [backup]);
        } else {
            assert_eq!(profile.campaign().0, "Story");
            assert_eq!(profile.ids().await.len(), 2);
        }
    }
}

/// A swap that fails rolls back and its copy goes; one whose commit isn't acknowledged is found by
/// its receipt.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restore_whose_swap_fails_changes_nothing() {
    let mut profile = Profile::new("swap-fails").await;
    let backup = profile.renamed("Story repaired").await;
    let before = profile.campaign();
    profile.restart(Faults {
        before_repair_swap_commit: Some(Box::new(|| Err(StoreError::Other("disk full".into())))),
        ..Faults::default()
    });
    profile.restore(&backup, "press").await.unwrap_err();
    assert_eq!(profile.campaign(), before);
    assert_eq!(profile.folders(), [backup.clone()]);
    profile.restart(Faults {
        after_repair_swap_commit: Some(Box::new(|| Err(StoreError::Other("connection lost".into())))),
        ..Faults::default()
    });
    profile.restore(&backup, "press").await.unwrap();
    assert_eq!(profile.campaign().0, "Story");
}

/// A backup that passed when it was listed and doesn't at the press is refused in the player's
/// words, and the campaign stays as it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_backup_damaged_since_it_was_listed_is_not_put_back() {
    let profile = Profile::new("since-listed").await;
    let backup = profile.renamed("Story repaired").await;
    assert_eq!(profile.list().await[0].state, BackupState::Ready);
    let file = profile.folder(&backup).join(ORIGINAL);
    let mut data = std::fs::read(&file).unwrap();
    data.truncate(data.len() / 2);
    std::fs::write(&file, data).unwrap();
    let before = profile.campaign();
    let refused = profile.restore(&backup, "press").await.unwrap_err();
    assert_eq!(code(&refused), "campaign_backup_damaged");
    assert_eq!(refused.rejection().unwrap().message, DAMAGED);
    assert_eq!(profile.campaign(), before);
    assert_eq!(profile.folders(), [backup]);
    assert_eq!(profile.list().await[0].state, BackupState::Damaged);
}

/// When the check itself can't run, for want of disk space say, a version isn't called damaged and
/// isn't put back, and the campaign stays as it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_version_that_cannot_be_checked_is_not_put_back() {
    let profile = Profile::new("unchecked").await;
    let backup = profile.renamed("Story repaired").await;
    let before = profile.campaign();
    let checks = profile.root.join(".repair-checks");
    let _ = std::fs::remove_dir_all(&checks);
    std::fs::write(&checks, "no folder can be made here").unwrap();
    assert_eq!(profile.list().await[0].state, BackupState::Unchecked);
    let error = profile.restore(&backup, "press").await.unwrap_err();
    assert_ne!(code(&error), "campaign_backup_damaged");
    assert_eq!(profile.campaign(), before);
    assert_eq!(profile.folders(), [backup.clone()]);
    std::fs::remove_file(&checks).unwrap();
    assert_eq!(profile.list().await[0].state, BackupState::Ready);
    profile.restore(&backup, "press").await.unwrap();
}

/// The usual backup: the campaign as it was when it was damaged. It isn't put back; a repair of it
/// works on a copy while the campaign stays as it is, and only its apply replaces the campaign.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_damaged_version_is_repaired_again_from_a_copy() {
    let profile = Profile::new("again").await;
    let (message_id, healthy): (String, String) = profile
        .database()
        .query_row(
            "SELECT m.message_id, m.content_json FROM agent_session_messages m \
             JOIN agent_sessions s ON s.session_id = m.session_id WHERE s.campaign_id = ? \
             ORDER BY m.session_id, m.sequence LIMIT 1",
            [&profile.campaign_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    const CUT: &str = r#"{"text": "The door op"#;
    let damage = "UPDATE agent_session_messages SET content_json = ? WHERE message_id = ?";
    assert_eq!(profile.database().execute(damage, [CUT, &message_id]).unwrap(), 1);
    let mend = |record: &RepairRecord| {
        let quoted = |text: &str| serde_json::Value::from(text).to_string();
        profile.edit(record, "agent_session_messages", &quoted(CUT), &quoted(&healthy));
    };
    let first = profile.start(RepairEntry::OpenFailed, "first").await;
    mend(&first);
    profile.propose_and_apply(&first, "Mended a message").await;
    let playing = profile.campaign();

    let damaged = first.repair_id.clone();
    assert_eq!(profile.list().await[0].state, BackupState::Damaged);
    assert_eq!(code(&profile.restore(&damaged, "press").await.unwrap_err()), "campaign_backup_damaged");
    assert_eq!(profile.campaign(), playing);

    // Abandoned: nothing of the attempt is left, and the campaign unlocks unchanged.
    let entry = RepairEntry::Backup { backup_id: damaged.clone() };
    let attempt = profile.start(entry.clone(), "attempt").await;
    assert!(is_repairing(&profile.root, &profile.campaign_id));
    assert_eq!(profile.campaign(), playing);
    let copy = std::fs::read_to_string(profile.table(&attempt, "agent_session_messages")).unwrap();
    assert!(copy.contains("The door op"), "the copy is the damaged version's");
    let outcome = cancel_campaign_repair(profile.store(), &profile.root, &profile.campaign_id).await.unwrap();
    assert!(matches!(outcome, CancelOutcome::Cancelled(_)), "{outcome:?}");
    assert!(!is_repairing(&profile.root, &profile.campaign_id));
    assert_eq!(profile.campaign(), playing);
    assert_eq!(profile.folders(), [damaged.clone()]);
    assert!(!profile.table(&attempt, "agent_session_messages").exists(), "no copy stays in its chat");

    // Applied: the version played until now is the new backup, and it can be put back.
    let again = profile.start(entry, "again").await;
    let current = profile.folder(&again.repair_id).join(CURRENT);
    let kept = file_sha256(&current).unwrap();
    mend(&again);
    profile.edit(&again, "campaigns", "\"display_name\":\"Story\"", "\"display_name\":\"Story again\"");
    profile.propose_and_apply(&again, "Mended it another way").await;
    assert_eq!(profile.campaign().0, "Story again");
    assert_eq!(file_sha256(&current).unwrap(), kept, "the version it replaced");
    assert!(!profile.folder(&again.repair_id).join(ORIGINAL).exists(), "the second copy of the backup goes");
    let listed = profile.list().await;
    let state = |id: &str| listed.iter().find(|backup| backup.backup_id == id).unwrap().state;
    assert_eq!((state(&damaged), state(&again.repair_id)), (BackupState::Damaged, BackupState::Ready));
    profile.restore(&again.repair_id, "back").await.unwrap();
    assert_eq!(profile.campaign().0, playing.0);
}

/// A start that Sylvia closing cut short, before its record was written, leaves neither its copy
/// nor its chat.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_cut_short_is_cleared_at_start_up() {
    let mut profile = Profile::new("start-cut").await;
    let backup = profile.renamed("Story repaired").await;
    let record = profile.start(RepairEntry::Backup { backup_id: backup.clone() }, "cut").await;
    let folder = profile.folder(&record.repair_id);
    std::fs::write(folder.join("starting-chat"), &record.session_id).unwrap();
    std::fs::remove_file(folder.with_file_name("repair.json")).unwrap();
    profile.restart(Faults::default());
    finish_applied_repairs(profile.store(), &profile.root).await.unwrap();
    assert_eq!(profile.folders(), [backup]);
    assert!(!workspace(&profile.root, &record.session_id).exists());
    let session_id = record.session_id.clone();
    let chats = profile.store().call(|store| store.builder_chat_index()).await.unwrap();
    assert!(chats.iter().all(|chat| chat.session().fields().session_id != session_id));
}

/// Deleting a version leaves the campaign and the others; a name that isn't one deletes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_version_is_deleted() {
    let profile = Profile::new("delete").await;
    let first = profile.renamed("Two").await;
    let second = profile.renamed("Three").await;
    let before = profile.campaign();
    let delete = |id: &str| {
        let id = id.to_owned();
        let profile = &profile;
        async move { delete_backup(profile.store(), &profile.root, &profile.campaign_id, &id).await }
    };
    delete(&first).await.unwrap();
    for missing in [first.as_str(), "..", ".", "", "../other", "repair-unknown"] {
        assert_eq!(code(&delete(missing).await.unwrap_err()), "campaign_backup_missing", "{missing:?}");
    }
    assert_eq!(code(&profile.restore(&first, "press").await.unwrap_err()), "campaign_backup_missing");
    assert_eq!(profile.campaign(), before);
    assert_eq!(profile.folders(), [second.clone()]);
    assert_eq!(profile.ids().await, [second]);
}

/// While the campaign is being repaired, or a turn is still running in it, nothing is put back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_busy_campaign_is_not_replaced() {
    let profile = Profile::new("busy").await;
    let backup = profile.renamed("Story repaired").await;
    let before = profile.campaign();
    let (store, id) = (profile.store().clone(), profile.campaign_id.clone());
    let lifecycle = {
        let id = id.clone();
        let store = store.clone();
        || async move { store.call(move |store| store.campaign_lifecycle(&id)).await }
    };
    let work = store.lanes().work.begin(&id, lifecycle).await.unwrap();
    assert_eq!(code(&profile.restore(&backup, "press").await.unwrap_err()), "campaign_work_in_progress");
    let menu = || RepairEntry::Menu { description: "The name is wrong".into() };
    let start = start_campaign_repair(&store, &profile.root, &id, menu(), "busy", "fixture", "model").await;
    assert_eq!(code(&start.unwrap_err()), "campaign_work_in_progress");
    assert!(!is_repairing(&profile.root, &id));
    drop(work);
    profile.start(menu(), "open").await;
    assert_eq!(code(&profile.restore(&backup, "press").await.unwrap_err()), "campaign_repair_open");
    assert_eq!(profile.campaign(), before);
}
