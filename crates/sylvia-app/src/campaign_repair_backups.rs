//! The versions of a campaign its repairs kept: listing them, putting one back and deleting one
//! (`docs/design/campaign-repair.md` section 4, "Restoring the original").
//!
//! A backup is a folder beside the campaign's repairs holding an exact copy of the campaign and
//! `backup.json`, its [`BackupRecord`]. The record is written as [`PENDING`] before the swap that
//! replaces that version and renamed once the swap has committed, which needs no disk space. A
//! folder without `backup.json` is therefore a repair or a restore that was cut short, and
//! [`settle_backups`] finishes or clears it from the swap's receipt.
//!
//! Whether a backup can be put back is answered by [`check_backup`] alone, for the list and for the
//! press, so what is offered is what is accepted.

use crate::campaign_repair::{archive_opens, file_sha256, original_campaign_id};
use crate::campaign_repair_apply::refused;
use crate::campaign_repair_sessions::{
    campaign_folder, check_scratch, copy_error, forget_start, hold_still, open_repair, repair_folder,
    repair_lane, repairing_refusal, sync_file, sync_folder, write_atomically, CURRENT, STARTING,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_base::hash::sha256_hex;
use sylvia_domain::session::{LabelledEntry, LabelledEntryContent};
use sylvia_store::recovery_graph::CampaignSwap;
use sylvia_store::recovery_staging::stage_campaign_archive_blocking;
use sylvia_store::{StoreError, StoreHandle, StoreResult};

const BACKUP: &str = "backup.json";
const PENDING: &str = "pending-backup.json";

/// Why a version can't be put back as it is, in the words the list shows beside it.
pub const DAMAGED: &str = "This version was damaged when it was saved, so it can't be played as it is. \
     Builder can try repairing it again. Your campaign stays as it is until you apply the repair.";

/// What the list says beside a version whose check couldn't run.
pub const UNCHECKED: &str =
    "Sylvia couldn't check this version just now. Close this list and open it again to try again.";

/// What replaced the version a backup holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ReplacedBy {
    /// A Builder repair, with its summary.
    Repair { summary: String },
    /// The player put back the version made at `restored_made_at`.
    Restore { restored_made_at: String },
}

/// `backup.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupRecord {
    pub made_at: String,
    pub replaced_by: ReplacedBy,
    /// The copy's file name in the backup's folder.
    pub file: String,
    pub sha256: String,
    /// The campaign's revision in the copy.
    pub revision: i64,
}

/// Whether a backup can be put back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupState {
    /// It passes the checks a swap makes, so Restore is offered.
    Ready,
    /// It doesn't, so only repairing it again is offered.
    Damaged,
    /// The check itself couldn't run, on a full disk say.
    Unchecked,
}

/// One backup as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Backup {
    pub backup_id: String,
    pub made_at: String,
    pub byte_count: u64,
    pub replaced_by: ReplacedBy,
    pub state: BackupState,
    /// What the list says beside a version that can't be put back.
    pub note: Option<&'static str>,
}

/// What putting a backup back did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RestoredBackup {
    pub campaign_id: String,
    /// The backup now holding the version that was replaced.
    pub new_backup_id: String,
    pub resulting_revision: i64,
    /// The restore had already committed and this call only finished it.
    pub already_restored: bool,
}

/// Keep the record of the version a swap is about to replace, beside its copy in `folder`.
pub(crate) fn prepare_backup(folder: &Path, record: &BackupRecord) -> std::io::Result<()> {
    let encoded = serde_json::to_vec_pretty(record).expect("a backup record is JSON");
    write_atomically(&folder.join(PENDING), &encoded)
}

/// The swap committed, so the copy in `folder` is a backup from here on.
pub(crate) fn keep_backup(folder: &Path) -> std::io::Result<()> {
    match std::fs::rename(folder.join(PENDING), folder.join(BACKUP)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && folder.join(BACKUP).is_file() => Ok(()),
        Err(error) => Err(error),
        Ok(()) => sync_folder(folder),
    }
}

