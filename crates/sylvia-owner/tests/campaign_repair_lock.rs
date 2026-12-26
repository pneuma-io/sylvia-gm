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
use sylvia_app::campaign_repair_apply::finish_applied_repairs;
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
    // Queued actions and a draft's Interview answers are saved in the campaign too: the swap would lose them.
    for method in [Method::ComposeActionSequence, Method::AdvanceGuidedCampaignDraft] {
        assert_eq!(
            refused(&context, method, json!({"campaign_id": campaign_id})).await.as_deref(),
            Some("campaign_repair_open"),
            "{}",
            method.name()
        );
    }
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

/// A profile with the story campaign and an owner over it.
async fn story_owner(name: &str) -> (PathBuf, StoreHandle, String, DispatchContext) {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    if root.exists() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    std::fs::create_dir_all(&root).unwrap();
    let source = root.join("story.sylvia-gm-campaign");
    std::fs::write(&source, story_archive()).unwrap();
    let database = root.join("authority.sqlite3");
    let (store, _thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let campaign_id = sylvia_app::authority::portable::recover_campaign(&store, "recovery-story", &source)
        .await
        .unwrap()
        .campaign_id;
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&repository)));
    let context = DispatchContext::new(format!("owner-{name}"), root.clone(), store.clone(), bundled);
    (root, store, campaign_id, context)
}

/// The player has three ways out of a repair besides applying it: Cancel, archiving its chat and
/// deleting its chat. Each unlocks the campaign, unchanged, and leaves no copy; restoring the
/// archived chat doesn't lock it again. A restart that cut one short after the chat was archived
/// ends the repair at start-up.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn archiving_or_deleting_the_repair_chat_ends_the_repair() {
    let (root, store, campaign_id, context) = story_owner("campaign-repair-ends").await;
    let before = dispatch(&context, Method::Snapshot, &params(json!({"campaign_id": campaign_id})))
        .await
        .unwrap()
        .to_string();
    let start = |nonce: &'static str| {
        start_campaign_repair(&store, &root, &campaign_id, RepairEntry::OpenFailed, nonce, "fixture", "model")
    };
    let folder = |repair_id: &str| root.join("campaign-repairs").join(&campaign_id).join(repair_id);

    let archived = start("operation-archive").await.unwrap();
    let chat = json!({"session_id": archived.session_id});
    dispatch(&context, Method::ArchiveBuilderChat, &params(chat.clone())).await.unwrap();
    assert!(!is_repairing(&root, &campaign_id), "archiving the chat unlocks the campaign");
    assert!(!folder(&archived.repair_id).exists());
    dispatch(&context, Method::RestoreBuilderChat, &params(chat)).await.unwrap();
    assert!(!is_repairing(&root, &campaign_id), "the restored chat is a record of what was done");

    let deleted = start("operation-delete").await.unwrap();
    assert_ne!(deleted.repair_id, archived.repair_id, "a repair that ended doesn't stop a new one");
    let request = json!({"session_id": deleted.session_id,
        "confirmation": format!("permanently delete {}", deleted.session_id)});
    dispatch(&context, Method::DeleteBuilderChat, &params(request)).await.unwrap();
    assert!(!is_repairing(&root, &campaign_id), "deleting the chat unlocks the campaign");
    assert!(!folder(&deleted.repair_id).exists());

    let cut_short = start("operation-cut-short").await.unwrap();
    store.set_builder_chat_archived(&cut_short.session_id, true).await.unwrap();
    assert!(is_repairing(&root, &campaign_id));
    let finished = finish_applied_repairs(&store, &root).await.unwrap();
    assert_eq!(finished, std::slice::from_ref(&campaign_id));
    assert!(!is_repairing(&root, &campaign_id));

    // A repair whose chat went without it can still be cancelled.
    let lost = start("operation-lost").await.unwrap();
    let chat = lost.session_id.clone();
    store.call(move |store| store.delete_builder_chat(&chat)).await.unwrap();
    let request = params(json!({"campaign_id": campaign_id}));
    let cancelled = dispatch(&context, Method::CancelCampaignRepair, &request).await.unwrap();
    assert_eq!(cancelled["repair"]["repair_id"], json!(lost.repair_id));
    assert!(!is_repairing(&root, &campaign_id));

    let after = dispatch(&context, Method::Snapshot, &request).await.unwrap().to_string();
    assert_eq!(after, before);
}

