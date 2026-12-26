//! Starting and cancelling Builder's repair of a saved campaign, and the play lock an open repair
//! holds (`docs/design/campaign-repair.md` section 4).
//!
//! Everything a repair keeps outside the database lives in the campaign's own folder under the
//! storage root's `campaign-repairs`:
//!
//! - `repair.json`, the open repair's [`RepairRecord`]. While it exists the campaign is locked
//!   against play ([`is_repairing`]); it is written last when a repair starts and removed first
//!   when one is cancelled.
//! - `<repair_id>/original.sylvia-gm-campaign`, the export the copy was made from, with saved
//!   thinking, never edited.
//! - `<repair_id>/provider-private.jsonl`, the GM's private records from that export, kept out of
//!   Builder's workspace.
//!
//! Both ids name folders, so each is checked as a plain identifier before it joins a path
//! ([`plain_id`]), whether it came from a request or was read back from a record.
//!
//! The repair chat is an ordinary Builder chat whose workspace is the unpacked repair folder. Its
//! first message is a `campaign_repair_context` evidence record naming the repair.

use crate::campaign_repair::{unpack_campaign_archive, RepairCopyError};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use sylvia_base::hash::sha256_hex;
use sylvia_base::Json;
use sylvia_domain::session::{ContentKind, SessionMessageKind};
use sylvia_domain::{DomainError, DomainResult};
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

/// Letters, digits, hyphens and underscores, as every id Sylvia makes: one folder name that can't
/// leave the folder it joins.
fn plain_id(id: &str) -> bool {
    (1..=128).contains(&id.len())
        && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn joined(folder: &Path, id: &str) -> DomainResult<PathBuf> {
    if plain_id(id) {
        return Ok(folder.join(id));
    }
    Err(DomainError::command_rejected_with(
        "This campaign's id can't name a repair folder",
        "campaign_repair_id_invalid",
        Vec::new(),
    ))
}

fn campaign_folder(storage_root: &Path, campaign_id: &str) -> DomainResult<PathBuf> {
    joined(&storage_root.join(REPAIRS), campaign_id)
}

/// The folder holding one repair's original export and private records.
pub fn repair_folder(storage_root: &Path, campaign_id: &str, repair_id: &str) -> DomainResult<PathBuf> {
    joined(&campaign_folder(storage_root, campaign_id)?, repair_id)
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

/// Whether `campaign_id` has an open repair, which locks it against play. An id that can't name a
/// repair folder never has one.
pub fn is_repairing(storage_root: &Path, campaign_id: &str) -> bool {
    campaign_folder(storage_root, campaign_id).is_ok_and(|folder| folder.join(RECORD).is_file())
}

/// Whether any campaign has an open repair, so a caller can skip looking up which.
pub fn any_repairing(storage_root: &Path) -> bool {
    std::fs::read_dir(storage_root.join(REPAIRS))
        .map(|entries| entries.flatten().any(|entry| entry.path().join(RECORD).is_file()))
        .unwrap_or(false)
}

/// A campaign's `repair.json`.
enum Saved {
    None,
    Open(RepairRecord),
    /// It doesn't read as this campaign's repair with plain ids, so nothing in it is used.
    Damaged,
}

fn saved_repair(storage_root: &Path, campaign_id: &str) -> StoreResult<Saved> {
    let data = match std::fs::read(campaign_folder(storage_root, campaign_id)?.join(RECORD)) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Saved::None),
        Err(error) => return Err(error.into()),
    };
    Ok(match serde_json::from_slice::<RepairRecord>(&data) {
        Ok(open)
            if open.campaign_id == campaign_id && plain_id(&open.repair_id) && plain_id(&open.session_id) =>
        {
            Saved::Open(open)
        }
        _ => Saved::Damaged,
    })
}

/// The campaign's open repair.
pub fn open_repair(storage_root: &Path, campaign_id: &str) -> StoreResult<Option<RepairRecord>> {
    match saved_repair(storage_root, campaign_id)? {
        Saved::None => Ok(None),
        Saved::Open(open) => Ok(Some(open)),
        Saved::Damaged => Err(DomainError::command_rejected_with(
            "This campaign's repair record is damaged. Cancel the repair to unlock the campaign",
            "campaign_repair_record_damaged",
            Vec::new(),
        )
        .into()),
    }
}