fn read_backup(folder: &Path) -> Option<BackupRecord> {
    let record: BackupRecord = serde_json::from_slice(&std::fs::read(folder.join(BACKUP)).ok()?).ok()?;
    // The name is Sylvia's own; anything that leaves the folder isn't.
    (Path::new(&record.file).file_name()? == record.file.as_str()).then_some(record)
}

/// Whether any version of the campaign is kept, for the campaign list: nothing is checked.
pub fn has_backups(storage_root: &Path, campaign_id: &str) -> bool {
    subfolders(&campaign_folder(storage_root, campaign_id))
        .iter()
        .any(|(_, folder)| folder.join(BACKUP).is_file())
}

fn gone() -> StoreError {
    refused("That version is no longer here", "campaign_backup_missing")
}

/// The backup `backup_id` of the campaign and its folder.
fn find_backup(
    storage_root: &Path,
    campaign_id: &str,
    backup_id: &str,
) -> StoreResult<(PathBuf, BackupRecord)> {
    let own = |name: &str| Path::new(name).file_name().is_some_and(|file| file == name);
    if !own(campaign_id) || !own(backup_id) {
        return Err(gone());
    }
    let folder = repair_folder(storage_root, campaign_id, backup_id);
    let record = read_backup(&folder).ok_or_else(gone)?;
    Ok((folder, record))
}

/// The copy a repair of the backup `backup_id` starts from.
pub(crate) fn backup_copy(
    storage_root: &Path,
    campaign_id: &str,
    backup_id: &str,
) -> StoreResult<(PathBuf, BackupRecord)> {
    let (folder, record) = find_backup(storage_root, campaign_id, backup_id)?;
    Ok((folder.join(&record.file), record))
}

fn subfolders(folder: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut found: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| Some((entry.file_name().to_str()?.to_owned(), entry.path())))
        .collect();
    found.sort();
    found
}

/// Finish or clear every repair and restore of the campaign that was cut short: a version whose swap
/// committed is a backup, and a copy that replaced nothing goes, with the chat it was made for. The
/// open repair is left alone. The caller holds the campaign's repair lane, or runs at start-up.
pub(crate) async fn settle_backups(
    store: &StoreHandle,
    storage_root: &Path,
    campaign_id: &str,
) -> StoreResult<()> {
    let open = open_repair(storage_root, campaign_id).map_err(copy_error)?.map(|open| open.repair_id);
    for (id, folder) in subfolders(&campaign_folder(storage_root, campaign_id)) {
        if open.as_ref() == Some(&id) || folder.join(BACKUP).is_file() {
            continue;
        }
        let receipt = id.clone();
        let committed = store.call(move |store| store.campaign_repair_receipt(&receipt)).await?.is_some();
        if committed && folder.join(PENDING).is_file() {
            keep_backup(&folder)?;
            continue;
        }
        match std::fs::read_to_string(folder.join(STARTING)) {
            Ok(session_id) => forget_start(store, storage_root, &folder, session_id.trim()).await,
            // One that can't go yet goes at the next of these.
            Err(_) => drop(std::fs::remove_dir_all(&folder)),
        }
    }
    Ok(())
}

/// [`settle_backups`] for every campaign, at start-up. A campaign that can't be settled now is
/// left for the next start.
pub(crate) async fn settle_all_backups(store: &StoreHandle, storage_root: &Path) {
    for (campaign_id, _) in subfolders(&storage_root.join(crate::campaign_repair_sessions::REPAIRS)) {
        let _ = settle_backups(store, storage_root, &campaign_id).await;
    }
}

/// Whether the copy at `file` can take the campaign's place, by everything a swap checks and
/// everything opening the campaign reads, in a disposable store. An error is the check's own.
async fn check_backup(file: &Path, campaign_id: &str, scratch: &Path) -> StoreResult<bool> {
    match original_campaign_id(file) {
        Ok(Some(found)) if found == campaign_id => {}
        Err(crate::campaign_repair::RepairCopyError::Io(error)) => return Err(error.into()),
        _ => return Ok(false),
    }
    archive_opens(file, scratch).await.map_err(copy_error)
}

