//! Starting and cancelling Builder's repair of a saved campaign
//! (`docs/design/campaign-repair.md` section 4), on the archive validation vectors'
//! `story_exported` campaign recovered into a fresh store.

use flate2::read::GzDecoder;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::campaign_repair_sessions::{
    cancel_campaign_repair, check_scratch, clear_check_scratch, is_repairing, open_repair, repair_folder,
    start_campaign_repair, workspace, RepairContext, RepairEntry, RepairRecord, ORIGINAL,
};
use sylvia_domain::authority::LifecycleState;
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
    let folder = repair_folder(&root, &campaign_id, &record.repair_id).unwrap();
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
        (repair.repair_id.as_str(), repair.campaign_id.as_str()),
        (record.repair_id.as_str(), campaign_id.as_str())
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
    assert_eq!(cancel_campaign_repair(&root, &campaign_id).unwrap(), Some(record));
    assert!(!is_repairing(&root, &campaign_id));
    assert!(!folder.exists());
    let after = sylvia_app::authority::snapshots::snapshot(&store, &campaign_id).await.unwrap();
    assert_eq!(format!("{after:?}"), format!("{before:?}"));
    assert_eq!(cancel_campaign_repair(&root, &campaign_id).unwrap(), None);
}

/// A check's scratch store lives in a short folder outside every campaign's repair folder (so
/// SQLite's file names fit Windows' 260 characters), and start-up clears whatever a crash left.
#[test]
fn check_scratch_is_short_and_cleared_at_start_up() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("repair-scratch");
    if root.exists() {
        std::fs::remove_dir_all(&root).unwrap();
    }
    let long_id = format!("repair-{}", "x".repeat(100));
    let scratch = check_scratch(&root, &long_id, "chat");
    let relative = scratch.strip_prefix(&root).unwrap().to_string_lossy().into_owned();
    assert!(relative.len() < 40, "{relative}");
    assert!(!scratch.starts_with(repair_folder(&root, "campaign", &long_id).unwrap()));
    assert_ne!(scratch, check_scratch(&root, &long_id, "apply"));

    std::fs::create_dir_all(scratch.join("left-by-a-crash")).unwrap();
    std::fs::write(scratch.join("authority.sqlite3"), b"").unwrap();
    clear_check_scratch(&root).unwrap();
    assert!(!scratch.exists());
    assert!(root.exists(), "only the checks' folder goes");
    clear_check_scratch(&root).unwrap();
    std::fs::remove_dir_all(&root).unwrap();
}

/// Every file and folder under `root` but the database's own, with each file's contents.
fn tree(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path.clone());
                found.insert(path, None);
            } else if !path.file_name().unwrap().to_string_lossy().starts_with("authority.sqlite3") {
                let data = std::fs::read(&path).unwrap();
                found.insert(path, Some(data));
            }
        }
    }
    found
}

/// Start a repair with nothing but the campaign and the operation to choose.
async fn start(
    store: &StoreHandle,
    root: &Path,
    campaign_id: &str,
    operation: &str,
) -> sylvia_store::StoreResult<RepairRecord> {
    start_campaign_repair(store, root, campaign_id, RepairEntry::OpenFailed, operation, "fixture", "model")
        .await
}

/// The refusal's code.
fn code<T: std::fmt::Debug>(result: sylvia_store::StoreResult<T>) -> String {
    result.unwrap_err().rejection().expect("a coded refusal").code
}

/// A `repair.json` naming `repair_id`, and a folder it would point at, both at `campaign`.
fn plant_repair(campaign: &Path, campaign_id: &str, repair_id: &str) {
    let record = RepairRecord {
        repair_id: repair_id.into(),
        campaign_id: campaign_id.into(),
        session_id: "session-builder-1".into(),
        captured_revision: 1,
        entry: RepairEntry::OpenFailed,
    };
    std::fs::create_dir_all(campaign.join("kept")).unwrap();
    std::fs::write(campaign.join("kept/file.txt"), b"kept").unwrap();
    std::fs::write(campaign.join("repair.json"), serde_json::to_vec(&record).unwrap()).unwrap();
}

