//! Starting and cancelling Builder's repair of a saved campaign, and the play lock an open repair
//! holds (`docs/design/campaign-repair.md` section 4).
//!
//! Everything a repair keeps outside the database lives in the campaign's own folder under the
//! storage root's `campaign-repairs`:
//!
//! - `repair.json`, the open repair's [`RepairRecord`]. While it exists the campaign is locked
//!   against play ([`is_repairing`]); it is written last when a repair starts and removed first
//!   when one is cancelled.
//! - `<repair_id>/original.sylvia-gm-campaign`, the campaign exactly as it was saved, damage
//!   included, which the copy was made from; never edited.
//! - `<repair_id>/provider-private.jsonl`, the GM's private records from that export, kept out of
//!   Builder's workspace.
//!
//! The repair chat is an ordinary Builder chat whose workspace is the unpacked repair folder. Its
//! first message is a `campaign_repair_context` evidence record naming the repair.

use crate::campaign_repair::{
    check_repair_folder, lacking_package_files, unpack_campaign_archive, RepairCheck, RepairCopyError,
    COPY_FOLDERS, MANIFEST, PACKAGE_FILES,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use sylvia_base::hash::sha256_hex;
use sylvia_base::Json;
use sylvia_domain::session::{ContentKind, SessionMessageKind};
use sylvia_domain::DomainError;
use sylvia_store::lanes::LaneGuard;
use sylvia_store::work::TransitionGuard;
use sylvia_store::{StoreError, StoreHandle, StoreResult};

pub(crate) const REPAIRS: &str = "campaign-repairs";
const RECORD: &str = "repair.json";
/// The export a repair copy was made from, inside its repair's folder.
pub const ORIGINAL: &str = "original.sylvia-gm-campaign";
/// The campaign as it was when a repair of one of its backups started, inside that repair's folder:
/// the version such a repair replaces. A restore keeps the version it replaces under the same name.
pub const CURRENT: &str = "current.sylvia-gm-campaign";
/// The chat a repair is being started in, kept until its record is written, so a start that was cut
/// short can be cleared.
pub(crate) const STARTING: &str = "starting-chat";
/// The GM's private records from that export, beside it.
pub const PRIVATE_RECORDS: &str = "provider-private.jsonl";
/// The one reason every refused command gives while a repair is open.
pub const REPAIRING: &str = "Builder is repairing this campaign";

/// Where the player asked for the repair, and what the chat starts from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RepairEntry {
    /// Opening the campaign failed.
    OpenFailed,
    /// A rules update refused the campaign; `snapshot` is the one the player tried to adopt.
    RulesUpdate { snapshot: String },
    /// The campaign menu, with the player's description of what's wrong.
    Menu { description: String },
    /// A version one of the campaign's repairs kept, which was damaged: Builder works on a copy of
    /// that version, and the campaign stays as it is until the player applies the repair.
    Backup { backup_id: String },
    /// A campaign file wouldn't import (`campaign_file_repair`): its name, and the refusal.
    ImportFailed { file_name: String, message: String },
}

/// An open repair, as `repair.json` records it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepairRecord {
    pub repair_id: String,
    pub campaign_id: String,
    /// The repair chat.
    pub session_id: String,
    /// The campaign revision the copy was taken at.
    pub captured_revision: i64,
    pub entry: RepairEntry,
    /// The SHA-256 of [`ORIGINAL`], the copy Builder works from.
    pub original_sha256: String,
    /// The campaign's revision in that copy: `captured_revision`, except in a backup's.
    pub copy_revision: i64,
    /// The SHA-256 of [`CURRENT`], when the copy is a backup's and not the campaign as it is.
    pub current_sha256: Option<String>,
}

impl RepairRecord {
    /// The file in the repair's folder that holds the campaign as it was when the repair started,
    /// which becomes the backup, and its SHA-256.
    pub(crate) fn backup(&self) -> (&'static str, &str) {
        match &self.current_sha256 {
            Some(sha256) => (CURRENT, sha256),
            None => (ORIGINAL, &self.original_sha256),
        }
    }
}