/// The campaign's backups, newest first, each with whether it can be put back.
pub async fn list_backups(
    store: &StoreHandle,
    storage_root: &Path,
    campaign_id: &str,
) -> StoreResult<Vec<Backup>> {
    let _repair = repair_lane(store, campaign_id).await;
    // A backup that can't be settled now is one the list leaves out, not a list that fails.
    let _ = settle_backups(store, storage_root, campaign_id).await;
    let mut backups = Vec::new();
    for (backup_id, folder) in subfolders(&campaign_folder(storage_root, campaign_id)) {
        let Some(record) = read_backup(&folder) else { continue };
        let file = folder.join(&record.file);
        let Ok(byte_count) = std::fs::metadata(&file).map(|data| data.len()) else { continue };
        let scratch = check_scratch(storage_root, &backup_id, "list");
        let state = match check_backup(&file, campaign_id, &scratch).await {
            Ok(true) => BackupState::Ready,
            Ok(false) => BackupState::Damaged,
            Err(_) => BackupState::Unchecked,
        };
        let BackupRecord { made_at, replaced_by, .. } = record;
        let note = match state {
            BackupState::Ready => None,
            BackupState::Damaged => Some(DAMAGED),
            BackupState::Unchecked => Some(UNCHECKED),
        };
        backups.push(Backup { backup_id, made_at, byte_count, replaced_by, state, note });
    }
    backups.sort_by(|a, b| (&b.made_at, &b.backup_id).cmp(&(&a.made_at, &a.backup_id)));
    Ok(backups)
}

/// Delete one backup. The campaign and its other backups stay as they are.
pub async fn delete_backup(
    store: &StoreHandle,
    storage_root: &Path,
    campaign_id: &str,
    backup_id: &str,
) -> StoreResult<()> {
    let _repair = repair_lane(store, campaign_id).await;
    let (folder, _) = find_backup(storage_root, campaign_id, backup_id)?;
    std::fs::remove_file(folder.join(BACKUP))?;
    // From here it isn't a backup. What can't go yet goes when the backups are next settled.
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

/// A step of a restore, after which a test can stop it as if Sylvia closed there.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreStep {
    /// The version being replaced is copied and flushed.
    BackedUp,
    /// The swap committed; the copy isn't yet recorded as a backup.
    Swapped,
}

/// Put the backup `backup_id` back as the campaign, keeping the version it replaces as a backup.
/// The swap is one transaction, so a restore cut short at any point leaves the campaign as it was
/// or fully restored. `nonce` makes the restore's identity unique to this request, and asking
/// again with it answers what it did.
pub async fn restore_backup(
    store: &StoreHandle,
    storage_root: &Path,
    campaign_id: &str,
    backup_id: &str,
    nonce: &str,
) -> StoreResult<RestoredBackup> {
    restore_backup_until(store, storage_root, campaign_id, backup_id, nonce, None).await
}

