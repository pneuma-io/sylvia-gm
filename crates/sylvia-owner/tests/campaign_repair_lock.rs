//! An open Builder repair locks its campaign against play (`docs/design/campaign-repair.md`
//! section 4): the owner refuses every campaign-changing command for it, named by campaign or by
//! one of its sessions, with one plain reason; reading still works, and other campaigns don't
//! notice. Cancelling the repair through the owner unlocks the campaign.

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::campaign_repair_sessions::{is_repairing, start_campaign_repair, RepairEntry, REPAIRING};
use sylvia_base::{Json, JsonMap};
use sylvia_owner::dispatch::{dispatch, DispatchContext, Failure};
use sylvia_owner::method::Method;
use sylvia_store::{AuthorityStore, StoreHandle};

fn story_archive() -> Vec<u8> {
    let vectors =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../sylvia-store/tests/vectors/archive_validation");
    let record: Json =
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

fn params(value: Json) -> JsonMap {
    value.as_object().unwrap().clone()
}

/// The refusal's code, or `None` when the owner didn't refuse with one.
async fn refused(context: &DispatchContext, method: Method, request: Json) -> Option<String> {
    match dispatch(context, method, &params(request)).await {
        Err(Failure::Rejected(error)) if error.message == REPAIRING => Some(error.code),
        _ => None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_open_repair_locks_its_campaign_against_play() {
    let root: PathBuf = Path::new(env!("CARGO_TARGET_TMPDIR")).join("campaign-repair-lock");
    if root.exists() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    std::fs::create_dir_all(&root).unwrap();
    let source = root.join("story.sylvia-gm-campaign");
    std::fs::write(&source, story_archive()).unwrap();
    let database = root.join("authority.sqlite3");
    let opened = database.clone();
    let (store, _thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&opened, None)).unwrap();
    let campaign_id = sylvia_app::authority::portable::recover_campaign(&store, "recovery-story", &source)
        .await
        .unwrap()
        .campaign_id;
    let dm_session: String = rusqlite::Connection::open(&database)
        .unwrap()
        .query_row(
            "SELECT session_id FROM agent_sessions WHERE campaign_id = ? AND role = 'dm'",
            [&campaign_id],
            |row| row.get(0),
        )
        .unwrap();
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&repository)));
    let context_bundled = Arc::clone(&bundled);
    let context = DispatchContext::new("owner-repair-lock".into(), root.clone(), store.clone(), bundled);

    let rename = json!({"campaign_id": campaign_id, "display_name": "Renamed"});
    let input = json!({"session_id": dm_session, "text": "I open the door", "operation_id": "op-input"});
    assert_eq!(
        refused(&context, Method::RenameCampaign, rename.clone()).await,
        None,
        "unlocked: no repair refusal"
    );

    start_campaign_repair(
        &store,
        &root,
        &campaign_id,
        RepairEntry::OpenFailed,
        "operation-lock",
        "fixture",
        "model",
    )
    .await
    .unwrap();
    assert_eq!(
        refused(&context, Method::RenameCampaign, rename.clone()).await.as_deref(),
        Some("campaign_repair_open")
    );
    assert_eq!(
        refused(&context, Method::SubmitSessionInput, input).await.as_deref(),
        Some("campaign_repair_open")
    );
    // Reading still works.
    let snapshot = dispatch(&context, Method::Snapshot, &params(json!({"campaign_id": campaign_id}))).await;
    assert!(snapshot.is_ok(), "{snapshot:?}");

    // The lock is the repair's file, so a restarted owner keeps it.
    let restarted = DispatchContext::new(
        "owner-repair-lock".into(),
        root.clone(),
        store.clone(),
        Arc::clone(&context_bundled),
    );
    assert_eq!(
        refused(&restarted, Method::RenameCampaign, rename.clone()).await.as_deref(),
        Some("campaign_repair_open")
    );

    let cancelled =
        dispatch(&context, Method::CancelCampaignRepair, &params(json!({"campaign_id": campaign_id})))
            .await
            .unwrap();
    assert_eq!(cancelled["campaign_id"], json!(campaign_id));
    assert!(cancelled["repair"].as_object().is_some(), "{cancelled}");
    assert!(!is_repairing(&root, &campaign_id));
    assert_eq!(refused(&context, Method::RenameCampaign, rename).await, None, "cancelled: unlocked again");
    assert!(
        !root.join("campaign-repairs").join(&campaign_id).join("operation-lock").exists(),
        "cancel removes its copy"
    );

    // A repair's backup is a full export, the GM's private records included: purging the
    // campaign deletes every backup it has, and leaves other campaigns' alone.
    let kept = root.join("campaign-repairs").join(&campaign_id).join("an-applied-repair");
    std::fs::create_dir_all(&kept).unwrap();
    std::fs::write(kept.join("original.sylvia-gm-campaign"), story_archive()).unwrap();
    let other = root.join("campaign-repairs").join("another-campaign").join("its-repair");
    std::fs::create_dir_all(&other).unwrap();
    let revision = |database: &Path| -> i64 {
        rusqlite::Connection::open(database)
            .unwrap()
            .query_row("SELECT revision FROM campaigns WHERE campaign_id = ?", [&campaign_id], |row| {
                row.get(0)
            })
            .unwrap()
    };
    sylvia_app::authority::lifecycle::trash_campaign(
        &store,
        "trash-repaired",
        &campaign_id,
        revision(&database),
        Some(&dm_session),
    )
    .await
    .unwrap();
    let purge = json!({
        "campaign_id": campaign_id, "operation_id": "purge-repaired", "expected_revision": revision(&database),
        "confirmation": format!("permanently purge {campaign_id}"),
    });
    dispatch(&context, Method::PurgeCampaign, &params(purge)).await.unwrap();
    assert!(
        !root.join("campaign-repairs").join(&campaign_id).exists(),
        "the purge removes the campaign's backups"
    );
    assert!(other.exists(), "another campaign's repairs stay");
}

#[test]
fn every_campaign_changing_command_is_marked() {
    let writes: Vec<&str> = [
        Method::ExecutePlayerAction,
        Method::ExecuteActionSequence,
        Method::ExecutePanelAction,
        Method::ExecuteAction,
        Method::AdoptCampaignRulesUpdate,
        Method::SubmitSessionInput,
        Method::ManualRetrySession,
        Method::RenameCampaign,
        Method::PurgeCampaign,
    ]
    .into_iter()
    .filter(|method| !method.writes())
    .map(Method::name)
    .collect();
    assert!(writes.is_empty(), "not marked as changing a campaign: {writes:?}");
    let reads: Vec<&str> =
        [Method::Snapshot, Method::PlayerProjection, Method::ExportCampaign, Method::ArchiveCampaign]
            .into_iter()
            .filter(|method| method.writes())
            .map(Method::name)
            .collect();
    assert!(reads.is_empty(), "marked as changing a campaign: {reads:?}");
}
