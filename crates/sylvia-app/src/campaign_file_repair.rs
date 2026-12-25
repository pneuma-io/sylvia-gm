//! Builder's repair of a campaign file that won't import (`docs/design/campaign-repair.md`
//! section 4). There is no saved campaign to lock or swap: the repaired copy is imported as a new
//! campaign, and the file the player chose is never touched.
//!
//! Under the storage root's `campaign-file-repairs`:
//!
//! - `refused/` holds a copy of the last file Sylvia refused, while Fix with Builder is on offer
//!   for it. The copy is Sylvia's own because the player's file may be gone by then: one picked in
//!   a browser is an upload that is deleted with its import. The next import replaces it and
//!   start-up clears it.
//! - `<repair_id>/` is an open repair's folder, laid out as a saved campaign's repair is
//!   ([`crate::campaign_repair_sessions`]). The repair is over when it goes.

use crate::campaign_repair::{original_campaign_id, RepairCopyError};
use crate::campaign_repair_apply::{check_proposed, pack_proposed, read_proposal, refused, APPLY_CHECK};
use crate::campaign_repair_sessions::{
    check_scratch, copy_error, forget_start, open_repair_chat, sync_file, workspace, write_atomically,
    RepairContext, RepairEntry, ORIGINAL,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use sylvia_base::hash::sha256_hex;
use sylvia_base::CodedError;
use sylvia_domain::session::{ContentKind, SessionStatus};
use sylvia_store::lanes::LaneGuard;
use sylvia_store::{StoreError, StoreHandle, StoreResult};

const FILE_REPAIRS: &str = "campaign-file-repairs";
const REFUSED: &str = "refused";
const OFFER: &str = "offer.json";

/// A refused campaign file Builder can work on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileRepairOffer {
    /// The import that was refused, as the page named it.
    pub recovery_id: String,
    pub file_name: String,
    /// The import's own refusal.
    pub message: String,
}

/// The folder of one file's repair.
pub fn folder(storage_root: &Path, repair_id: &str) -> PathBuf {
    storage_root.join(FILE_REPAIRS).join(repair_id)
}

fn refused_folder(storage_root: &Path) -> PathBuf {
    storage_root.join(FILE_REPAIRS).join(REFUSED)
}

fn remove_folder(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Holding, starting and applying file repairs take turns.
async fn lane(store: &StoreHandle) -> LaneGuard {
    store.lanes().owner.acquire("campaign-file-repair").await
}

/// Whether the import refused the file for what is in it, bytes that no longer read included. A
/// limit, a disk failure or a campaign that is already here is not something a repair of the file
/// can change.
fn refused_for_its_contents(error: &CodedError) -> bool {
    error.code.starts_with("portable_export_invalid")
        // How a ZIP member's own bytes fail to read: its checksum, or its compressed data.
        || matches!(error.error_type, Some("BadZipFile" | "EOFError" | "error"))
}

/// Keep a copy of `source`, which an import just refused with `error`, if Builder could work on
/// it: it opens as a campaign file and its saved rows can be read, a newer Sylvia didn't write it,
/// and its campaign isn't already here. Whatever was held before goes.
pub async fn hold_refused_file(
    store: &StoreHandle,
    storage_root: &Path,
    recovery_id: &str,
    source: &Path,
    error: &CodedError,
) -> StoreResult<Option<FileRepairOffer>> {
    let _lane = lane(store).await;
    let held = refused_folder(storage_root);
    remove_folder(&held)?;
    if !refused_for_its_contents(error) || sylvia_store::recovery_staging::is_newer_refusal(error) {
        return Ok(None);
    }
    let (file, copy) = (source.to_owned(), held.join(ORIGINAL));
    let copied = tokio::task::spawn_blocking(move || -> Result<Option<String>, RepairCopyError> {
        let campaign_id = original_campaign_id(&file)?;
        std::fs::create_dir_all(copy.parent().expect("a held file has a folder"))?;
        std::fs::copy(&file, &copy)?;
        Ok(campaign_id)
    })
    .await
    .map_err(|error| StoreError::Other(error.to_string()))?;
    let campaign_id = match copied {
        Ok(campaign_id) => campaign_id,
        Err(error) => {
            let _ = remove_folder(&held);
            return match error {
                RepairCopyError::Io(error) => Err(error.into()),
                _ => Ok(None),
            };
        }
    };
    if let Some(campaign_id) = campaign_id {
        if store.call(move |store| store.holds_campaign(&campaign_id)).await? {
            remove_folder(&held)?;
            return Ok(None);
        }
    }
    let offer = FileRepairOffer {
        recovery_id: recovery_id.to_owned(),
        file_name: source.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
        message: error.message.clone(),
    };
    let encoded = serde_json::to_vec_pretty(&offer).expect("an offer is JSON");
    write_atomically(&held.join(OFFER), &encoded)?;
    Ok(Some(offer))
}

/// The refused file held for the import `recovery_id`, if Fix with Builder is on offer for it.
pub fn offered(storage_root: &Path, recovery_id: &str) -> Option<FileRepairOffer> {
    let data = std::fs::read(refused_folder(storage_root).join(OFFER)).ok()?;
    let offer: FileRepairOffer = serde_json::from_slice(&data).ok()?;
    (offer.recovery_id == recovery_id).then_some(offer)
}

/// Start a repair of the file held for the import `recovery_id`, in a new Builder chat whose id is
/// answered. The same request again answers the same chat; `nonce` makes the repair's identity
/// unique to this request.
pub async fn start_campaign_file_repair(
    store: &StoreHandle,
    storage_root: &Path,
    recovery_id: &str,
    nonce: &str,
    provider_id: &str,
    model_id: &str,
) -> StoreResult<(RepairContext, String)> {
    let _lane = lane(store).await;
    let digest = sha256_hex(serde_json::json!([recovery_id, nonce]).to_string().as_bytes());
    let repair_id = format!("file-repair-{}", &digest[..24]);
    let session_id = format!("session-builder-{}", &digest[24..48]);
    let folder = folder(storage_root, &repair_id);
    if folder.join(ORIGINAL).is_file() {
        if let Some(context) = RepairContext::of_chat(store, &session_id).await? {
            return Ok((context, session_id));
        }
    }
    let offer = offered(storage_root, recovery_id).ok_or_else(|| {
        refused(
            "The campaign file is no longer available; choose it again",
            "campaign_file_repair_unavailable",
        )
    })?;
    let context = RepairContext {
        kind: ContentKind::CampaignRepairContext.as_str().to_owned(),
        repair_id,
        campaign_id: None,
        captured_revision: None,
        entry: RepairEntry::ImportFailed { file_name: offer.file_name.clone(), message: offer.message },
    };
    let held = refused_folder(storage_root).join(ORIGINAL);
    let name = format!("Repair {}", offer.file_name);
    let opened: StoreResult<()> = async {
        std::fs::create_dir_all(&folder)?;
        let model = (provider_id, model_id);
        open_repair_chat(store, storage_root, &held, &context, &session_id, &name, model).await?;
        // The repair is open once its original is in place; until then a restart ends it.
        std::fs::rename(&held, folder.join(ORIGINAL))?;
        Ok(())
    }
    .await;
    if let Err(error) = opened {
        forget_start(store, storage_root, &folder, &session_id).await;
        return Err(error);
    }
    let _ = remove_folder(&refused_folder(storage_root));
    Ok((context, session_id))
}

/// What applying a file's repair did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppliedFileRepair {
    pub repair_id: String,
    /// The repair chat, which stays as the record of what was done.
    pub session_id: String,
    /// The campaign the repaired copy was imported as.
    pub campaign_id: String,
    pub captured_revision: i64,
    pub summary: String,
}