/// The `campaign_repair_context` evidence the repair chat starts with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepairContext {
    pub kind: String,
    pub repair_id: String,
    /// The saved campaign being repaired, or `None` when it is a file that wouldn't import, which
    /// becomes a new campaign.
    pub campaign_id: Option<String>,
    /// The saved campaign's revision when the copy was taken.
    pub captured_revision: Option<i64>,
    pub entry: RepairEntry,
}

impl RepairContext {
    /// The repair a chat message's content names, if it is a repair context.
    pub fn read(content: &Json) -> Option<Self> {
        let context: Self = serde_json::from_value(content.clone()).ok()?;
        (context.kind == ContentKind::CampaignRepairContext.as_str()).then_some(context)
    }

    /// The repair the chat `session_id` was opened for, if it was opened for one.
    pub async fn of_chat(store: &StoreHandle, session_id: &str) -> StoreResult<Option<Self>> {
        let context = store.session_context(session_id).await?;
        Ok(context.messages.iter().find_map(|message| Self::read(&Json::from(message.content().clone()))))
    }

    /// The folder holding this repair's original copy and private records.
    pub fn folder(&self, storage_root: &Path) -> PathBuf {
        match &self.campaign_id {
            Some(campaign_id) => repair_folder(storage_root, campaign_id, &self.repair_id),
            None => crate::campaign_file_repair::folder(storage_root, &self.repair_id),
        }
    }

    /// Whether the repair can still go on: it hasn't been applied or cancelled.
    pub fn is_open(&self, storage_root: &Path) -> bool {
        match &self.campaign_id {
            Some(campaign_id) => matches!(
                open_repair(storage_root, campaign_id),
                Ok(Some(open)) if open.repair_id == self.repair_id
            ),
            None => self.folder(storage_root).join(ORIGINAL).is_file(),
        }
    }

    /// The first message of the repair's chat.
    pub(crate) async fn save_to(&self, store: &StoreHandle, session_id: &str) -> StoreResult<()> {
        let evidence = serde_json::to_value(self)
            .and_then(serde_json::from_value)
            .expect("a repair context is a JSON object");
        let message_id = format!("{}-context", self.repair_id);
        store.append_agent_message(session_id, &message_id, SessionMessageKind::Evidence, &evidence).await?;
        Ok(())
    }
}

pub(crate) fn campaign_folder(storage_root: &Path, campaign_id: &str) -> PathBuf {
    storage_root.join(REPAIRS).join(campaign_id)
}

/// The folder holding one repair's original export and private records.
pub fn repair_folder(storage_root: &Path, campaign_id: &str, repair_id: &str) -> PathBuf {
    campaign_folder(storage_root, campaign_id).join(repair_id)
}

/// Where the checks' disposable stores live, outside every campaign's repair folder.
const CHECKS: &str = ".repair-checks";

/// A short scratch folder for one of the repair's checks, `purpose` naming which. The check opens
/// a whole store there, and SQLite's own file names must fit Windows' 260-character limit, which
/// the repair's folder, deep under the storage root, leaves too little room for. The check
/// removes it when it ends, so nothing of a campaign's stays there after a check.
pub fn check_scratch(storage_root: &Path, repair_id: &str, purpose: &str) -> PathBuf {
    let short = sha256_hex(repair_id.as_bytes());
    storage_root.join(CHECKS).join(format!("{}-{purpose}", &short[..12]))
}