/// A campaign file the owner refuses to import: the reply is the import's own refusal, the page
/// can ask whether Builder can work on the file, and the repaired copy is imported through the
/// owner. Archiving the chat instead ends the repair.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_campaign_file_is_offered_repaired_and_imported() {
    use sylvia_app::campaign_file_repair::start_campaign_file_repair;
    use sylvia_app::campaign_repair::{check_repair_folder, pack_repair_folder, unpack_campaign_archive};
    use sylvia_app::campaign_repair_apply::{write_proposal, RepairProposal};
    use sylvia_app::campaign_repair_sessions::{workspace, ORIGINAL, PRIVATE_RECORDS};

    // The file is damaged while the campaign is only in the file.
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("campaign-file-repair");
    if root.exists() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    std::fs::create_dir_all(&root).unwrap();
    let database = root.join("authority.sqlite3");
    let (store, _thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&repository)));
    let context = DispatchContext::new("owner-file-repair".into(), root.clone(), store.clone(), bundled);
    let (whole, folder, private) = (root.join("whole"), root.join("folder"), root.join("private"));
    std::fs::write(&whole, story_archive()).unwrap();
    unpack_campaign_archive(&whole, &folder, &private).unwrap();
    let state = Path::new("authority/campaign_state.jsonl");
    let healthy = std::fs::read(folder.join(state)).unwrap();
    std::fs::remove_file(folder.join(state)).unwrap();
    let source = root.join("Lost state.sylvia-gm-campaign");
    pack_repair_folder(&folder, &whole, &private, &source).unwrap();

    let import = json!({"source_path": source, "recovery_id": "recovery-file"});
    let refusal = dispatch(&context, Method::RecoverCampaignFile, &params(import.clone())).await;
    assert!(matches!(&refusal, Err(Failure::Rejected(error)) if error.code.starts_with("portable_")));
    let asked = params(json!({"recovery_id": "recovery-file"}));
    let offer = dispatch(&context, Method::CampaignFileRepairOffer, &asked).await.unwrap();
    assert_eq!(offer["file_name"], json!("Lost state.sylvia-gm-campaign"));

    let start = |nonce: &'static str| {
        start_campaign_file_repair(&store, &root, "recovery-file", nonce, "fixture", "model")
    };
    let (ended, chat) = start("operation-ended").await.unwrap();
    assert_eq!(dispatch(&context, Method::CampaignFileRepairOffer, &asked).await.unwrap(), Json::Null);
    let request = params(json!({"session_id": chat}));
    dispatch(&context, Method::ArchiveBuilderChat, &request).await.unwrap();
    assert!(!ended.is_open(&root), "archiving the chat ends the repair");
    let over = dispatch(&context, Method::ApplyCampaignFileRepair, &request).await;
    assert!(
        matches!(&over, Err(Failure::Rejected(error)) if error.code == "campaign_repair_not_open"),
        "{over:?}"
    );

    let _ = dispatch(&context, Method::RecoverCampaignFile, &params(import)).await;
    let (repair, chat) = start("operation-applied").await.unwrap();
    let copy = workspace(&root, &chat);
    std::fs::write(copy.join(state), healthy).unwrap();
    let files = repair.folder(&root);
    let (original, records) = (files.join(ORIGINAL), files.join(PRIVATE_RECORDS));
    let check = check_repair_folder(&copy, &original, &records, &root.join("check"), None).await.unwrap();
    assert!(check.passes(), "{check:#?}");
    let proposal = RepairProposal {
        summary: "Put the state back".into(),
        archive_sha256: check.archive_sha256.unwrap(),
    };
    write_proposal(&files, &proposal).unwrap();
    let request = params(json!({"session_id": chat}));
    let applied = dispatch(&context, Method::ApplyCampaignFileRepair, &request).await.unwrap();
    assert_eq!(applied["summary"], json!("Put the state back"));
    let opened = params(json!({"campaign_id": applied["campaign_id"]}));
    dispatch(&context, Method::Snapshot, &opened).await.unwrap();
}

