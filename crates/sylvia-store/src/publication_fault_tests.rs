//! `tests/test_safe_file_adapter.py`'s fault tests on the shared publication path, through the
//! test-only seams `safe_file::publication_fault` (Python's `_publish_backup_file` patch) and
//! `backup::backup_fault` (`_backup_temp_candidate`, `_verify_backup_authority`). Each checks
//! what Python's test checks: the failure code, what the destination holds, and that no owned
//! temporary is left.

use crate::authority_store::AuthorityStore;
use crate::backup::backup_fault;
use crate::error::StoreError;
use crate::export_writer::ExportError;
use crate::safe_file::{publication_fault, Publication};
use flate2::read::GzDecoder;
use std::io::Read;
use std::path::{Path, PathBuf};

/// A fresh folder of its own under the system temporary directory.
fn workspace(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("sylvia-publication-fault-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Python's `_temporaries`: every file whose name holds `.backup-`.
fn temporaries(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(root).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(temporaries(&path));
        } else if path.file_name().unwrap().to_string_lossy().contains(".backup-") {
            found.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    found
}

fn backup_code(result: Result<(), StoreError>) -> (String, Vec<String>) {
    match result.expect_err("the backup fails") {
        StoreError::Backup(failure) => (failure.code(), failure.supplemental_codes),
        other => panic!("not a backup failure: {other:?}"),
    }
}

fn user_version(path: &Path) -> i64 {
    let connection =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    connection.query_row("PRAGMA user_version", [], |row| row.get(0)).unwrap()
}

/// A store at schema 3, whose backup changes once it is prepared to schema 12.
fn fresh(folder: &Path) -> AuthorityStore {
    AuthorityStore::open_for_application_owner(&folder.join("source.db"), None).unwrap()
}

#[test]
fn a_refused_backup_publication_keeps_the_prior_backup_and_no_temporary() {
    let folder = workspace("refused");
    let backup = folder.join("backup.db");
    let mut store = fresh(&folder);
    store.backup_database(&backup).unwrap();
    let prior = std::fs::read(&backup).unwrap();
    store.prepare_new_campaign_storage().unwrap();
    publication_fault::set(Some(Publication::NotPublished));
    let refused = store.backup_database(&backup);
    publication_fault::set(None);
    assert_eq!(backup_code(refused).0, "backup_publication_replace_failed");
    assert_eq!(std::fs::read(&backup).unwrap(), prior);
    assert!(temporaries(&folder).is_empty());
    store.backup_database(&backup).unwrap();
    assert_eq!(user_version(&backup), 12, "the retry publishes the current profile");
    store.close();
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn an_uncertain_backup_durability_is_reported_not_claimed() {
    let folder = workspace("uncertain");
    let backup = folder.join("backup.db");
    let mut store = fresh(&folder);
    store.prepare_new_campaign_storage().unwrap();
    publication_fault::set(Some(Publication::DurabilityUncertain));
    let reported = store.backup_database(&backup);
    publication_fault::set(None);
    assert_eq!(backup_code(reported).0, "backup_publication_durability_uncertain");
    assert_eq!(user_version(&backup), 12, "the published copy is kept");
    assert!(temporaries(&folder).is_empty());
    store.close();
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn an_uncertain_pre_migration_backup_stops_the_migration_and_can_retry() {
    let folder = workspace("pre-migration");
    let database = folder.join("source.db");
    let mut store = fresh(&folder);
    publication_fault::set(Some(Publication::DurabilityUncertain));
    let refused = store.prepare_new_campaign_storage();
    publication_fault::set(None);
    assert_eq!(backup_code(refused).0, "backup_publication_durability_uncertain");
    assert_eq!(user_version(&database), 3);
    store.prepare_new_campaign_storage().unwrap();
    assert_eq!(user_version(&database), 12);
    store.close();
    assert!(temporaries(&folder).is_empty());
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn export_publication_outcomes_preserve_or_retain_honestly() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/export_capture/story.sqlite3.gz");
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(base).unwrap()).read_to_end(&mut bytes).unwrap();
    for (name, reported, code) in [
        ("export-refused", Publication::NotPublished, "portable_export_move_file_ex_failed"),
        (
            "export-uncertain",
            Publication::DurabilityUncertain,
            "portable_export_publication_durability_uncertain",
        ),
    ] {
        let folder = workspace(name);
        std::fs::write(folder.join("source.db"), &bytes).unwrap();
        let mut store = fresh(&folder);
        let archive = folder.join("campaign.sylvia-gm-campaign");
        store.export_campaign("campaign-story", &archive, false).unwrap();
        let prior = std::fs::read(&archive).unwrap();
        publication_fault::set(Some(reported));
        let failed = store.export_campaign("campaign-story", &archive, true);
        publication_fault::set(None);
        match failed {
            Err(ExportError::Failure(failure)) => assert_eq!(failure.code, code, "{name}"),
            other => panic!("{name}: {other:?}"),
        }
        if reported == Publication::NotPublished {
            assert_eq!(std::fs::read(&archive).unwrap(), prior, "{name}");
        } else {
            assert_ne!(std::fs::read(&archive).unwrap(), prior, "{name}");
            crate::archive_validation::validate_campaign_archive(&archive, "campaign-story").unwrap();
        }
        assert!(temporaries(&folder).is_empty(), "{name}");
        store.close();
        let _ = std::fs::remove_dir_all(&folder);
    }
}

#[test]
fn a_temporary_claim_never_reuses_an_existing_name() {
    let folder = workspace("claim");
    let backup = folder.join("backup.db");
    let foreign = folder.join(".backup.db.backup-foreign.tmp");
    std::fs::write(&foreign, b"not ours").unwrap();
    let mut store = fresh(&folder);
    backup_fault::offer_first(vec![foreign.clone()]);
    let result = store.backup_database(&backup);
    backup_fault::offer_first(Vec::new());
    result.unwrap();
    assert_eq!(std::fs::read(&foreign).unwrap(), b"not ours");
    assert_eq!(temporaries(&folder), [".backup.db.backup-foreign.tmp"]);
    store.close();
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_failure_after_the_claim_removes_only_the_owned_temporary() {
    let folder = workspace("verify");
    let backup = folder.join("backup.db");
    let mut store = fresh(&folder);
    store.backup_database(&backup).unwrap();
    let prior = std::fs::read(&backup).unwrap();
    backup_fault::set_unverifiable(true);
    let refused = store.backup_database(&backup);
    backup_fault::set_unverifiable(false);
    assert_eq!(backup_code(refused), ("backup_verification_failed".to_owned(), Vec::new()));
    assert_eq!(std::fs::read(&backup).unwrap(), prior);
    assert!(temporaries(&folder).is_empty());
    store.close();
    let _ = std::fs::remove_dir_all(&folder);
}

/// Python's Linux descriptor tests (`@linux_only`), run where the build is Linux.
#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use crate::safe_file::linux::sync_fault;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use sylvia_domain::authority::CampaignExportResult;

    fn story_store(folder: &Path) -> AuthorityStore {
        let base =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/export_capture/story.sqlite3.gz");
        let mut bytes = Vec::new();
        GzDecoder::new(std::fs::File::open(base).unwrap()).read_to_end(&mut bytes).unwrap();
        std::fs::write(folder.join("source.db"), bytes).unwrap();
        fresh(folder)
    }

    fn export_code(result: Result<CampaignExportResult, ExportError>) -> String {
        match result {
            Err(ExportError::Failure(failure)) => failure.code,
            other => panic!("not an export failure: {other:?}"),
        }
    }

    /// `test_linux_refuses_link_targets_and_hardlink_aliases`.
    #[test]
    fn link_targets_and_hardlink_aliases_are_refused() {
        let folder = workspace("links");
        let pointee = folder.join("pointee.db");
        std::fs::write(&pointee, b"pointee").unwrap();
        let symlink = folder.join("symlink.db");
        std::os::unix::fs::symlink(&pointee, &symlink).unwrap();
        let linked_parent = folder.join("linked-parent");
        std::os::unix::fs::symlink(&folder, &linked_parent).unwrap();
        let mut store = story_store(&folder);
        let hardlink = folder.join("hardlink.db");
        std::fs::hard_link(folder.join("source.db"), &hardlink).unwrap();
        for (target, code) in [
            (symlink.clone(), "backup_target_envelope_attributes_unsupported"),
            (linked_parent.join("backup.db"), "backup_target_envelope_attributes_unsupported"),
            (hardlink, "backup_target_envelope_source_alias"),
        ] {
            assert_eq!(backup_code(store.backup_database(&target)).0, code, "{}", target.display());
        }
        assert_eq!(
            export_code(store.export_campaign("campaign-story", &symlink, false)),
            "portable_export_destination_reparse"
        );
        store.close();
        assert_eq!(std::fs::read(&pointee).unwrap(), b"pointee");
        assert!(std::fs::symlink_metadata(&symlink).unwrap().file_type().is_symlink());
        assert!(temporaries(&folder).is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// `test_linux_refuses_tmpfs_destinations`, where `/dev/shm` is tmpfs.
    #[test]
    fn tmpfs_destinations_are_refused() {
        let shm = Path::new("/dev/shm");
        let mountinfo = std::fs::read_to_string("/proc/self/mountinfo").unwrap();
        let real = std::fs::canonicalize(shm).unwrap();
        if crate::safe_file::mount_filesystem_type(&mountinfo, &real.to_string_lossy()).as_deref()
            != Some("tmpfs")
        {
            return;
        }
        let folder = workspace("tmpfs");
        let mut store = story_store(&folder);
        let pid = std::process::id();
        assert_eq!(
            backup_code(store.backup_database(&shm.join(format!("sylvia-{pid}.db")))).0,
            "backup_target_envelope_volume_unsupported"
        );
        assert_eq!(
            export_code(store.export_campaign(
                "campaign-story",
                &shm.join(format!("sylvia-{pid}.zip")),
                false
            )),
            "portable_export_destination_unsupported"
        );
        store.close();
        let left = std::fs::read_dir(shm)
            .unwrap()
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().contains(&format!("sylvia-{pid}")));
        assert!(!left);
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// `test_linux_temporary_is_private_and_never_follows_a_planted_link`: the planted name is
    /// skipped, the link and its target untouched, and the copy is private (the rename keeps the
    /// temporary's 0600, so the published backup shows it).
    #[test]
    fn the_temporary_is_private_and_never_follows_a_planted_link() {
        let folder = workspace("planted");
        let backup = folder.join("backup.db");
        let pointee = folder.join("pointee");
        std::fs::write(&pointee, b"pointee").unwrap();
        let planted = folder.join(".backup.db.backup-planted.tmp");
        std::os::unix::fs::symlink(&pointee, &planted).unwrap();
        let mut store = fresh(&folder);
        backup_fault::offer_first(vec![planted.clone()]);
        let result = store.backup_database(&backup);
        backup_fault::offer_first(Vec::new());
        result.unwrap();
        assert_eq!(std::fs::metadata(&backup).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read(&pointee).unwrap(), b"pointee");
        assert!(std::fs::symlink_metadata(&planted).unwrap().file_type().is_symlink());
        store.close();
        let _ = std::fs::remove_dir_all(&folder);
    }

    fn swap(path: &Path) {
        let impostor = path.with_file_name("impostor");
        std::fs::write(&impostor, b"foreign").unwrap();
        std::fs::rename(&impostor, path).unwrap();
    }

    /// `test_linux_cleanup_never_unlinks_a_file_that_took_the_claimed_name`.
    #[test]
    fn cleanup_never_unlinks_a_file_that_took_the_claimed_name() {
        let folder = workspace("swapped");
        let mut store = fresh(&folder);
        backup_fault::set_unverifiable(true);
        backup_fault::set_before_main_cleanup_disposition(Some(swap));
        let refused = store.backup_database(&folder.join("backup.db"));
        backup_fault::set_unverifiable(false);
        backup_fault::set_before_main_cleanup_disposition(None);
        let (code, supplemental) = backup_code(refused);
        assert_eq!(code, "backup_verification_failed");
        assert!(
            supplemental.iter().any(|code| code == "backup_cleanup_main_disposition_failed"),
            "{supplemental:?}"
        );
        let survivors = temporaries(&folder);
        assert_eq!(survivors.len(), 1);
        assert_eq!(std::fs::read(folder.join(&survivors[0])).unwrap(), b"foreign");
        store.close();
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// `test_linux_publication_syncs_the_pinned_directory`: a backup and an export each sync the
    /// destination directory they pinned.
    #[test]
    fn publication_syncs_the_pinned_directory() {
        let folder = workspace("synced");
        let exports = folder.join("exports");
        std::fs::create_dir_all(&exports).unwrap();
        let mut store = story_store(&folder);
        sync_fault::take_synced();
        store.backup_database(&exports.join("backup.db")).unwrap();
        store.export_campaign("campaign-story", &exports.join("durable.zip"), false).unwrap();
        let held = std::fs::metadata(&exports).unwrap();
        assert_eq!(sync_fault::take_synced(), vec![(held.dev(), held.ino()); 2]);
        store.close();
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// `test_linux_failed_directory_sync_reports_uncertain_durability`.
    #[test]
    fn a_failed_directory_sync_reports_uncertain_durability() {
        let folder = workspace("sync-failed");
        let backup = folder.join("backup.db");
        let mut store = fresh(&folder);
        store.prepare_new_campaign_storage().unwrap();
        sync_fault::set_failing(true);
        let reported = store.backup_database(&backup);
        sync_fault::set_failing(false);
        assert_eq!(backup_code(reported).0, "backup_publication_durability_uncertain");
        assert_eq!(user_version(&backup), 12, "the renamed copy is kept");
        assert!(temporaries(&folder).is_empty());
        store.close();
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// `test_linux_publication_refuses_a_replaced_parent_directory`.
    #[test]
    fn publication_refuses_a_replaced_parent_directory() {
        let folder = workspace("replaced-parent");
        let parent = folder.join("parent");
        std::fs::create_dir_all(&parent).unwrap();
        let source = parent.join("source.tmp");
        std::fs::write(&source, b"new").unwrap();
        let held = std::fs::metadata(&parent).unwrap();
        let moved = folder.join("moved");
        std::fs::rename(&parent, &moved).unwrap();
        std::fs::create_dir_all(&parent).unwrap();
        std::fs::write(parent.join("source.tmp"), b"other").unwrap();
        let outcome =
            crate::safe_file::publish_replace(&source, &parent.join("target"), (held.dev(), held.ino()));
        assert_eq!(outcome, Publication::NotPublished);
        assert!(!parent.join("target").exists());
        assert_eq!(std::fs::read(moved.join("source.tmp")).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
