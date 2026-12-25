//! Applying Builder's repair of a saved campaign (`docs/design/campaign-repair.md` section 4):
//! the backup, the swap as a `repair_campaign` lifecycle operation that advances the revision, the
//! history entry, the unlock, and an apply cut short at each step and finished after a restart.
//! The campaign is the archive validation vectors' `story_exported`, recovered into a fresh store.

use flate2::read::GzDecoder;
use rusqlite::Connection;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::campaign_repair::{check_repair_folder, file_sha256};
use sylvia_app::campaign_repair_apply::{
    apply_campaign_repair, apply_campaign_repair_until, cancel_campaign_repair, finish_applied_repairs,
    open_repair_state, read_proposal, write_proposal, ApplyStep, CancelOutcome, OpenRepairState,
    RepairProposal, PROPOSAL, REPAIRED,
};
use sylvia_app::campaign_repair_sessions::{
    check_scratch, is_repairing, open_repair, repair_folder, start_campaign_repair, workspace, RepairEntry,
    RepairRecord, ORIGINAL, PRIVATE_RECORDS,
};
use sylvia_store::authority_store::Faults;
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

/// A profile holding the story campaign with an open repair whose copy renames it from "Story"
/// to "Story repaired", proposed.
struct Profile {
    root: PathBuf,
    database: PathBuf,
    store: Option<(StoreHandle, StoreThread)>,
    record: RepairRecord,
}