/// Import the copy Builder proposed in the chat `session_id` as a new campaign: rerun the whole
/// check, confirm it is the copy Builder proposed, then import it as any campaign file is. The
/// import is one transaction under the repair's own identity, so pressing Apply again after a
/// restart cut it short finds the campaign already here and only finishes.
pub async fn apply_campaign_file_repair(
    store: &StoreHandle,
    storage_root: &Path,
    session_id: &str,
) -> StoreResult<AppliedFileRepair> {
    let _lane = lane(store).await;
    let context = RepairContext::of_chat(store, session_id)
        .await?
        .filter(|context| context.campaign_id.is_none() && context.is_open(storage_root))
        .ok_or_else(|| refused("This repair is over", "campaign_repair_not_open"))?;
    let folder = context.folder(storage_root);
    let proposal = read_proposal(&folder)
        .map_err(copy_error)?
        .ok_or_else(|| refused("Builder hasn't proposed this repair yet", "campaign_repair_not_proposed"))?;
    let copy = workspace(storage_root, session_id);
    let scratch = check_scratch(storage_root, &context.repair_id, APPLY_CHECK);
    check_proposed(store, &context.entry, &copy, &folder, &scratch, &proposal).await?;
    let repaired = pack_proposed(&copy, &folder, &proposal)?;
    sync_file(&repaired)?;
    let recovered =
        crate::authority::portable::recover_campaign(store, &context.repair_id, &repaired).await?;
    // The campaign is saved: whether the folder can go now doesn't matter to it.
    let _ = remove_folder(&folder);
    crate::campaign_repair_sessions::clear_copy(storage_root, session_id);
    Ok(AppliedFileRepair {
        repair_id: context.repair_id,
        session_id: session_id.to_owned(),
        campaign_id: recovered.campaign_id,
        captured_revision: recovered.captured_revision,
        summary: proposal.summary,
    })
}

/// End the file repair `repair_id` without importing anything.
pub async fn discard_campaign_file_repair(
    store: &StoreHandle,
    storage_root: &Path,
    repair_id: &str,
) -> StoreResult<()> {
    let _lane = lane(store).await;
    Ok(remove_folder(&folder(storage_root, repair_id))?)
}

/// At start-up, clear the held file, whose offer went with the page, and every repair whose chat
/// is gone or archived.
pub async fn clear_ended_file_repairs(store: &StoreHandle, storage_root: &Path) -> StoreResult<()> {
    let root = storage_root.join(FILE_REPAIRS);
    remove_folder(&root.join(REFUSED))?;
    let entries = match std::fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let mut open = std::collections::BTreeSet::new();
    for session_id in active_builder_chats(store).await? {
        if let Some(context) = RepairContext::of_chat(store, &session_id).await? {
            open.insert(context.repair_id);
        }
    }
    for entry in entries.flatten() {
        if entry.file_name().to_str().is_none_or(|name| !open.contains(name)) {
            remove_folder(&entry.path())?;
        }
    }
    Ok(())
}

/// The Builder chats that aren't archived.
pub(crate) async fn active_builder_chats(store: &StoreHandle) -> StoreResult<Vec<String>> {
    let chats = store.call(|store| store.builder_chat_index()).await?;
    Ok(chats
        .iter()
        .map(|chat| chat.session().fields())
        .filter(|session| session.status != SessionStatus::Stopped)
        .map(|session| session.session_id.clone())
        .collect())
}