/// [`restore_backup`], stopped after `stop` as if Sylvia closed there.
#[doc(hidden)]
pub async fn restore_backup_until(
    store: &StoreHandle,
    storage_root: &Path,
    campaign_id: &str,
    backup_id: &str,
    nonce: &str,
    stop: Option<RestoreStep>,
) -> StoreResult<RestoredBackup> {
    let _repair = repair_lane(store, campaign_id).await;
    if open_repair(storage_root, campaign_id).map_err(copy_error)?.is_some() {
        return Err(repairing_refusal().into());
    }
    let digest = sha256_hex(serde_json::json!([campaign_id, backup_id, nonce]).to_string().as_bytes());
    let restore_id = format!("restore-{}", &digest[..24]);
    // Before another swap can replace the receipts these are settled by.
    settle_backups(store, storage_root, campaign_id).await?;
    let restored = |resulting_revision, already_restored| RestoredBackup {
        campaign_id: campaign_id.to_owned(),
        new_backup_id: restore_id.clone(),
        resulting_revision,
        already_restored,
    };
    let receipt = restore_id.clone();
    if let Some(receipt) = store.call(move |store| store.campaign_repair_receipt(&receipt)).await? {
        return Ok(restored(receipt.resulting_revision, true));
    }
    let (file, backup) = backup_copy(storage_root, campaign_id, backup_id)?;
    let _still = hold_still(store, campaign_id).await?;
    if !check_backup(&file, campaign_id, &check_scratch(storage_root, &restore_id, "restore")).await? {
        return Err(damaged());
    }
    let folder = repair_folder(storage_root, campaign_id, &restore_id);
    let swapped = copy_and_swap(store, campaign_id, (&file, &backup), backup_id, &restore_id, &folder, stop);
    let revision = match swapped.await {
        Ok(revision) => revision,
        Err(error) => {
            let code = error.rejection().map(|refusal| refusal.code);
            // A stop is a test's crash, and an uncertain commit is settled from its receipt.
            if stop.is_none() && code.as_deref() != Some("campaign_repair_outcome_uncertain") {
                let _ = std::fs::remove_dir_all(&folder);
            }
            return Err(error);
        }
    };
    // The campaign is restored. A record that can't be renamed now is settled before the next swap.
    let _ = keep_backup(&folder);
    Ok(restored(revision, false))
}

fn damaged() -> StoreError {
    refused(DAMAGED, "campaign_backup_damaged")
}

/// Copy the campaign as it is into `folder`, then swap the backup at `file` in.
async fn copy_and_swap(
    store: &StoreHandle,
    campaign_id: &str,
    (file, backup): (&Path, &BackupRecord),
    backup_id: &str,
    restore_id: &str,
    folder: &Path,
    stop: Option<RestoreStep>,
) -> StoreResult<i64> {
    let stopped = |step| match stop {
        Some(stop) if stop == step => Err(StoreError::Other(format!("restore stopped after {step:?}"))),
        _ => Ok(()),
    };
    std::fs::create_dir_all(folder)?;
    let current = folder.join(CURRENT);
    let exported =
        crate::authority::portable::export_campaign_exact(store, campaign_id, &current, true).await?;
    sync_file(&current)?;
    let replaced = BackupRecord {
        made_at: crate::character_chat::now_isoformat(),
        replaced_by: ReplacedBy::Restore { restored_made_at: backup.made_at.clone() },
        file: CURRENT.to_owned(),
        sha256: file_sha256(&current).map_err(copy_error)?,
        revision: exported.captured_revision,
    };
    prepare_backup(folder, &replaced)?;
    stopped(RestoreStep::BackedUp)?;
    let staged = Arc::new(stage_campaign_archive_blocking(file.to_path_buf()).await?);
    let entry = LabelledEntryContent::new(LabelledEntry::RepairRestored {
        backup_id: backup_id.to_owned(),
        new_backup_id: restore_id.to_owned(),
    });
    let _operation = store.operation()?;
    let _lane = store.lanes().owner.acquire(campaign_id).await;
    let (id, expected_revision) = (restore_id.to_owned(), exported.captured_revision);
    let swapped = store
        .call(move |store| {
            store.swap_campaign(&CampaignSwap {
                repair_id: &id,
                staged: &staged,
                expected_revision,
                backup_id: &id,
                entry: &entry,
            })
        })
        .await
        .map_err(|error| match error.rejection().map(|refusal| refusal.code).as_deref() {
            None
            | Some(
                "campaign_repair_stale" | "campaign_repair_outcome_uncertain" | "campaign_repair_no_history",
            ) => error,
            // The verifiers refused what the check let through: the campaign is as it was.
            Some(_) => damaged(),
        })?;
    stopped(RestoreStep::Swapped)?;
    Ok(swapped.resulting_revision)
}