/// The commands behind the list of kept versions: list, put back and delete. The campaign opens after
/// a restore, and one being repaired refuses it with the lock's own reason.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kept_versions_are_listed_put_back_and_deleted() {
    use sylvia_app::campaign_repair_apply::{write_proposal, RepairProposal};
    use sylvia_app::campaign_repair_sessions::{check_open_repair, check_scratch, repair_folder, workspace};

    let (root, store, campaign_id, context) = story_owner("campaign-repair-backups").await;
    let start = |nonce: &'static str| {
        let menu = RepairEntry::Menu { description: "The name is wrong".into() };
        start_campaign_repair(&store, &root, &campaign_id, menu, nonce, "fixture", "model")
    };
    let record = start("operation-first").await.unwrap();
    let copy = workspace(&root, &record.session_id);
    let campaigns = copy.join("authority/campaigns.jsonl");
    let text = std::fs::read_to_string(&campaigns).unwrap();
    let renamed = text.replacen("\"display_name\":\"Story\"", "\"display_name\":\"Repaired\"", 1);
    assert_ne!(renamed, text);
    std::fs::write(&campaigns, renamed).unwrap();
    let folder = repair_folder(&root, &campaign_id, &record.repair_id);
    let scratch = check_scratch(&root, &record.repair_id, "chat");
    let check = check_open_repair(&store, &record.entry, &copy, &folder, &scratch).await.unwrap();
    assert!(check.passes(), "{check:#?}");
    let proposal =
        RepairProposal { summary: "Named it".into(), archive_sha256: check.archive_sha256.unwrap() };
    write_proposal(&folder, &proposal).unwrap();
    let campaign = params(json!({"campaign_id": campaign_id}));
    dispatch(&context, Method::ApplyCampaignRepair, &campaign).await.unwrap();

    let listed = dispatch(&context, Method::ListRepairBackups, &campaign).await.unwrap();
    let backup = &listed["backups"][0];
    assert_eq!(listed["backups"].as_array().unwrap().len(), 1);
    assert_eq!(backup["backup_id"], json!(record.repair_id));
    assert_eq!(backup["state"], json!("ready"));
    assert_eq!(backup["replaced_by"], json!({"kind": "repair", "summary": "Named it"}));

    let restore = json!({"campaign_id": campaign_id, "backup_id": record.repair_id,
        "operation_id": "operation-restore"});
    start("operation-second").await.unwrap();
    assert_eq!(
        refused(&context, Method::RestoreRepairBackup, restore.clone()).await.as_deref(),
        Some("campaign_repair_open")
    );
    dispatch(&context, Method::CancelCampaignRepair, &campaign).await.unwrap();
    let restored = dispatch(&context, Method::RestoreRepairBackup, &params(restore)).await.unwrap();
    assert_eq!(restored["already_restored"], json!(false));
    let snapshot = dispatch(&context, Method::Snapshot, &campaign).await.unwrap().to_string();
    assert!(snapshot.contains("\"Story\"") && !snapshot.contains("\"Repaired\""));

    let delete = params(json!({"campaign_id": campaign_id, "backup_id": record.repair_id}));
    dispatch(&context, Method::DeleteRepairBackup, &delete).await.unwrap();
    let again = dispatch(&context, Method::DeleteRepairBackup, &delete).await;
    assert!(
        matches!(&again, Err(Failure::Rejected(error)) if error.code == "campaign_backup_missing"),
        "{again:?}"
    );
    let listed = dispatch(&context, Method::ListRepairBackups, &campaign).await.unwrap();
    assert_eq!(listed["backups"].as_array().unwrap().len(), 1);
    assert_eq!(listed["backups"][0]["backup_id"], restored["new_backup_id"]);
    assert_eq!(listed["backups"][0]["replaced_by"]["kind"], json!("restore"));
}

