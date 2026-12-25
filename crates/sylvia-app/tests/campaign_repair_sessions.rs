//! Starting and cancelling Builder's repair of a saved campaign
//! (`docs/design/campaign-repair.md` section 4), on the archive validation vectors'
//! `story_exported` campaign recovered into a fresh store.

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::campaign_repair_apply::{cancel_campaign_repair, CancelOutcome};
use sylvia_app::campaign_repair_sessions::{
    check_scratch, clear_check_scratch, is_repairing, open_repair, repair_folder, start_campaign_repair,
    workspace, RepairContext, RepairEntry, ORIGINAL,
};
use sylvia_store::{AuthorityStore, StoreHandle};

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

/// A store holding the story campaign, under a fresh storage root.
async fn story_store(name: &str) -> (PathBuf, StoreHandle, String) {
    let root =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("campaign-repair-sessions").join(name);
    if root.exists() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    std::fs::create_dir_all(&root).unwrap();
    let source = root.join("story.sylvia-gm-campaign");
    std::fs::write(&source, story_archive()).unwrap();
    let database = root.join("authority.sqlite3");
    let (store, _thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let recovered =
        sylvia_app::authority::portable::recover_campaign(&store, "recovery-story", &source).await.unwrap();
    (root, store, recovered.campaign_id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_repair_copies_the_campaign_into_a_builder_chat_and_locks_it() {
    let (root, store, campaign_id) = story_store("start").await;
    let before = sylvia_app::authority::snapshots::snapshot(&store, &campaign_id).await.unwrap();
    let entry = RepairEntry::Menu { description: "Mira's hit points are wrong".into() };
    let record = start_campaign_repair(
        &store,
        &root,
        &campaign_id,
        entry.clone(),
        "operation-repair-1",
        "fixture",
        "model",
    )
    .await
    .unwrap();
    assert!(is_repairing(&root, &campaign_id));
    assert_eq!(open_repair(&root, &campaign_id).unwrap().as_ref(), Some(&record));
    assert_eq!(record.captured_revision, before.state.revision);
    assert_eq!(record.entry, entry);

    // The original export sits outside the chat's workspace, which holds the repair folder.
    let folder = repair_folder(&root, &campaign_id, &record.repair_id);
    assert!(folder.join(ORIGINAL).is_file());
    let chat_workspace = workspace(&root, &record.session_id);
    assert!(chat_workspace.join("manifest.json").is_file());
    assert!(chat_workspace.join("authority/campaign_state.jsonl").is_file());
    assert!(!chat_workspace.join("provider-private.jsonl").exists());
    assert!(!chat_workspace.join(ORIGINAL).exists());

    // The chat starts with the repair's context.
    let context = store.session_context(&record.session_id).await.unwrap();
    let repair = context
        .messages
        .iter()
        .find_map(|message| RepairContext::read(&message.content().clone().into()))
        .unwrap();
    assert_eq!(
        (repair.repair_id.as_str(), repair.campaign_id.as_deref()),
        (record.repair_id.as_str(), Some(campaign_id.as_str()))
    );
    assert!(context.session.campaign_id().is_none(), "the repair chat isn't the campaign's own session");

    // Asking again opens the same repair.
    let again = start_campaign_repair(
        &store,
        &root,
        &campaign_id,
        RepairEntry::OpenFailed,
        "operation-repair-2",
        "fixture",
        "model",
    )
    .await
    .unwrap();
    assert_eq!(again, record);

    // Cancelling unlocks the campaign, unchanged, and removes the unused export.
    assert_eq!(
        cancel_campaign_repair(&store, &root, &campaign_id).await.unwrap(),
        CancelOutcome::Cancelled(record)
    );
    assert!(!is_repairing(&root, &campaign_id));
    assert!(!folder.exists());
    let after = sylvia_app::authority::snapshots::snapshot(&store, &campaign_id).await.unwrap();
    assert_eq!(format!("{after:?}"), format!("{before:?}"));
    assert_eq!(cancel_campaign_repair(&store, &root, &campaign_id).await.unwrap(), CancelOutcome::NotOpen);

    // Two starts pressed together open one repair.
    let start = |nonce: &'static str| {
        start_campaign_repair(&store, &root, &campaign_id, RepairEntry::OpenFailed, nonce, "fixture", "model")
    };
    let (first, second) = tokio::join!(start("operation-first"), start("operation-second"));
    assert_eq!(first.unwrap(), second.unwrap());
}

/// A check's scratch store lives in a short folder outside every campaign's repair folder (so
/// SQLite's file names fit Windows' 260 characters), and start-up clears whatever a crash left.
#[test]
fn check_scratch_is_short_and_cleared_at_start_up() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("repair-scratch");
    if root.exists() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    let long_id = format!("repair-{}", "x".repeat(120));
    let scratch = check_scratch(&root, &long_id, "chat");
    let relative = scratch.strip_prefix(&root).unwrap().to_string_lossy().into_owned();
    assert!(relative.len() < 40, "{relative}");
    assert!(!scratch.starts_with(repair_folder(&root, "campaign", &long_id)));
    assert_ne!(scratch, check_scratch(&root, &long_id, "apply"));

    std::fs::create_dir_all(scratch.join("left-by-a-crash")).unwrap();
    std::fs::write(scratch.join("authority.sqlite3"), b"").unwrap();
    clear_check_scratch(&root).unwrap();
    assert!(!scratch.exists());
    assert!(root.exists(), "only the checks' folder goes");
    clear_check_scratch(&root).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
}
