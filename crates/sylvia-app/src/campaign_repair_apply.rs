//! Applying Builder's repair of a saved campaign, and finishing an apply that a restart
//! interrupted (`docs/design/campaign-repair.md` section 4, "Review, swap and backup").
//!
//! The order is backup, swap, unlock:
//!
//! 1. The original export, written when the repair started, is the backup. Apply checks it is the
//!    file the repair record names and flushes it to disk before anything changes.
//! 2. One store transaction swaps the repaired copy in as a `repair_campaign` lifecycle operation:
//!    the receipt (naming the backup), the history entry and the new revision commit together or
//!    not at all.
//! 3. Removing the repair record unlocks the campaign.
//!
//! A restart between 2 and 3 leaves a repaired campaign that is still locked; start-up finds the
//! receipt and unlocks it ([`finish_applied_repairs`]), and so does pressing Apply again. A
//! restart before 2 leaves the original campaign, locked, with the repair still open.

use crate::campaign_file_repair::{active_builder_chats, discard_campaign_file_repair};
use crate::campaign_repair::{
    file_sha256, pack_repair_folder, repair_changes, RepairCopyError, PACKAGE_FILES,
};
use crate::campaign_repair_backups::{
    keep_backup, prepare_backup, settle_all_backups, BackupRecord, ReplacedBy,
};
use crate::campaign_repair_sessions::{
    check_open_repair, check_scratch, clear_copy, copy_error, discard_repair, open_repair, record_path,
    repair_folder, repair_lane, repairing_campaigns, sync_file, workspace, write_atomically, RepairContext,
    RepairEntry, RepairRecord, ORIGINAL, PRIVATE_RECORDS,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_domain::session::{LabelledEntry, LabelledEntryContent};
use sylvia_domain::DomainError;
use sylvia_store::private_records;
use sylvia_store::recovery_graph::CampaignSwap;
use sylvia_store::recovery_staging::stage_campaign_archive_blocking;
use sylvia_store::{StoreError, StoreHandle, StoreResult};

/// Builder's proposal, beside the backup in the repair's folder.
pub const PROPOSAL: &str = "proposal.json";
/// The packed repaired copy, kept only while it is applied.
pub const REPAIRED: &str = "repaired.sylvia-gm-campaign";
pub(crate) const APPLY_CHECK: &str = "apply";

/// What Builder proposed: its summary, and the exact copy the passing check packed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepairProposal {
    pub summary: String,
    pub archive_sha256: String,
}

/// Save Builder's proposal for the repair whose folder is `folder`.
pub fn write_proposal(folder: &Path, proposal: &RepairProposal) -> std::io::Result<()> {
    let encoded = serde_json::to_vec_pretty(proposal).expect("a proposal is JSON");
    write_atomically(&folder.join(PROPOSAL), &encoded)
}

/// The proposal saved for the repair whose folder is `folder`, if Builder has made one.
pub fn read_proposal(folder: &Path) -> Result<Option<RepairProposal>, RepairCopyError> {
    let data = match std::fs::read(folder.join(PROPOSAL)) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    serde_json::from_slice(&data).map(Some).map_err(|error| RepairCopyError::Unreadable(error.to_string()))
}

/// What applying a repair did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppliedRepair {
    pub repair_id: String,
    pub campaign_id: String,
    /// The repair chat, which stays as the record of what was done.
    pub session_id: String,
    /// The backup the original was kept as; its id is the repair's.
    pub backup_id: String,
    pub summary: String,
    pub changed_files: Vec<String>,
    pub resulting_revision: i64,
    /// The swap had already committed, before a restart or an earlier Apply could unlock the
    /// campaign; this Apply only unlocked it.
    pub already_applied: bool,
}

pub(crate) fn refused(message: &str, code: &str) -> StoreError {
    DomainError::command_rejected_with(message, code, Vec::new()).into()
}

