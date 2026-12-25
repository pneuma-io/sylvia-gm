//! Builder's repair of a campaign file that won't import (`docs/design/campaign-repair.md` section
//! 4), from the import's refusal to the new campaign. The file is the archive validation vectors'
//! `story_exported`, damaged in the ways a saved file can be.

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::authority::portable::recover_campaign;
use sylvia_app::campaign_file_repair::{
    apply_campaign_file_repair, clear_ended_file_repairs, discard_campaign_file_repair, folder,
    hold_refused_file, offered, start_campaign_file_repair, FileRepairOffer,
};
use sylvia_app::campaign_repair::{lacking_package_files, repair_changes, RepairCheck};
use sylvia_app::campaign_repair_apply::{write_proposal, RepairProposal};
use sylvia_app::campaign_repair_sessions::{
    check_open_repair, check_scratch, collect_package_files, workspace, RepairContext, RepairEntry, ORIGINAL,
    PRIVATE_RECORDS,
};
use sylvia_domain::package_archive::zipfile::ZipArchive;
use sylvia_domain::package_archive::zipfile_write::{ZipMember, ZipWriter};
use sylvia_store::{AuthorityStore, StoreError, StoreHandle, StoreThread};

const RECOVERY: &str = "recovery-file";
/// A saved message of the story, as its row holds it.
const HEALTHY: &str = r#"{\"kind\":\"plan_draft\"}"#;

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

/// The story's members, each as `edit` leaves it; one `edit` drops is left out.
fn story_with(scratch: &Path, edit: impl Fn(&str, Vec<u8>) -> Option<Vec<u8>>) -> Vec<u8> {
    let source = scratch.join("story.sylvia-gm-campaign");
    std::fs::write(&source, story_archive()).unwrap();
    let file = std::fs::File::open(&source).unwrap();
    let zip = ZipArchive::open_file(&file).unwrap();
    let mut writer = ZipWriter::new();
    for info in zip.infos() {
        let mut data = Vec::new();
        zip.read_chunks(info, 65_536, |chunk| -> Result<(), ()> {
            data.extend_from_slice(chunk);
            Ok(())
        })
        .unwrap();
        let Some(data) = edit(&info.filename, data) else { continue };
        let member = ZipMember {
            filename: info.filename.clone(),
            date_time: (1980, 1, 1, 0, 0, 0),
            compress_type: 0,
            create_system: 3,
            external_attr: 0o100600 << 16,
        };
        writer.writestr(member, &data).unwrap();
    }
    writer.finish()
}

fn replaced(data: &[u8], from: &str, to: &str) -> Vec<u8> {
    let text = std::str::from_utf8(data).unwrap();
    assert!(text.contains(from), "no {from:?}");
    text.replacen(from, to, 1).into_bytes()
}

/// `archive` with one bit of its first `text` flipped on disk, so that member no longer reads.
fn bad_sector(mut archive: Vec<u8>, text: &[u8]) -> Vec<u8> {
    let at = archive.windows(text.len()).position(|window| window == text).expect("the text is there");
    archive[at] ^= 1;
    archive
}

struct Profile {
    root: PathBuf,
    store: Option<(StoreHandle, StoreThread)>,
}

