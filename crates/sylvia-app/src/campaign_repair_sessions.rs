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

use crate::campaign_repair::{unpack_campaign_archive, RepairCopyError};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use sylvia_base::hash::sha256_hex;
use sylvia_base::Json;
use sylvia_domain::session::{ContentKind, SessionMessageKind};
use sylvia_domain::DomainError;
use sylvia_store::lanes::LaneGuard;
use sylvia_store::{StoreError, StoreHandle, StoreResult};

const REPAIRS: &str = "campaign-repairs";
const RECORD: &str = "repair.json";
/// The export a repair copy was made from, inside its repair's folder.
pub const ORIGINAL: &str = "original.sylvia-gm-campaign";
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
    /// The SHA-256 of the original export, which becomes the repair's backup.
    pub original_sha256: String,
}

/// The `campaign_repair_context` evidence the repair chat starts with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepairContext {
    pub kind: String,
    pub repair_id: String,
    pub campaign_id: String,
    pub captured_revision: i64,
    pub entry: RepairEntry,
}

impl RepairContext {
    /// The repair a chat message's content names, if it is a repair context.
    pub fn read(content: &Json) -> Option<Self> {
        let context: Self = serde_json::from_value(content.clone()).ok()?;
        (context.kind == ContentKind::CampaignRepairContext.as_str()).then_some(context)
    }
}

fn campaign_folder(storage_root: &Path, campaign_id: &str) -> PathBuf {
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

fn copy_error(error: RepairCopyError) -> StoreError {
    StoreError::Other(format!("Campaign repair copy failed: {error}"))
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
    std::fs::create_dir_all(&folder)?;
    let original = folder.join(ORIGINAL);
    // Exactly as saved: the campaign that needs a repair is one the ordinary export refuses.
    let exported = crate::authority::portable::export_campaign_exact(store, campaign_id, &original).await?;
    // The export is the backup if the repair is applied, so it is on disk before anything else.
    sync_file(&original)?;
    let original_sha256 = crate::campaign_repair::file_sha256(&original).map_err(copy_error)?;
    let workspace = workspace(storage_root, &session_id);
    crate::import_repair_sessions::check_private_path(storage_root, &workspace)?;
    unpack_campaign_archive(&original, &workspace, &folder.join(PRIVATE_RECORDS)).map_err(copy_error)?;
    let display_name: String = format!("Repair {campaign_id}").chars().take(120).collect();
    {
        let (session_id, provider_id, model_id) =
            (session_id.clone(), provider_id.to_owned(), model_id.to_owned());
        store
            .call(move |store| store.create_builder_chat(&session_id, &provider_id, &model_id, &display_name))
            .await?;
    }
    let context = RepairContext {
        kind: ContentKind::CampaignRepairContext.as_str().to_owned(),
        repair_id: repair_id.clone(),
        campaign_id: campaign_id.to_owned(),
        captured_revision: exported.captured_revision,
        entry: entry.clone(),
    };
    let evidence = serde_json::to_value(&context)
        .and_then(serde_json::from_value)
        .expect("a repair context is a JSON object");
    store
        .append_agent_message(
            &session_id,
            &format!("{repair_id}-context"),
            SessionMessageKind::Evidence,
            &evidence,
        )
        .await?;
    let record = RepairRecord {
        repair_id,
        campaign_id: campaign_id.to_owned(),
        session_id,
        captured_revision: exported.captured_revision,
        entry,
        original_sha256,
    };
    let encoded = serde_json::to_vec_pretty(&record).expect("a repair record is JSON");
    write_atomically(&campaign_folder(storage_root, campaign_id).join(RECORD), &encoded)?;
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
/// then the unused export and private records. A file that can't go yet doesn't matter to the
/// campaign, which is unlocked by then. [`crate::campaign_repair_apply::cancel_campaign_repair`]
/// decides whether a repair may be discarded.
pub(crate) fn discard_repair(storage_root: &Path, open: &RepairRecord) -> std::io::Result<()> {
    std::fs::remove_file(record_path(storage_root, &open.campaign_id))?;
    let _ = std::fs::remove_dir_all(repair_folder(storage_root, &open.campaign_id, &open.repair_id));
    Ok(())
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