/// The files a repair changed, as the repair folder names them.
fn changed_files(original: &Path, folder: &Path, private: &Path) -> Result<Vec<String>, RepairCopyError> {
    let changes = repair_changes(original, folder, private)?;
    let files: BTreeSet<String> = changes
        .rows
        .iter()
        .map(|change| {
            if change.table == private_records::TABLE {
                PRIVATE_RECORDS.to_owned()
            } else {
                format!("authority/{}.jsonl", change.table)
            }
        })
        .collect();
    Ok(files.into_iter().collect())
}

/// Keep an applied repair's backup and unlock its campaign, then clear what only the apply needed. The backup
/// and the proposal stay; the check removed its own scratch. Once the campaign is unlocked the
/// repair is done, whether or not the rest can be cleared now.
fn unlock(storage_root: &Path, record: &RepairRecord) -> std::io::Result<()> {
    keep_backup(&repair_folder(storage_root, &record.campaign_id, &record.repair_id))?;
    std::fs::remove_file(record_path(storage_root, &record.campaign_id))?;
    let folder = repair_folder(storage_root, &record.campaign_id, &record.repair_id);
    for leftover in [REPAIRED, PRIVATE_RECORDS] {
        let _ = std::fs::remove_file(folder.join(leftover));
    }
    // A repair of a backup worked on a copy of it; the backup itself is still in its own folder.
    if record.backup().0 != ORIGINAL {
        let _ = std::fs::remove_file(folder.join(ORIGINAL));
    }
    let _ = std::fs::remove_dir_all(folder.join(PACKAGE_FILES));
    clear_copy(storage_root, &record.session_id);
    Ok(())
}

/// The summary and changed files the history entry of `record`'s repair carries.
fn applied(
    record: &RepairRecord,
    proposal: RepairProposal,
    changed_files: Vec<String>,
    revision: i64,
    already: bool,
) -> AppliedRepair {
    AppliedRepair {
        repair_id: record.repair_id.clone(),
        campaign_id: record.campaign_id.clone(),
        session_id: record.session_id.clone(),
        backup_id: record.repair_id.clone(),
        summary: proposal.summary,
        changed_files,
        resulting_revision: revision,
        already_applied: already,
    }
}

/// A step of an apply, after which a test can stop it as if Sylvia closed there.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyStep {
    /// The check reran and passed.
    Checked,
    /// The backup is flushed in its final place.
    BackedUp,
    /// The repaired copy is packed beside it.
    Packed,
    /// The swap committed; the campaign is still locked.
    Swapped,
}

fn stop_after(stop: Option<ApplyStep>, step: ApplyStep) -> StoreResult<()> {
    if stop == Some(step) {
        return Err(StoreError::Other(format!("apply stopped after {step:?}")));
    }
    Ok(())
}

/// Apply the campaign's open repair: rerun the whole check on the repair copy, confirm it is the
/// copy Builder proposed, flush the backup, swap the copy in, then unlock. A repair whose swap
/// already committed is only unlocked.
pub async fn apply_campaign_repair(
    store: &StoreHandle,
    storage_root: &Path,
    campaign_id: &str,
) -> StoreResult<AppliedRepair> {
    apply_campaign_repair_until(store, storage_root, campaign_id, None).await
}