/// Remove every check's scratch folder: at start-up no check is running, so any left is from a
/// check a crash cut short.
pub fn clear_check_scratch(storage_root: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(storage_root.join(CHECKS)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Whether `campaign_id` has an open repair, which locks it against play.
pub fn is_repairing(storage_root: &Path, campaign_id: &str) -> bool {
    campaign_folder(storage_root, campaign_id).join(RECORD).is_file()
}

/// Whether any campaign has an open repair, so a caller can skip looking up which.
pub fn any_repairing(storage_root: &Path) -> bool {
    std::fs::read_dir(storage_root.join(REPAIRS))
        .map(|entries| entries.flatten().any(|entry| entry.path().join(RECORD).is_file()))
        .unwrap_or(false)
}

/// The campaign's open repair.
pub fn open_repair(storage_root: &Path, campaign_id: &str) -> Result<Option<RepairRecord>, RepairCopyError> {
    let path = campaign_folder(storage_root, campaign_id).join(RECORD);
    let data = match std::fs::read(&path) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    serde_json::from_slice(&data).map(Some).map_err(|error| RepairCopyError::Unreadable(error.to_string()))
}

pub(crate) fn copy_error(error: RepairCopyError) -> StoreError {
    match error {
        RepairCopyError::Io(error) => error.into(),
        other => StoreError::Other(format!("Campaign repair copy failed: {other}")),
    }
}

/// Unpack `original`, in the repair folder `folder`, into the chat's workspace, open the chat and
/// give it its context.
pub(crate) async fn open_repair_chat(
    store: &StoreHandle,
    storage_root: &Path,
    original: &Path,
    context: &RepairContext,
    session_id: &str,
    display_name: &str,
    model: (&str, &str),
) -> StoreResult<()> {
    let workspace = workspace(storage_root, session_id);
    crate::import_repair_sessions::check_private_path(storage_root, &workspace)?;
    let private = context.folder(storage_root).join(PRIVATE_RECORDS);
    unpack_campaign_archive(original, &workspace, &private).map_err(copy_error)?;
    let (chat, provider_id, model_id) = (session_id.to_owned(), model.0.to_owned(), model.1.to_owned());
    let display_name: String = display_name.chars().take(120).collect();
    store.call(move |store| store.create_builder_chat(&chat, &provider_id, &model_id, &display_name)).await?;
    context.save_to(store, session_id).await
}

/// Put beside the repair's original copy each package file it lacks that this Sylvia's library
/// holds whole, for the pack to use. A file imported since the last check is found by the next.
pub async fn collect_package_files(store: &StoreHandle, workspace: &Path, folder: &Path) -> StoreResult<()> {
    let lacking = lacking_package_files(workspace, &folder.join(ORIGINAL)).map_err(copy_error)?;
    for sha256 in lacking {
        let wanted = sha256.clone();
        let Some(data) = store.call(move |store| store.whole_package_file(&wanted)).await? else { continue };
        let supplied = folder.join(PACKAGE_FILES);
        std::fs::create_dir_all(&supplied)?;
        std::fs::write(supplied.join(sha256), data)?;
    }
    Ok(())
}

/// The package snapshot of the rules update that refused the campaign, exported for the check.
/// `None` for a repair that didn't start from an update, and for a snapshot deleted since, which
/// can no longer be adopted.
async fn refused_update(store: &StoreHandle, entry: &RepairEntry) -> StoreResult<Option<Vec<u8>>> {
    let RepairEntry::RulesUpdate { snapshot } = entry else { return Ok(None) };
    let installed = store.call(|store| store.package_candidates()).await?;
    if !installed.iter().any(|candidate| candidate.candidate_id() == snapshot) {
        return Ok(None);
    }
    let mut archive = Vec::new();
    crate::authority::portable::export_package_candidate(store, snapshot, &mut archive).await?;
    Ok(Some(archive))
}

/// The whole check on an open repair's copy, with every package file this Sylvia can supply.
pub async fn check_open_repair(
    store: &StoreHandle,
    entry: &RepairEntry,
    workspace: &Path,
    folder: &Path,
    scratch: &Path,
) -> StoreResult<RepairCheck> {
    collect_package_files(store, workspace, folder).await?;
    let update = refused_update(store, entry).await?;
    check_repair_folder(
        workspace,
        &folder.join(ORIGINAL),
        &folder.join(PRIVATE_RECORDS),
        scratch,
        update.as_deref(),
    )
    .await
    .map_err(copy_error)
}

/// The repair chat's workspace, as every Builder chat's.
pub fn workspace(storage_root: &Path, session_id: &str) -> PathBuf {
    storage_root.join("builder-chats").join(session_id)
}

/// Start a repair of `campaign_id`, or return the open one: copy the campaign exactly as it
/// is saved, unpack it into a new Builder chat's workspace, give the chat its context, and write
/// the repair record that locks the campaign. `nonce` makes the repair's identity unique to this
/// request; the owner passes its operation id.
pub async fn start_campaign_repair(
    store: &StoreHandle,
    storage_root: &Path,
    campaign_id: &str,
    entry: RepairEntry,
    nonce: &str,
    provider_id: &str,
    model_id: &str,
) -> StoreResult<RepairRecord> {
    let _lane = repair_lane(store, campaign_id).await;
    if let Some(open) = open_repair(storage_root, campaign_id).map_err(copy_error)? {
        return Ok(open);
    }
    let digest = sha256_hex(serde_json::json!([campaign_id, nonce]).to_string().as_bytes());
    let repair_id = format!("repair-{}", &digest[..24]);
    let session_id = format!("session-builder-{}", &digest[24..48]);
    let folder = repair_folder(storage_root, campaign_id, &repair_id);
    // A turn still running could change the campaign after its copy is taken.
    let _still = hold_still(store, campaign_id).await?;
    crate::campaign_repair_backups::settle_backups(store, storage_root, campaign_id).await?;
    let started = copy_and_lock(
        store,
        storage_root,
        campaign_id,
        entry,
        (&repair_id, &session_id),
        (provider_id, model_id),
    )
    .await;
    if started.is_err() {
        // A start that failed, on a full disk say, leaves the campaign unlocked and no copy behind.
        let _ = std::fs::remove_file(record_path(storage_root, campaign_id));
        forget_start(store, storage_root, &folder, &session_id).await;
    }
    started
}

/// Hold off new work in the campaign, or refuse while any is running.
pub(crate) async fn hold_still(store: &StoreHandle, campaign_id: &str) -> StoreResult<TransitionGuard> {
    store.lanes().work.reserve_transition(campaign_id).await.map_err(|_| {
        DomainError::command_rejected_with(
            "Something is still running in this campaign. Wait for it to finish, or stop it, then try again",
            "campaign_work_in_progress",
            Vec::new(),
        )
        .into()
    })
}

/// Clear what a repair that couldn't start left: its folder, its chat and the chat's workspace.
pub(crate) async fn forget_start(store: &StoreHandle, storage_root: &Path, folder: &Path, session_id: &str) {
    let _ = std::fs::remove_dir_all(folder);
    let chat = session_id.to_owned();
    // The chat's own deletion takes the workspace with it; a chat never made has none to delete.
    if store.call(move |store| store.delete_builder_chat(&chat)).await.is_err() {
        let _ = std::fs::remove_dir_all(workspace(storage_root, session_id));
    }
}

/// Copy the campaign, open the repair chat and write the record that locks the campaign.
async fn copy_and_lock(
    store: &StoreHandle,
    storage_root: &Path,
    campaign_id: &str,
    entry: RepairEntry,
    (repair_id, session_id): (&str, &str),
    model: (&str, &str),
) -> StoreResult<RepairRecord> {
    let folder = repair_folder(storage_root, campaign_id, repair_id);
    std::fs::create_dir_all(&folder)?;
    write_atomically(&folder.join(STARTING), session_id.as_bytes())?;
    let original = folder.join(ORIGINAL);
    let chosen = match &entry {
        RepairEntry::Backup { backup_id } => {
            Some(crate::campaign_repair_backups::backup_copy(storage_root, campaign_id, backup_id)?)
        }
        _ => None,
    };
    let saved = if chosen.is_some() { folder.join(CURRENT) } else { original.clone() };
    // Exactly as saved: the campaign that needs a repair is one the ordinary export refuses.
    let exported =
        crate::authority::portable::export_campaign_exact(store, campaign_id, &saved, true).await?;
    // The export is the backup if the repair is applied, so it is on disk before anything else.
    sync_file(&saved)?;
    let saved_sha256 = crate::campaign_repair::file_sha256(&saved).map_err(copy_error)?;
    let (original_sha256, copy_revision, current_sha256) = match chosen {
        None => (saved_sha256, exported.captured_revision, None),
        Some((file, backup)) => {
            std::fs::copy(&file, &original)?;
            sync_file(&original)?;
            let sha256 = crate::campaign_repair::file_sha256(&original).map_err(copy_error)?;
            (sha256, backup.revision, Some(saved_sha256))
        }
    };
    let context = RepairContext {
        kind: ContentKind::CampaignRepairContext.as_str().to_owned(),
        repair_id: repair_id.to_owned(),
        campaign_id: Some(campaign_id.to_owned()),
        captured_revision: Some(exported.captured_revision),
        entry: entry.clone(),
    };
    let named = campaign_id.to_owned();
    let name = store
        .call(|store| store.campaign_index_entries())
        .await?
        .into_iter()
        .find(|campaign| campaign.campaign_id == named)
        .map_or_else(|| "Repair".to_owned(), |campaign| format!("Repair {}", campaign.display_name));
    open_repair_chat(store, storage_root, &original, &context, session_id, &name, model).await?;
    let record = RepairRecord {
        repair_id: repair_id.to_owned(),
        campaign_id: campaign_id.to_owned(),
        session_id: session_id.to_owned(),
        captured_revision: exported.captured_revision,
        entry,
        original_sha256,
        copy_revision,
        current_sha256,
    };
    let encoded = serde_json::to_vec_pretty(&record).expect("a repair record is JSON");
    write_atomically(&campaign_folder(storage_root, campaign_id).join(RECORD), &encoded)?;
    // The record names the chat from here on.
    let _ = std::fs::remove_file(folder.join(STARTING));
    Ok(record)
}

/// Write `data` beside `path` and rename it into place, so the file is whole or absent.
pub(crate) fn write_atomically(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let staged = path.with_extension("json.tmp");
    std::fs::write(&staged, data)?;
    sync_file(&staged)?;
    std::fs::rename(&staged, path)?;
    sync_folder(path.parent().unwrap_or(path))
}

/// Flush a file's contents to disk. Windows flushes only through a handle that may write, so the
/// file is opened for writing, without truncating it.
pub(crate) fn sync_file(path: &Path) -> std::io::Result<()> {
    std::fs::OpenOptions::new().write(true).open(path)?.sync_all()
}

/// Flush a folder's entries to disk, so a file renamed into it stays after a crash. Windows has no
/// folder handle to flush; NTFS journals the rename itself.
pub(crate) fn sync_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    std::fs::File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// The record file of `campaign_id`'s open repair.
pub(crate) fn record_path(storage_root: &Path, campaign_id: &str) -> PathBuf {
    campaign_folder(storage_root, campaign_id).join(RECORD)
}

/// Remove everything the campaign's repairs keep, backups included: for a campaign that is being
/// deleted. A campaign with no repairs has nothing to remove.
pub fn remove_campaign_repairs(storage_root: &Path, campaign_id: &str) -> std::io::Result<()> {
    match std::fs::remove_dir_all(campaign_folder(storage_root, campaign_id)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// The campaigns with an open repair record.
pub(crate) fn repairing_campaigns(storage_root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(storage_root.join(REPAIRS)) else { return Vec::new() };
    let mut campaigns: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().join(RECORD).is_file())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .collect();
    campaigns.sort();
    campaigns
}

/// Discard an open repair that was never applied: remove its record, which unlocks the campaign,
/// then the unused export and private records, and the copy in its chat. A file that can't go yet doesn't matter to the
/// campaign, which is unlocked by then. [`crate::campaign_repair_apply::cancel_campaign_repair`]
/// decides whether a repair may be discarded.
pub(crate) fn discard_repair(storage_root: &Path, open: &RepairRecord) -> std::io::Result<()> {
    std::fs::remove_file(record_path(storage_root, &open.campaign_id))?;
    let _ = std::fs::remove_dir_all(repair_folder(storage_root, &open.campaign_id, &open.repair_id));
    clear_copy(storage_root, &open.session_id);
    Ok(())
}

/// Remove the campaign's copy from a repair chat's workspace once the repair is over. The chat and
/// any file Builder made beside the copy stay.
pub(crate) fn clear_copy(storage_root: &Path, session_id: &str) {
    let workspace = workspace(storage_root, session_id);
    for folder in COPY_FOLDERS {
        let _ = std::fs::remove_dir_all(workspace.join(folder));
    }
    let _ = std::fs::remove_file(workspace.join(MANIFEST));
}

/// The lane that starting, applying and cancelling a campaign's repair take in turn, so that none
/// of them removes or replaces files another is using. It isn't the campaign's own lane, which an
/// apply takes inside it for the swap.
pub(crate) async fn repair_lane(store: &StoreHandle, campaign_id: &str) -> LaneGuard {
    store.lanes().owner.acquire(&format!("campaign-repair:{campaign_id}")).await
}

/// The refusal every campaign-changing command gets while the campaign is being repaired.
pub fn repairing_refusal() -> DomainError {
    DomainError::command_rejected_with(REPAIRING, "campaign_repair_open", Vec::new())
}