impl Profile {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("file-repair").join(name);
        if root.exists() {
            std::fs::remove_dir_all(&root).unwrap();
        }
        std::fs::create_dir_all(&root).unwrap();
        let database = root.join("authority.sqlite3");
        let store =
            StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
        Self { root, store: Some(store) }
    }

    fn store(&self) -> &StoreHandle {
        &self.store.as_ref().unwrap().0
    }

    fn save(&self, archive: &[u8]) -> PathBuf {
        let path = self.root.join("My campaign.sylvia-gm-campaign");
        std::fs::write(&path, archive).unwrap();
        path
    }

    /// Import `source`, which must be refused, then ask for Builder as the owner does.
    async fn refused(&self, source: &Path) -> Option<FileRepairOffer> {
        let error = match recover_campaign(self.store(), RECOVERY, source).await {
            Err(StoreError::Coded(error)) => error,
            other => panic!("the import must refuse the file: {other:?}"),
        };
        let offer = hold_refused_file(self.store(), &self.root, RECOVERY, source, &error).await.unwrap();
        assert_eq!(offered(&self.root, RECOVERY), offer, "the page is told the same");
        assert_eq!(offered(&self.root, "another-import"), None);
        offer
    }

    async fn start(&self) -> (RepairContext, String) {
        start_campaign_file_repair(self.store(), &self.root, RECOVERY, "operation-1", "fixture", "model")
            .await
            .unwrap()
    }

    fn table(&self, session_id: &str, table: &str) -> PathBuf {
        workspace(&self.root, session_id).join("authority").join(format!("{table}.jsonl"))
    }

    async fn check(&self, context: &RepairContext, session_id: &str) -> RepairCheck {
        check_open_repair(
            self.store(),
            &context.entry,
            &workspace(&self.root, session_id),
            &context.folder(&self.root),
            &check_scratch(&self.root, &context.repair_id, "chat"),
        )
        .await
        .unwrap()
    }

    async fn propose(&self, context: &RepairContext, session_id: &str) {
        let check = self.check(context, session_id).await;
        assert!(check.passes(), "{check:#?}");
        let proposal =
            RepairProposal { summary: "Mended".into(), archive_sha256: check.archive_sha256.unwrap() };
        write_proposal(&context.folder(&self.root), &proposal).unwrap();
    }

    fn count(&self, sql: &str) -> i64 {
        rusqlite::Connection::open(self.root.join("authority.sqlite3"))
            .unwrap()
            .query_row(sql, [], |row| row.get(0))
            .unwrap()
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        if let Some((store, thread)) = self.store.take() {
            drop(store);
            thread.join();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn damaged_row(root: &Path) -> Vec<u8> {
    story_with(root, |name, data| {
        Some(if name == "authority.jsonl" {
            replaced(&data, HEALTHY, r#"{\"kind\":\"plan_dr"#)
        } else {
            data
        })
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_with_a_damaged_row_becomes_a_new_campaign() {
    let profile = Profile::new("damaged-row");
    let damaged = damaged_row(&profile.root);
    let source = profile.save(&damaged);
    let offer = profile.refused(&source).await.expect("Builder can work on it");
    assert_eq!(offer.file_name, "My campaign.sylvia-gm-campaign");
    assert_eq!(std::fs::read(&source).unwrap(), damaged);
    // A file picked in a browser is gone once its import ends.
    std::fs::remove_file(&source).unwrap();

    let (context, session_id) = profile.start().await;
    assert_eq!(context.campaign_id, None);
    assert!(matches!(&context.entry, RepairEntry::ImportFailed { file_name, message }
        if *file_name == offer.file_name && *message == offer.message));
    assert_eq!(profile.start().await, (context.clone(), session_id.clone()), "asked twice, one chat");
    assert_eq!(offered(&profile.root, RECOVERY), None, "the repair has the file now");
    assert_eq!(std::fs::read(context.folder(&profile.root).join(ORIGINAL)).unwrap(), damaged);
    assert_eq!(profile.count("SELECT COUNT(*) FROM campaigns"), 0);

    let check = profile.check(&context, &session_id).await;
    let place = check.problems.iter().find_map(|problem| problem.location.as_ref());
    assert_eq!(place.map(|place| place.file.as_str()), Some("authority/agent_session_messages.jsonl"));
    let error = apply_campaign_file_repair(profile.store(), &profile.root, &session_id).await.unwrap_err();
    assert_eq!(error.rejection().unwrap().code, "campaign_repair_not_proposed");

    let messages = profile.table(&session_id, "agent_session_messages");
    let mended = replaced(&std::fs::read(&messages).unwrap(), r#"{\"kind\":\"plan_dr"#, HEALTHY);
    std::fs::write(&messages, mended).unwrap();
    profile.propose(&context, &session_id).await;
    let applied = apply_campaign_file_repair(profile.store(), &profile.root, &session_id).await.unwrap();
    assert_eq!((applied.campaign_id.as_str(), applied.summary.as_str()), ("campaign-story", "Mended"));
    sylvia_app::authority::snapshots::desktop_snapshot(profile.store(), &applied.campaign_id, false)
        .await
        .unwrap();
    assert!(!context.is_open(&profile.root));
    assert!(!context.folder(&profile.root).exists());
    let again = apply_campaign_file_repair(profile.store(), &profile.root, &session_id).await.unwrap_err();
    assert_eq!(again.rejection().unwrap().code, "campaign_repair_not_open");
    assert_eq!(profile.count("SELECT COUNT(*) FROM campaigns"), 1);
}

/// Closing Sylvia after the import committed but before the repair's folder went: Apply again finds
/// the campaign already here and finishes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_apply_cut_short_after_its_import_is_finished_by_the_next() {
    let profile = Profile::new("cut-short");
    // A manifest that lost its place in the file: every row is whole, so nothing needs editing.
    let archive = story_with(&profile.root, |name, data| {
        Some(if name == "manifest.json" {
            replaced(&data, r#""captured_revision":"#, r#""captured_revision": "#)
        } else {
            data
        })
    });
    let source = profile.save(&archive);
    profile.refused(&source).await.expect("Builder can work on it");
    let (context, session_id) = profile.start().await;
    profile.propose(&context, &session_id).await;
    let folder = context.folder(&profile.root);
    let kept = profile.root.join("kept");
    std::fs::create_dir(&kept).unwrap();
    for entry in std::fs::read_dir(&folder).unwrap().flatten() {
        std::fs::copy(entry.path(), kept.join(entry.file_name())).unwrap();
    }
    let first = apply_campaign_file_repair(profile.store(), &profile.root, &session_id).await.unwrap();
    std::fs::rename(&kept, &folder).unwrap();

    let second = apply_campaign_file_repair(profile.store(), &profile.root, &session_id).await.unwrap();
    assert_eq!(first, second);
    assert!(!folder.exists());
    assert_eq!(profile.count("SELECT COUNT(*) FROM campaigns"), 1);
}

/// A file whose private records are on a bad sector: the campaign comes back without the GM's saved
/// thinking, and the review says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn private_records_that_cannot_be_read_are_left_out_and_reported() {
    let profile = Profile::new("bad-sector");
    let mut records = Vec::new();
    let file = profile.root.join("whole.sylvia-gm-campaign");
    std::fs::write(&file, story_archive()).unwrap();
    {
        let opened = std::fs::File::open(&file).unwrap();
        let zip = ZipArchive::open_file(&opened).unwrap();
        let info = zip.infos().iter().find(|info| info.filename == PRIVATE_RECORDS).unwrap();
        zip.read_chunks(info, 65_536, |chunk| -> Result<(), ()> {
            records.extend_from_slice(chunk);
            Ok(())
        })
        .unwrap();
    }
    let source = profile.save(&bad_sector(story_archive(), &records));
    profile.refused(&source).await.expect("Builder can work on it");
    let (context, session_id) = profile.start().await;
    let folder = context.folder(&profile.root);
    let copy = workspace(&profile.root, &session_id);
    let changes = repair_changes(&folder.join(ORIGINAL), &copy, &folder.join(PRIVATE_RECORDS)).unwrap();
    assert!(changes.private_records_unreadable);
    assert!(changes.rows.is_empty(), "{changes:?}");
    profile.propose(&context, &session_id).await;
    apply_campaign_file_repair(profile.store(), &profile.root, &session_id).await.unwrap();
    assert_eq!(profile.count("SELECT COUNT(*) FROM campaigns"), 1);
    assert_eq!(profile.count("SELECT COUNT(*) FROM provider_private_records"), 0);
}

/// A file that lost a package file: named when no package here has it, and supplied from this
/// Sylvia's library when one does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_package_file_comes_from_the_library() {
    let profile = Profile::new("package-file");
    let archive = story_with(&profile.root, |name, data| (!name.starts_with("blobs/")).then_some(data));
    let source = profile.save(&archive);
    profile.refused(&source).await.expect("Builder can work on it");
    let (context, session_id) = profile.start().await;
    let check = profile.check(&context, &session_id).await;
    assert!(check.problems.iter().any(|problem| problem.code == "repair_blob_missing"), "{check:#?}");

    // The library gets the package, here with the whole story, as importing it again would.
    let whole = profile.root.join("whole.sylvia-gm-campaign");
    std::fs::write(&whole, story_archive()).unwrap();
    recover_campaign(profile.store(), "recovery-whole", &whole).await.unwrap();
    let (copy, folder) = (workspace(&profile.root, &session_id), context.folder(&profile.root));
    assert_eq!(lacking_package_files(&copy, &folder.join(ORIGINAL)).unwrap().len(), 1);
    collect_package_files(profile.store(), &copy, &folder).await.unwrap();
    assert_eq!(lacking_package_files(&copy, &folder.join(ORIGINAL)).unwrap(), Vec::<String>::new());
    let check = profile.check(&context, &session_id).await;
    assert!(check.passes(), "{check:#?}");
}

/// The files Builder can do nothing with keep the import's own refusal and nothing else.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_file_builder_can_work_on_is_offered() {
    let profile = Profile::new("not-offered");
    let whole = story_archive();
    let cut_off = whole[..whole.len() / 2].to_vec();
    let newer = story_with(&profile.root, |name, data| {
        Some(if name == "manifest.json" {
            replaced(&data, r#""format_version":2"#, r#""format_version":99"#)
        } else {
            data
        })
    });
    let no_rows = bad_sector(whole.clone(), b"plan_draft");
    for (what, archive) in [
        ("not a campaign file", b"not a campaign file".to_vec()),
        ("cut off half-way", cut_off),
        ("written by a newer Sylvia", newer),
        ("rows that can't be read", no_rows),
    ] {
        let source = profile.save(&archive);
        assert_eq!(profile.refused(&source).await, None, "{what}");
    }

    // A damaged file of a campaign that is here: repairing it couldn't import it either.
    let source = profile.save(&whole);
    recover_campaign(profile.store(), "recovery-whole", &source).await.unwrap();
    assert_eq!(profile.refused(&source).await, None, "already here");
    let source = profile.save(&damaged_row(&profile.root));
    assert_eq!(profile.refused(&source).await, None, "damaged, and already here");
    let error = start_campaign_file_repair(
        profile.store(),
        &profile.root,
        RECOVERY,
        "operation-1",
        "fixture",
        "model",
    )
    .await
    .unwrap_err();
    assert_eq!(error.rejection().unwrap().code, "campaign_file_repair_unavailable");
}

/// Ending a repair imports nothing. Start-up clears the held file and every repair whose chat is
/// archived or gone, and keeps the ones still open.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ended_repair_leaves_nothing_behind() {
    let profile = Profile::new("ended");
    let source = profile.save(&damaged_row(&profile.root));
    profile.refused(&source).await.unwrap();
    let (first, _) = profile.start().await;
    discard_campaign_file_repair(profile.store(), &profile.root, &first.repair_id).await.unwrap();
    assert!(!first.is_open(&profile.root));

    let mut started = Vec::new();
    for nonce in ["operation-open", "operation-archived"] {
        profile.refused(&source).await.unwrap();
        started.push(
            start_campaign_file_repair(profile.store(), &profile.root, RECOVERY, nonce, "fixture", "model")
                .await
                .unwrap(),
        );
    }
    profile.refused(&source).await.unwrap();
    profile.store().set_builder_chat_archived(&started[1].1, true).await.unwrap();
    clear_ended_file_repairs(profile.store(), &profile.root).await.unwrap();
    assert_eq!(offered(&profile.root, RECOVERY), None);
    assert!(started[0].0.is_open(&profile.root));
    assert!(!folder(&profile.root, &started[1].0.repair_id).exists());
    assert_eq!(profile.count("SELECT COUNT(*) FROM campaigns"), 0);
}