/// [`apply_campaign_repair`], stopped after `stop` as if Sylvia closed there.
#[doc(hidden)]
pub async fn apply_campaign_repair_until(
    store: &StoreHandle,
    storage_root: &Path,
    campaign_id: &str,
    stop: Option<ApplyStep>,
) -> StoreResult<AppliedRepair> {
    let _repair = repair_lane(store, campaign_id).await;
    let Some(record) = open_repair(storage_root, campaign_id).map_err(copy_error)? else {
        return Err(refused("The campaign has no open repair", "campaign_repair_not_open"));
    };
    let folder = repair_folder(storage_root, campaign_id, &record.repair_id);
    let proposal = read_proposal(&folder)
        .map_err(copy_error)?
        .ok_or_else(|| refused("Builder hasn't proposed this repair yet", "campaign_repair_not_proposed"))?;
    let repair_id = record.repair_id.clone();
    if let Some(receipt) = store.call(move |store| store.campaign_repair_receipt(&repair_id)).await? {
        unlock(storage_root, &record)?;
        return Ok(applied(&record, proposal, Vec::new(), receipt.resulting_revision, true));
    }
    let original = folder.join(ORIGINAL);
    let private = folder.join(PRIVATE_RECORDS);
    let copy = workspace(storage_root, &record.session_id);
    let scratch = check_scratch(storage_root, &record.repair_id, APPLY_CHECK);
    check_proposed(store, &record.entry, &copy, &folder, &scratch, &proposal).await?;
    stop_after(stop, ApplyStep::Checked)?;
    // Backup first: the export of the campaign as it is, already in its final place.
    let (backup_file, backup_sha256) = record.backup();
    let backup = folder.join(backup_file);
    if file_sha256(&backup).map_err(copy_error)? != backup_sha256 {
        return Err(refused(
            "The repair's backup isn't the export it was made from",
            "campaign_repair_backup_changed",
        ));
    }
    sync_file(&backup)?;
    prepare_backup(
        &folder,
        &BackupRecord {
            made_at: crate::character_chat::now_isoformat(),
            replaced_by: ReplacedBy::Repair { summary: proposal.summary.clone() },
            file: backup_file.to_owned(),
            sha256: backup_sha256.to_owned(),
            revision: record.captured_revision,
        },
    )?;
    stop_after(stop, ApplyStep::BackedUp)?;
    let repaired = pack_proposed(&copy, &folder, &proposal)?;
    stop_after(stop, ApplyStep::Packed)?;
    let files = changed_files(&original, &copy, &private).map_err(copy_error)?;
    let staged = Arc::new(stage_campaign_archive_blocking(repaired.clone()).await?);
    if staged.captured_revision != record.copy_revision {
        return Err(refused(
            "The repair copy names a revision of the campaign that isn't the one it was made from",
            "campaign_repair_stale",
        ));
    }
    let entry = LabelledEntryContent::new(LabelledEntry::BuilderRepair {
        summary: proposal.summary.clone(),
        backup_id: record.repair_id.clone(),
        changed_files: files.clone(),
    });
    let swapped = {
        let _operation = store.operation()?;
        let _lane = store.lanes().owner.acquire(campaign_id).await;
        let (repair_id, expected_revision) = (record.repair_id.clone(), record.captured_revision);
        store
            .call(move |store| {
                store.swap_campaign(&CampaignSwap {
                    repair_id: &repair_id,
                    staged: &staged,
                    expected_revision,
                    backup_id: &repair_id,
                    entry: &entry,
                })
            })
            .await?
    };
    stop_after(stop, ApplyStep::Swapped)?;
    unlock(storage_root, &record)?;
    Ok(applied(&record, proposal, files, swapped.resulting_revision, false))
}

fn outdated() -> StoreError {
    refused(
        "Builder changed the copy after proposing it; ask Builder to propose it again",
        "campaign_repair_proposal_outdated",
    )
}

/// Rerun the whole check on the repair copy, and confirm it is the copy Builder proposed.
pub(crate) async fn check_proposed(
    store: &StoreHandle,
    entry: &RepairEntry,
    copy: &Path,
    folder: &Path,
    scratch: &Path,
    proposal: &RepairProposal,
) -> StoreResult<()> {
    let check = check_open_repair(store, entry, copy, folder, scratch).await?;
    if !check.passes() {
        return Err(refused(
            "The repair copy no longer passes Sylvia's checks",
            "campaign_repair_check_failed",
        ));
    }
    if check.archive_sha256.as_deref() != Some(proposal.archive_sha256.as_str()) {
        return Err(outdated());
    }
    Ok(())
}

/// Pack the copy Builder proposed into the repair's folder.
pub(crate) fn pack_proposed(copy: &Path, folder: &Path, proposal: &RepairProposal) -> StoreResult<PathBuf> {
    let repaired = folder.join(REPAIRED);
    pack_repair_folder(copy, &folder.join(ORIGINAL), &folder.join(PRIVATE_RECORDS), &repaired)
        .map_err(copy_error)?;
    if file_sha256(&repaired).map_err(copy_error)? != proposal.archive_sha256 {
        return Err(outdated());
    }
    Ok(repaired)
}