impl Profile {
    async fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("repair-apply").join(name);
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
        let entry = RepairEntry::Menu { description: "The campaign's name is wrong".into() };
        let record =
            start_campaign_repair(&store, &root, &campaign_id, entry, "operation-repair", "fixture", "model")
                .await
                .unwrap();
        let profile = Self { root, database, store: Some((store, thread)), record };
        profile.edit("\"display_name\":\"Story\"", "\"display_name\":\"Story repaired\"");
        profile.propose("Fixed the campaign's name").await;
        profile
    }

    fn store(&self) -> &StoreHandle {
        &self.store.as_ref().unwrap().0
    }

    fn folder(&self) -> PathBuf {
        repair_folder(&self.root, &self.record.campaign_id, &self.record.repair_id)
    }

    fn copy(&self) -> PathBuf {
        workspace(&self.root, &self.record.session_id)
    }

    /// Replace `from` in the copy's campaign row, as Builder's file tools would.
    fn edit(&self, from: &str, to: &str) {
        let path = self.copy().join("authority/campaigns.jsonl");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{text}");
        std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
    }

    /// What `propose_campaign_repair` saves when its check passes.
    async fn propose(&self, summary: &str) {
        let folder = self.folder();
        let check = check_repair_folder(
            &self.copy(),
            &folder.join(ORIGINAL),
            &folder.join(PRIVATE_RECORDS),
            &check_scratch(&self.root, &self.record.repair_id, "chat"),
            None,
        )
        .await
        .unwrap();
        assert!(check.passes(), "{check:#?}");
        let proposal =
            RepairProposal { summary: summary.into(), archive_sha256: check.archive_sha256.unwrap() };
        write_proposal(&folder, &proposal).unwrap();
    }

    /// Close the store as Sylvia closing would, and open it again with `faults`.
    fn restart(&mut self, faults: Faults) {
        if let Some((store, thread)) = self.store.take() {
            drop(store);
            thread.join();
        }
        self.store = Some(open(&self.database, faults));
    }

    fn read(&self) -> Connection {
        Connection::open_with_flags(&self.database, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
    }

    fn revision(&self) -> i64 {
        self.read()
            .query_row(
                "SELECT revision FROM campaigns WHERE campaign_id = ?",
                [&self.record.campaign_id],
                |row| row.get(0),
            )
            .unwrap()
    }

    fn name(&self) -> String {
        self.read()
            .query_row(
                "SELECT display_name FROM campaigns WHERE campaign_id = ?",
                [&self.record.campaign_id],
                |row| row.get(0),
            )
            .unwrap()
    }

    /// The original campaign, still locked, with its repair open.
    fn assert_original_and_locked(&self) {
        assert_eq!(self.revision(), self.record.captured_revision);
        assert_eq!(self.name(), "Story");
        assert!(is_repairing(&self.root, &self.record.campaign_id));
        assert_eq!(open_repair(&self.root, &self.record.campaign_id).unwrap().as_ref(), Some(&self.record));
    }

    /// The repaired campaign, unlocked, with its backup kept.
    fn assert_repaired_and_unlocked(&self) {
        assert_eq!(self.revision(), self.record.captured_revision + 1);
        assert_eq!(self.name(), "Story repaired");
        assert!(!is_repairing(&self.root, &self.record.campaign_id));
        let folder = self.folder();
        assert_eq!(file_sha256(&folder.join(ORIGINAL)).unwrap(), self.record.original_sha256);
        assert!(folder.join(PROPOSAL).is_file());
        assert!(!folder.join(REPAIRED).exists());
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
    error.rejection().map_or_else(String::new, |coded| coded.code.clone())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_repair_is_applied_as_a_lifecycle_operation_that_advances_the_revision() {
    let profile = Profile::new("applied").await;
    let (campaign_id, repair_id) = (profile.record.campaign_id.clone(), profile.record.repair_id.clone());
    let applied = apply_campaign_repair(profile.store(), &profile.root, &campaign_id).await.unwrap();
    assert_eq!(applied.backup_id, repair_id, "the backup is the repair's original export");
    assert_eq!(applied.changed_files, vec!["authority/campaigns.jsonl".to_owned()]);
    assert_eq!(applied.resulting_revision, profile.record.captured_revision + 1);
    assert!(!applied.already_applied);
    profile.assert_repaired_and_unlocked();

    // The revision is a lifecycle operation of its own kind, whose receipt names the backup.
    let read = profile.read();
    let (kind, from, to, writers): (String, String, String, (String, String)) = read
        .query_row(
            "SELECT operation_kind, from_lifecycle, to_lifecycle, from_writer, to_writer \
             FROM campaign_lifecycle_transitions WHERE operation_id = ?",
            [&repair_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, (row.get(3)?, row.get(4)?))),
        )
        .unwrap();
    assert_eq!((kind.as_str(), from.as_str(), to.as_str()), ("repair_campaign", "active", "active"));
    assert_eq!(writers, ("dm".to_owned(), "dm".to_owned()));
    let cause: String = read
        .query_row(
            "SELECT lifecycle_operation_id FROM campaign_revisions WHERE campaign_id = ? AND revision = ?",
            rusqlite::params![campaign_id, applied.resulting_revision],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(cause, repair_id);
    let payload: String = read
        .query_row(
            "SELECT semantic_payload_json FROM campaign_operations WHERE operation_id = ?",
            [&repair_id],
            |row| row.get(0),
        )
        .unwrap();
    let payload: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(payload["backup_id"], repair_id);
    let extension: i64 = read
        .query_row(
            "SELECT COUNT(*) FROM authority_schema_extensions WHERE extension_name = 'f5_campaign_repair_v1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(extension, 1, "the first repair installs the repair extension");

    // The history entry is in the campaign's own GM chat, saved with the swap.
    let entry: String = read
        .query_row(
            "SELECT content_json FROM agent_session_messages WHERE session_id = 'dm-1' AND message_id = ?",
            [format!("{repair_id}-history")],
            |row| row.get(0),
        )
        .unwrap();
    let entry: serde_json::Value = serde_json::from_str(&entry).unwrap();
    assert_eq!(entry["label"], "builder_repair", "{entry}");
    assert_eq!(entry["summary"], "Fixed the campaign's name");
    assert_eq!(entry["backup_id"], repair_id);

    // The GM's context identity names the repair, so it starts again from the repaired campaign.
    let latest = {
        let campaign_id = campaign_id.clone();
        profile.store().call(move |store| store.latest_campaign_repair(&campaign_id)).await.unwrap()
    };
    assert_eq!(latest.as_deref(), Some(repair_id.as_str()));

    // There is nothing left to apply.
    let again = apply_campaign_repair(profile.store(), &profile.root, &campaign_id).await.unwrap_err();
    assert_eq!(code(&again), "campaign_repair_not_open");

    // The repaired campaign exports, and its export recovers into a profile that never had a
    // repair, which takes the repair extension with it.
    let export = profile.root.join("repaired.sylvia-gm-campaign");
    sylvia_app::authority::portable::export_campaign(
        profile.store(),
        "export-repaired",
        &campaign_id,
        &export,
        true,
    )
    .await
    .unwrap();
    let fresh = profile.root.join("fresh");
    std::fs::create_dir_all(&fresh).unwrap();
    let (other, thread) = open(&fresh.join("authority.sqlite3"), Faults::default());
    let recovered = sylvia_app::authority::portable::recover_campaign(&other, "recovery-repaired", &export)
        .await
        .unwrap();
    assert_eq!(recovered.captured_revision, applied.resulting_revision);
    drop(other);
    thread.join();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_repair_installs_nothing_new_and_advances_again() {
    let profile = Profile::new("second").await;
    let campaign_id = profile.record.campaign_id.clone();
    let first = apply_campaign_repair(profile.store(), &profile.root, &campaign_id).await.unwrap();
    let entry = RepairEntry::Menu { description: "Back to the old name".into() };
    let second = start_campaign_repair(
        profile.store(),
        &profile.root,
        &campaign_id,
        entry,
        "operation-repair-2",
        "fixture",
        "model",
    )
    .await
    .unwrap();
    assert_eq!(second.captured_revision, first.resulting_revision);
    let copy = workspace(&profile.root, &second.session_id).join("authority/campaigns.jsonl");
    let text = std::fs::read_to_string(&copy).unwrap();
    std::fs::write(
        &copy,
        text.replacen("\"display_name\":\"Story repaired\"", "\"display_name\":\"Story\"", 1),
    )
    .unwrap();
    let folder = repair_folder(&profile.root, &campaign_id, &second.repair_id);
    let check = check_repair_folder(
        &workspace(&profile.root, &second.session_id),
        &folder.join(ORIGINAL),
        &folder.join(PRIVATE_RECORDS),
        &check_scratch(&profile.root, &second.repair_id, "chat"),
        None,
    )
    .await
    .unwrap();
    assert!(check.passes(), "{check:#?}");
    write_proposal(
        &folder,
        &RepairProposal {
            summary: "Back to the old name".into(),
            archive_sha256: check.archive_sha256.unwrap(),
        },
    )
    .unwrap();
    let applied = apply_campaign_repair(profile.store(), &profile.root, &campaign_id).await.unwrap();
    assert_eq!(applied.resulting_revision, first.resulting_revision + 1);
    assert_eq!(profile.name(), "Story");
    let latest = profile.store().call(move |store| store.latest_campaign_repair(&campaign_id)).await.unwrap();
    assert_eq!(latest, Some(second.repair_id), "the GM's context starts again after each repair");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_copy_changed_after_its_proposal_is_not_applied() {
    let profile = Profile::new("outdated").await;
    profile.edit("\"display_name\":\"Story repaired\"", "\"display_name\":\"Story again\"");
    let refused =
        apply_campaign_repair(profile.store(), &profile.root, &profile.record.campaign_id).await.unwrap_err();
    assert_eq!(code(&refused), "campaign_repair_proposal_outdated");
    profile.assert_original_and_locked();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_repair_without_a_proposal_is_not_applied() {
    let profile = Profile::new("unproposed").await;
    std::fs::remove_file(profile.folder().join(PROPOSAL)).unwrap();
    let refused =
        apply_campaign_repair(profile.store(), &profile.root, &profile.record.campaign_id).await.unwrap_err();
    assert_eq!(code(&refused), "campaign_repair_not_proposed");
    profile.assert_original_and_locked();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_that_moved_since_the_copy_is_not_swapped() {
    let mut profile = Profile::new("stale").await;
    // The record says the copy came from an earlier revision than the campaign's.
    let path = profile.root.join("campaign-repairs").join(&profile.record.campaign_id).join("repair.json");
    profile.record.captured_revision -= 1;
    std::fs::write(&path, serde_json::to_vec_pretty(&profile.record).unwrap()).unwrap();
    let refused =
        apply_campaign_repair(profile.store(), &profile.root, &profile.record.campaign_id).await.unwrap_err();
    assert_eq!(code(&refused), "campaign_repair_stale");
    profile.record.captured_revision += 1;
    assert_eq!(profile.revision(), profile.record.captured_revision);
    assert_eq!(profile.name(), "Story");
    assert!(is_repairing(&profile.root, &profile.record.campaign_id));
}

/// An apply cut short before its swap commits leaves the original campaign, locked, with the
/// repair open; Apply after the restart finishes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_apply_cut_short_before_its_swap_leaves_the_original_locked_and_resumable() {
    for (name, step) in
        [("checked", ApplyStep::Checked), ("backed-up", ApplyStep::BackedUp), ("packed", ApplyStep::Packed)]
    {
        let mut profile = Profile::new(name).await;
        let campaign_id = profile.record.campaign_id.clone();
        apply_campaign_repair_until(profile.store(), &profile.root, &campaign_id, Some(step))
            .await
            .unwrap_err();
        profile.restart(Faults::default());
        assert_eq!(
            finish_applied_repairs(profile.store(), &profile.root).await.unwrap(),
            Vec::<String>::new()
        );
        profile.assert_original_and_locked();
        let state = open_repair_state(&profile.root, &profile.record);
        let expected =
            if step == ApplyStep::Packed { OpenRepairState::ApplyInterrupted } else { OpenRepairState::Open };
        assert_eq!(state, expected, "{name}");
        let applied = apply_campaign_repair(profile.store(), &profile.root, &campaign_id).await.unwrap();
        assert!(!applied.already_applied, "{name}");
        profile.assert_repaired_and_unlocked();
    }
}

/// A failure inside the swap's transaction rolls it back: the original stays, locked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_swap_that_fails_before_its_commit_changes_nothing() {
    let mut profile = Profile::new("rolled-back").await;
    let campaign_id = profile.record.campaign_id.clone();
    profile.restart(Faults {
        before_repair_swap_commit: Some(Box::new(|| Err(StoreError::Other("disk full".into())))),
        ..Faults::default()
    });
    let failed = apply_campaign_repair(profile.store(), &profile.root, &campaign_id).await.unwrap_err();
    assert!(failed.to_string().contains("disk full"), "{failed}");
    profile.assert_original_and_locked();
    let extension: i64 = profile
        .read()
        .query_row(
            "SELECT COUNT(*) FROM authority_schema_extensions WHERE extension_name = 'f5_campaign_repair_v1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(extension, 0, "the extension rolls back with the swap");
    profile.restart(Faults::default());
    apply_campaign_repair(profile.store(), &profile.root, &campaign_id).await.unwrap();
    profile.assert_repaired_and_unlocked();
}

/// A commit whose acknowledgement fails is resolved from its receipt.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_swap_whose_commit_is_unacknowledged_is_resolved_from_its_receipt() {
    let mut profile = Profile::new("unacknowledged").await;
    let campaign_id = profile.record.campaign_id.clone();
    profile.restart(Faults {
        after_repair_swap_commit: Some(Box::new(|| Err(StoreError::Other("connection lost".into())))),
        ..Faults::default()
    });
    let applied = apply_campaign_repair(profile.store(), &profile.root, &campaign_id).await.unwrap();
    assert_eq!(applied.resulting_revision, profile.record.captured_revision + 1);
    profile.assert_repaired_and_unlocked();
}

/// An apply cut short after its swap commits leaves a repaired campaign that is still locked;
/// start-up finds the receipt and unlocks it, and so would Apply.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_apply_cut_short_after_its_swap_is_unlocked_at_start_up() {
    for by_start_up in [true, false] {
        let mut profile = Profile::new(if by_start_up { "swapped-start-up" } else { "swapped-apply" }).await;
        let campaign_id = profile.record.campaign_id.clone();
        apply_campaign_repair_until(profile.store(), &profile.root, &campaign_id, Some(ApplyStep::Swapped))
            .await
            .unwrap_err();
        profile.restart(Faults::default());
        assert!(is_repairing(&profile.root, &campaign_id), "still locked until the unlock runs");
        if by_start_up {
            let finished = finish_applied_repairs(profile.store(), &profile.root).await.unwrap();
            assert_eq!(finished, vec![campaign_id.clone()]);
        } else {
            let applied = apply_campaign_repair(profile.store(), &profile.root, &campaign_id).await.unwrap();
            assert!(applied.already_applied);
            assert_eq!(applied.summary, "Fixed the campaign's name");
        }
        profile.assert_repaired_and_unlocked();
        assert_eq!(read_proposal(&profile.folder()).unwrap().unwrap().summary, "Fixed the campaign's name");
    }
}

/// Cancel pressed on a repair that was already applied, where only the unlock was missing: the
/// campaign stays repaired and unlocks, and the player keeps the backup.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_a_repair_that_was_applied_keeps_its_backup() {
    let profile = Profile::new("cancel-after-swap").await;
    let campaign_id = profile.record.campaign_id.clone();
    apply_campaign_repair_until(profile.store(), &profile.root, &campaign_id, Some(ApplyStep::Swapped))
        .await
        .unwrap_err();
    assert!(is_repairing(&profile.root, &campaign_id));
    let outcome = cancel_campaign_repair(profile.store(), &profile.root, &campaign_id).await.unwrap();
    assert_eq!(outcome, CancelOutcome::AlreadyApplied(profile.record.clone()));
    profile.assert_repaired_and_unlocked();
}

/// Cancel after an apply that was cut short before its swap: the campaign is as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_an_apply_cut_short_before_its_swap_leaves_the_original() {
    for (name, step) in [
        ("cancel-checked", ApplyStep::Checked),
        ("cancel-backed-up", ApplyStep::BackedUp),
        ("cancel-packed", ApplyStep::Packed),
    ] {
        let profile = Profile::new(name).await;
        let campaign_id = profile.record.campaign_id.clone();
        apply_campaign_repair_until(profile.store(), &profile.root, &campaign_id, Some(step))
            .await
            .unwrap_err();
        let outcome = cancel_campaign_repair(profile.store(), &profile.root, &campaign_id).await.unwrap();
        assert_eq!(outcome, CancelOutcome::Cancelled(profile.record.clone()), "{name}");
        assert_eq!(profile.revision(), profile.record.captured_revision, "{name}");
        assert_eq!(profile.name(), "Story", "{name}");
        assert!(!is_repairing(&profile.root, &campaign_id), "{name}");
        assert!(!profile.folder().exists(), "{name}: the unused export goes");
    }
}

/// Apply and Cancel pressed together: whichever is first finishes before the other looks, so a
/// repaired campaign always has its backup.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn apply_and_cancel_pressed_together_take_turns() {
    let profile = Profile::new("apply-then-cancel").await;
    let campaign_id = profile.record.campaign_id.clone();
    let (applied, cancelled) = tokio::join!(
        apply_campaign_repair(profile.store(), &profile.root, &campaign_id),
        cancel_campaign_repair(profile.store(), &profile.root, &campaign_id),
    );
    applied.unwrap();
    assert_eq!(cancelled.unwrap(), CancelOutcome::NotOpen);
    profile.assert_repaired_and_unlocked();

    let profile = Profile::new("cancel-then-apply").await;
    let campaign_id = profile.record.campaign_id.clone();
    let (cancelled, applied) = tokio::join!(
        cancel_campaign_repair(profile.store(), &profile.root, &campaign_id),
        apply_campaign_repair(profile.store(), &profile.root, &campaign_id),
    );
    assert_eq!(cancelled.unwrap(), CancelOutcome::Cancelled(profile.record.clone()));
    assert_eq!(code(&applied.unwrap_err()), "campaign_repair_not_open");
    assert_eq!(profile.revision(), profile.record.captured_revision);
    assert_eq!(profile.name(), "Story");
}

/// An unbound draft (a campaign Builder is still making: no Ruleset chosen, play not started) is
/// repaired like any campaign. Its operation has no turn basis, which the repair extension allows,
/// and the history entry goes in its Builder chat, its only top-level session.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unbound_draft_is_repaired_like_any_campaign() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("repair-apply").join("draft");
    if root.exists() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    std::fs::create_dir_all(&root).unwrap();
    let mut seed = Vec::new();
    GzDecoder::new(
        std::fs::File::open(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/lifecycle/seed.sqlite3.gz"),
        )
        .unwrap(),
    )
    .read_to_end(&mut seed)
    .unwrap();
    let database = root.join("authority.sqlite3");
    std::fs::write(&database, seed).unwrap();
    let (store, thread) = open(&database, Faults::default());
    let campaign_id = "campaign-draft-af72250d489ae165bf74a26d";
    let entry = RepairEntry::Menu { description: "The draft's name is wrong".into() };
    let record =
        start_campaign_repair(&store, &root, campaign_id, entry, "operation-draft", "fixture", "model")
            .await
            .unwrap();
    let copy = workspace(&root, &record.session_id).join("authority/campaigns.jsonl");
    let text = std::fs::read_to_string(&copy).unwrap();
    assert!(text.contains("\"display_name\":\"Draft\""), "{text}");
    std::fs::write(
        &copy,
        text.replacen("\"display_name\":\"Draft\"", "\"display_name\":\"Draft repaired\"", 1),
    )
    .unwrap();
    let folder = repair_folder(&root, campaign_id, &record.repair_id);
    let check = check_repair_folder(
        &workspace(&root, &record.session_id),
        &folder.join(ORIGINAL),
        &folder.join(PRIVATE_RECORDS),
        &check_scratch(&root, &record.repair_id, "chat"),
        None,
    )
    .await
    .unwrap();
    assert!(check.passes(), "{check:#?}");
    let proposal = RepairProposal {
        summary: "Fixed the draft's name".into(),
        archive_sha256: check.archive_sha256.unwrap(),
    };
    write_proposal(&folder, &proposal).unwrap();

    let applied = apply_campaign_repair(&store, &root, campaign_id).await.unwrap();
    assert_eq!(applied.resulting_revision, record.captured_revision + 1);
    assert!(!is_repairing(&root, campaign_id));
    let read = Connection::open_with_flags(&database, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let (name, lock): (String, Option<String>) = read
        .query_row(
            "SELECT display_name, current_lock_id FROM campaigns WHERE campaign_id = ?",
            [campaign_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((name.as_str(), lock), ("Draft repaired", None), "still an unbound draft");
    let (kind, basis): (String, Option<String>) = read
        .query_row(
            "SELECT operation_kind, basis_turn_id FROM campaign_operations WHERE operation_id = ?",
            [&record.repair_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((kind.as_str(), basis), ("repair_campaign", None));
    let entries: i64 = read
        .query_row(
            "SELECT COUNT(*) FROM agent_session_messages WHERE session_id = 'session-draft' AND message_id = ?",
            [format!("{}-history", record.repair_id)],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(entries, 1, "the history entry is in the draft's Builder chat");
    drop(read);
    drop(store);
    thread.join();
    let _ = std::fs::remove_dir_all(&root);
}