/// What the page is told of a repair as it goes: the campaign list names the chat and says when a
/// version was proposed, the repair chat's review shows what changes, and once it is applied the
/// list says an earlier version is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_page_follows_a_repair_from_its_start_to_the_version_it_kept() {
    use sylvia_app::campaign_repair_apply::{write_proposal, RepairProposal};
    use sylvia_app::campaign_repair_sessions::{check_open_repair, check_scratch, repair_folder, workspace};

    let (root, store, campaign_id, context) = story_owner("campaign-repair-page").await;
    let listed = || async {
        let index = dispatch(&context, Method::CampaignIndex, &JsonMap::new()).await.unwrap();
        let entries = index.as_array().unwrap();
        entries.iter().find(|entry| entry["campaign_id"] == json!(campaign_id)).unwrap().clone()
    };
    let before = listed().await;
    assert_eq!((before.get("repair"), before.get("repair_backups")), (None, None));

    let menu = RepairEntry::Menu { description: "The name is wrong".into() };
    let record =
        start_campaign_repair(&store, &root, &campaign_id, menu, "operation-page", "fixture", "model")
            .await
            .unwrap();
    let open = json!({"session_id": record.session_id, "state": "open", "proposed": false});
    assert_eq!(listed().await["repair"], open);
    let chat = params(json!({"session_id": record.session_id}));
    let review = dispatch(&context, Method::CampaignRepairReview, &chat).await.unwrap();
    assert_eq!(review, json!({"campaign_id": campaign_id, "open": true, "state": "open", "proposal": null}));

    let copy = workspace(&root, &record.session_id);
    let campaigns = copy.join("authority/campaigns.jsonl");
    let text = std::fs::read_to_string(&campaigns).unwrap();
    let renamed = text.replacen("\"display_name\":\"Story\"", "\"display_name\":\"Repaired\"", 1);
    std::fs::write(&campaigns, renamed).unwrap();
    let folder = repair_folder(&root, &campaign_id, &record.repair_id);
    let scratch = check_scratch(&root, &record.repair_id, "chat");
    let check = check_open_repair(&store, &record.entry, &copy, &folder, &scratch).await.unwrap();
    assert!(check.passes(), "{check:#?}");
    let proposal =
        RepairProposal { summary: "Named it".into(), archive_sha256: check.archive_sha256.unwrap() };
    write_proposal(&folder, &proposal).unwrap();
    assert_eq!(listed().await["repair"]["proposed"], json!(true));
    let review = dispatch(&context, Method::CampaignRepairReview, &chat).await.unwrap();
    assert_eq!(review["proposal"]["summary"], json!("Named it"));
    assert_eq!(
        review["proposal"]["changes"],
        json!([{"what": "The campaign itself", "details": ["display name: “Story” → “Repaired”"]}])
    );

    let campaign = params(json!({"campaign_id": campaign_id}));
    dispatch(&context, Method::ApplyCampaignRepair, &campaign).await.unwrap();
    let after = listed().await;
    assert_eq!((after.get("repair"), &after["repair_backups"]), (None, &json!(true)));
    let review = dispatch(&context, Method::CampaignRepairReview, &chat).await.unwrap();
    assert_eq!(review["open"], json!(false), "{review}");
}

#[test]
fn every_campaign_changing_command_is_marked() {
    let writes: Vec<&str> = [
        Method::ExecutePlayerAction,
        Method::ComposeActionSequence,
        Method::ExecuteActionSequence,
        Method::ExecutePanelAction,
        Method::ExecuteAction,
        Method::SetMechanicsChoiceAside,
        Method::AdoptCampaignRulesUpdate,
        Method::SubmitSessionInput,
        Method::ManualRetrySession,
        Method::RenameCampaign,
        Method::PurgeCampaign,
        Method::RestoreRepairBackup,
        Method::NavigateGuidedCampaignDraft,
        Method::AdvanceGuidedCampaignDraft,
        Method::StartGuidedCreationSubflow,
        Method::ReturnGuidedCreationSubflow,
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