/// What cancelling a campaign's repair did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CancelOutcome {
    /// No repair was open.
    NotOpen,
    /// The repair was discarded; the campaign is as it was before it.
    Cancelled(RepairRecord),
    /// The repair had already been applied and only the unlock was missing, so there was nothing
    /// to cancel. The campaign is unlocked, and its backup is kept.
    AlreadyApplied(RepairRecord),
}

/// End the campaign's open repair and unlock the campaign. A repair that was never applied is
/// discarded with its unused export. One whose swap committed is only unlocked: its export is the
/// player's backup by then. The chat is left for the caller to archive.
pub async fn cancel_campaign_repair(
    store: &StoreHandle,
    storage_root: &Path,
    campaign_id: &str,
) -> StoreResult<CancelOutcome> {
    let _repair = repair_lane(store, campaign_id).await;
    let Some(record) = open_repair(storage_root, campaign_id).map_err(copy_error)? else {
        return Ok(CancelOutcome::NotOpen);
    };
    let repair_id = record.repair_id.clone();
    if store.call(move |store| store.campaign_repair_receipt(&repair_id)).await?.is_some() {
        unlock(storage_root, &record)?;
        return Ok(CancelOutcome::AlreadyApplied(record));
    }
    discard_repair(storage_root, &record)?;
    Ok(CancelOutcome::Cancelled(record))
}

/// End the repair `context` names, without applying it: what archiving or deleting its chat,
/// `session_id`, means. A repair that is already over is left as it is.
pub async fn end_repair(
    store: &StoreHandle,
    storage_root: &Path,
    session_id: &str,
    context: &RepairContext,
) -> StoreResult<()> {
    if !context.is_open(storage_root) {
        return Ok(());
    }
    match &context.campaign_id {
        Some(campaign_id) => cancel_campaign_repair(store, storage_root, campaign_id).await.map(|_| ()),
        None => {
            discard_campaign_file_repair(store, storage_root, &context.repair_id).await?;
            clear_copy(storage_root, session_id);
            Ok(())
        }
    }
}

/// At start-up, unlock every campaign whose repair committed before its record was removed, and
/// every one whose repair chat is archived or gone, which ends the repair unapplied. Any other
/// repair stays open. Then finish or clear what a start or a restore cut short left. Returns the
/// campaigns unlocked.
pub async fn finish_applied_repairs(store: &StoreHandle, storage_root: &Path) -> StoreResult<Vec<String>> {
    let mut finished = Vec::new();
    let mut chats: Option<Vec<String>> = None;
    for campaign_id in repairing_campaigns(storage_root) {
        let Some(record) = open_repair(storage_root, &campaign_id).map_err(copy_error)? else { continue };
        let repair_id = record.repair_id.clone();
        if store.call(move |store| store.campaign_repair_receipt(&repair_id)).await?.is_some() {
            unlock(storage_root, &record)?;
            finished.push(campaign_id);
            continue;
        }
        let active = match chats.take() {
            Some(chats) => chats,
            None => active_builder_chats(store).await?,
        };
        if !active.contains(&record.session_id) {
            discard_repair(storage_root, &record)?;
            finished.push(campaign_id);
        }
        chats = Some(active);
    }
    settle_all_backups(store, storage_root).await;
    Ok(finished)
}

/// Whether the campaign's open repair was applied before and is waiting to be unlocked, or was
/// tried and didn't change the campaign: what the repair chat tells the player when it reopens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenRepairState {
    /// Not applied yet, and no apply was cut short.
    Open,
    /// An apply was cut short before its swap committed; the campaign is unchanged.
    ApplyInterrupted,
}

/// The open repair's state, read from what an apply leaves behind.
pub fn open_repair_state(storage_root: &Path, record: &RepairRecord) -> OpenRepairState {
    let folder = repair_folder(storage_root, &record.campaign_id, &record.repair_id);
    if folder.join(REPAIRED).exists() {
        OpenRepairState::ApplyInterrupted
    } else {
        OpenRepairState::Open
    }
}