fn copy_error(error: RepairCopyError) -> StoreError {
    StoreError::Other(format!("Campaign repair copy failed: {error}"))
}

/// The repair chat's workspace, as every Builder chat's.
pub fn workspace(storage_root: &Path, session_id: &str) -> PathBuf {
    storage_root.join("builder-chats").join(session_id)
}

/// Start a repair of `campaign_id`, or return the open one: export the campaign with its saved
/// thinking, unpack it into a new Builder chat's workspace, give the chat its context, and write
/// the repair record that locks the campaign. `nonce` makes the repair's identity unique to this
/// request; the owner passes its operation id.
///
/// The copy is of a campaign at rest: a reply or action still running refuses the repair, and
/// none can begin until the record holds the lock.
pub async fn start_campaign_repair(
    store: &StoreHandle,
    storage_root: &Path,
    campaign_id: &str,
    entry: RepairEntry,
    nonce: &str,
    provider_id: &str,
    model_id: &str,
) -> StoreResult<RepairRecord> {
    campaign_folder(storage_root, campaign_id)?;
    let _lane = store.lanes().owner.acquire(campaign_id).await;
    if let Some(open) = open_repair(storage_root, campaign_id)? {
        return Ok(open);
    }
    let _at_rest = store.lanes().work.reserve_transition(campaign_id).await.map_err(still_running)?;
    let digest = sha256_hex(serde_json::json!([campaign_id, nonce]).to_string().as_bytes());
    let repair_id = format!("repair-{}", &digest[..24]);
    let session_id = format!("session-builder-{}", &digest[24..48]);
    let folder = repair_folder(storage_root, campaign_id, &repair_id)?;
    std::fs::create_dir_all(&folder)?;
    let original = folder.join(ORIGINAL);
    let exported =
        match crate::authority::portable::export_campaign(store, nonce, campaign_id, &original, true).await {
            Ok(exported) => exported,
            Err(error) => {
                // Nothing was copied (there may be no such campaign), so no folder stays for it.
                let _ = std::fs::remove_dir_all(&folder);
                let _ = std::fs::remove_dir(campaign_folder(storage_root, campaign_id)?);
                return Err(error);
            }
        };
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
    };
    let encoded = serde_json::to_vec_pretty(&record).expect("a repair record is JSON");
    write_atomically(&campaign_folder(storage_root, campaign_id)?.join(RECORD), &encoded)?;
    Ok(record)
}

/// The campaign's own work refusing a repair, in the player's terms; any other refusal as it is.
fn still_running(error: StoreError) -> StoreError {
    match error.rejection() {
        Some(refused) if refused.code == "campaign_work_in_progress" => DomainError::command_rejected_with(
            "Wait for the Game Master's reply to finish, or stop it, then start the repair",
            "campaign_work_in_progress",
            Vec::new(),
        )
        .into(),
        _ => error,
    }
}

/// Write `data` beside `path` and rename it into place, so the record is whole or absent.
fn write_atomically(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let staged = path.with_extension("json.tmp");
    std::fs::write(&staged, data)?;
    std::fs::rename(&staged, path)
}

/// End the campaign's open repair without changing the campaign: remove the record, which unlocks
/// it, then the unused export and private records. The chat itself is left for the caller to
/// archive. Returns the repair that was open, or `None` when there was none. A damaged record goes
/// too, so it can't lock the campaign for good, but nothing it names is touched.
pub fn cancel_campaign_repair(storage_root: &Path, campaign_id: &str) -> StoreResult<Option<RepairRecord>> {
    let record = campaign_folder(storage_root, campaign_id)?.join(RECORD);
    let open = match saved_repair(storage_root, campaign_id)? {
        Saved::None => return Ok(None),
        Saved::Damaged => {
            std::fs::remove_file(record)?;
            return Ok(None);
        }
        Saved::Open(open) => open,
    };
    std::fs::remove_file(record)?;
    let folder = repair_folder(storage_root, campaign_id, &open.repair_id)?;
    if folder.exists() {
        std::fs::remove_dir_all(&folder)?;
    }
    Ok(Some(open))
}

/// The refusal every campaign-changing command gets while the campaign is being repaired.
pub fn repairing_refusal() -> DomainError {
    DomainError::command_rejected_with(REPAIRING, "campaign_repair_open", Vec::new())
}