/// A campaign id is refused before it joins a path, so no request reaches a folder outside
/// `campaign-repairs`, even where one holds a repair record.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_id_that_is_not_plain_touches_nothing() {
    let (root, store, _) = story_store("ids").await;
    let ids = ["../x", "..\\x", "x/y", "x\\y", "..", ".", "", "C:x", "x.", "campaign one"];
    std::fs::create_dir_all(root.join("campaign-repairs")).unwrap();
    plant_repair(&root.join("x"), "../x", "kept");
    plant_repair(&root.join("campaign-repairs/x/y"), "x/y", "kept");
    let absolute = root.join("x").to_string_lossy().into_owned();
    let before = tree(&root);
    for id in ids.into_iter().chain([absolute.as_str()]) {
        assert_eq!(
            code(start(&store, &root, id, "operation-ids").await),
            "campaign_repair_id_invalid",
            "{id}"
        );
        assert_eq!(code(cancel_campaign_repair(&root, id)), "campaign_repair_id_invalid", "{id}");
        assert_eq!(code(open_repair(&root, id)), "campaign_repair_id_invalid", "{id}");
        assert!(!is_repairing(&root, id), "{id}");
        assert!(repair_folder(&root, "campaign", id).is_err(), "{id}");
        assert!(tree(&root) == before, "{id} changed something on disk");
    }
}

/// The ids read back from `repair.json` are checked too. A record that doesn't hold up locks the
/// campaign until the repair is cancelled, which removes the record and nothing it names.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_damaged_repair_record_is_only_ever_removed() {
    let (root, store, campaign_id) = story_store("damaged-record").await;
    plant_repair(&root.join("x"), "x", "kept");
    let campaign = root.join("campaign-repairs").join(&campaign_id);
    let kept = tree(&root);
    for (named_campaign, named_repair) in
        [(campaign_id.as_str(), "../../x"), (campaign_id.as_str(), "..\\..\\x"), ("another", "kept")]
    {
        plant_repair(&campaign, named_campaign, named_repair);
        assert!(is_repairing(&root, &campaign_id));
        assert_eq!(code(open_repair(&root, &campaign_id)), "campaign_repair_record_damaged");
        assert_eq!(
            code(start(&store, &root, &campaign_id, "operation-damaged").await),
            "campaign_repair_record_damaged"
        );
        assert_eq!(cancel_campaign_repair(&root, &campaign_id).unwrap(), None);
        assert!(!is_repairing(&root, &campaign_id));
        assert!(campaign.join("kept/file.txt").is_file(), "{named_repair}");
        let now = tree(&root);
        assert!(kept.iter().all(|(path, data)| now.get(path) == Some(data)), "{named_repair}");
    }
    std::fs::write(campaign.join("repair.json"), b"{cut").unwrap();
    assert_eq!(cancel_campaign_repair(&root, &campaign_id).unwrap(), None);
    // Unlocked, the campaign can be repaired again.
    start(&store, &root, &campaign_id, "operation-after").await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_repair_of_no_campaign_leaves_nothing_behind() {
    let (root, store, _) = story_store("missing").await;
    std::fs::create_dir_all(root.join("campaign-repairs")).unwrap();
    let before = tree(&root);
    start(&store, &root, "campaign-gone", "operation-gone").await.unwrap_err();
    assert!(tree(&root) == before);
}

/// The copy is taken only of a campaign at rest: while a reply runs a repair is refused and
/// nothing is copied, so what the reply saves can't be missing from the copy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_repair_waits_for_the_running_reply() {
    let (root, store, campaign_id) = story_store("running").await;
    let before = tree(&root);
    let reply =
        store.lanes().work.begin(&campaign_id, || async { Ok(LifecycleState::Active) }).await.unwrap();
    assert_eq!(
        code(start(&store, &root, &campaign_id, "operation-running").await),
        "campaign_work_in_progress"
    );
    assert!(!is_repairing(&root, &campaign_id));
    assert!(tree(&root) == before);
    drop(reply);
    start(&store, &root, &campaign_id, "operation-running").await.unwrap();
    // The start's hold on the campaign ends with it; from here the record is the lock.
    drop(store.lanes().work.begin(&campaign_id, || async { Ok(LifecycleState::Active) }).await.unwrap());
}
