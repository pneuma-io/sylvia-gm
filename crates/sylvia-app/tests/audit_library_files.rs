//! Library and bundled-source file situations from Python's tests that no vector reaches
//! (lane 1 test audit, `docs/rust-port/test-audit/lane-1.md`):
//!
//! - a library listing never sees a half-saved character (`test_builder_library`, gap E):
//!   a save stages its files outside the library and renames the finished entry in;
//! - a failed bundled admission is not kept: the next call admits again
//!   (`test_bundled_metadata_reuse`, gap F);
//! - bundled package text is independent of the checkout's line endings: CRLF text files give
//!   the same archive, other files keep their bytes (`test_alpha_manual_campaign_plan`, gap AJ).
//! - a library entry whose cleanup fails is restored for an exact retry
//!   (`test_reusable_library_deletion`, gap AF).

use std::path::{Path, PathBuf};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::reusable_participants::compatible_reusable_participants;
use sylvia_domain::authority::{PackageLockEntry, PackageRole};

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A fresh, empty folder under Cargo's per-test temporary root.
fn work_folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("audit-library-files").join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn copy_tree(from: &Path, to: &Path, edit: &dyn Fn(&Path, Vec<u8>) -> Vec<u8>) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_tree(&path, &target, edit);
        } else {
            std::fs::write(&target, edit(&path, std::fs::read(&path).unwrap())).unwrap();
        }
    }
}

fn sources_with_srd(srd_root: PathBuf) -> BundledSources {
    BundledSources { srd_root, ..BundledSources::from_repository_root(&repository_root()) }
}

#[test]
fn a_half_saved_character_is_never_listed() {
    let storage = work_folder("half-saved");
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&repository_root()));
    let authority = bundled.bundled_rift_authority().unwrap();
    let package = PackageLockEntry::new(
        &authority.ruleset.package_id,
        &authority.ruleset.version,
        &authority.ruleset.content_sha256,
        PackageRole::Primary,
        0,
        Vec::new(),
        Vec::new(),
    )
    .unwrap();
    let declaration = bundled.bundled_rift_participant_declaration().unwrap();
    // What the folder holds while a save has written its profile and not yet its other files:
    // the entry is staged beside the library, and the library itself is empty.
    let staged = storage.join(".participant-save-held").join("reusable-participant-held");
    std::fs::create_dir_all(&staged).unwrap();
    std::fs::write(staged.join("profile.md"), "Mira watches the harbor.").unwrap();
    std::fs::create_dir_all(storage.join("participants")).unwrap();
    let mut reported = Vec::new();
    let mut on_invalid = |name: &str, error: &sylvia_domain::error::DomainError| {
        reported.push(format!("{name}: {}", error.message()))
    };
    let listed = compatible_reusable_participants(
        &storage,
        &package,
        &declaration,
        &authority.setting,
        None,
        None,
        Some(&mut on_invalid),
    )
    .unwrap();
    assert!(listed.is_empty(), "a staged save must not be listed");
    assert!(reported.is_empty(), "a staged save is not a damaged entry: {reported:?}");
}

#[test]
fn a_failed_bundled_admission_is_admitted_again() {
    let folder = work_folder("failed-admission");
    let srd = folder.join("srd-lite");
    let source = repository_root().join("rulesets").join("srd-lite");
    copy_tree(&source, &srd, &|_, bytes| bytes);
    let record = srd.join("package-record.json");
    let good = std::fs::read(&record).unwrap();
    std::fs::write(&record, b"{").unwrap();
    let bundled = BundledPackages::new(sources_with_srd(srd.clone()));
    assert!(bundled.bundled_srd_archive().is_err(), "an invalid bundled source must fail");
    // Python's lru_cache keeps only a success: the corrected source is admitted on the next call.
    std::fs::write(&record, &good).unwrap();
    let expected = BundledPackages::new(BundledSources::from_repository_root(&repository_root()))
        .bundled_srd_archive()
        .unwrap();
    assert_eq!(bundled.bundled_srd_archive().unwrap(), expected);
}

#[test]
fn bundled_text_ignores_checkout_line_endings() {
    let folder = work_folder("line-endings");
    let source = repository_root().join("rulesets").join("srd-lite");
    let expected = BundledPackages::new(BundledSources::from_repository_root(&repository_root()))
        .bundled_srd_archive()
        .unwrap();
    let to_crlf = |bytes: Vec<u8>| -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len() + bytes.len() / 40);
        for (index, byte) in bytes.iter().enumerate() {
            if *byte == b'\n' && (index == 0 || bytes[index - 1] != b'\r') {
                out.push(b'\r');
            }
            out.push(*byte);
        }
        out
    };
    let text = |path: &Path| {
        matches!(path.extension().and_then(|suffix| suffix.to_str()), Some("json" | "md" | "yaml" | "yml"))
    };
    // Every text file checked out with CRLF: the same archive, byte for byte.
    let crlf = folder.join("crlf");
    copy_tree(&source, &crlf, &|path, bytes| if text(path) { to_crlf(bytes) } else { bytes });
    let converted = BundledPackages::new(sources_with_srd(crlf)).bundled_srd_archive().unwrap();
    assert_eq!(converted, expected, "CRLF text must give the LF archive");
    // The previous MIT grant is kept byte for byte (Python's `path.name == "MIT-PREVIOUS-GRANT.txt"`
    // exception), so a CRLF copy no longer matches its recorded descriptor and is refused, as
    // Python's `_srd_drafts` refuses it.
    let grant = folder.join("grant");
    copy_tree(&source, &grant, &|path, bytes| {
        if path.file_name().is_some_and(|name| name == "MIT-PREVIOUS-GRANT.txt") {
            to_crlf(bytes)
        } else {
            bytes
        }
    });
    let refused = BundledPackages::new(sources_with_srd(grant)).bundled_srd_archive().unwrap_err();
    assert_eq!(
        refused.message(),
        "Bundled SRD payload descriptor does not match source: MIT-PREVIOUS-GRANT.txt"
    );
}

/// A file opened as a virus scanner opens it: shared for reading and writing, not deleting.
#[cfg(windows)]
fn hold(path: &Path) -> std::fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2).open(path).unwrap()
}

#[cfg(windows)]
fn file_names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// `test_reusable_library_deletion`'s cleanup failures (gap AF), with a real lock where Python's
/// tests replace `Path.unlink`: a held `profile.md` or `plan.md` cannot be removed, the files
/// already removed are restored, the entry lists again, and an exact retry deletes it. Python
/// with the same lock answers `OSError: Some saved content could not be removed; the original
/// entry was restored for retry` for both, and the retry `True`.
#[cfg(windows)]
#[test]
fn a_held_library_file_restores_the_entry_for_an_exact_retry() {
    use sylvia_app::reusable_participants::{delete_reusable_participant, save_reusable_participant};
    use sylvia_app::reusable_plans::{
        delete_reusable_campaign_plan, reusable_campaign_plan_catalog, save_reusable_rift_plan,
    };
    const RESTORED: &str =
        "Some saved content could not be removed; the original entry was restored for retry";
    let storage = work_folder("deletion");
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&repository_root()));
    let authority = bundled.bundled_rift_authority().unwrap();
    let package = PackageLockEntry::new(
        &authority.ruleset.package_id,
        &authority.ruleset.version,
        &authority.ruleset.content_sha256,
        PackageRole::Primary,
        0,
        Vec::new(),
        Vec::new(),
    )
    .unwrap();
    let declaration = bundled.bundled_rift_participant_declaration().unwrap();
    let starters: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(repository_root().join("src/sylvia_gm/campaign/srd-starters.json")).unwrap(),
    )
    .unwrap();
    let row = &starters[0];
    let saved = save_reusable_participant(
        &storage,
        "retry",
        "player_character",
        row["summary"].as_str().unwrap(),
        &row["authored_profile"],
        &row["participant"],
        &row["entity_state"],
        &package,
        &declaration,
        &authority.setting,
        None,
        None,
        None,
    )
    .unwrap();
    let entry = storage.join("participants").join(&saved.artifact_id);
    let confirmation = format!("permanently delete {}", saved.artifact_id);
    let file = hold(&entry.join("profile.md"));
    let failed =
        delete_reusable_participant(&storage, &saved.artifact_id, &saved.content_sha256, &confirmation);
    drop(file);
    let error = failed.unwrap_err();
    assert_eq!((error.python_class(), error.message()), ("OSError", RESTORED));
    assert_eq!(file_names(&entry), ["payload.json", "profile.md", "record.json"]);
    let listed = compatible_reusable_participants(
        &storage,
        &package,
        &declaration,
        &authority.setting,
        None,
        None,
        None,
    )
    .unwrap();
    assert_eq!(
        listed.iter().map(|item| item.artifact_id.as_str()).collect::<Vec<_>>(),
        [saved.artifact_id.as_str()]
    );
    assert!(delete_reusable_participant(&storage, &saved.artifact_id, &saved.content_sha256, &confirmation)
        .unwrap());

    let rift = bundled.bundled_rift_campaign_plan().unwrap();
    let plan = save_reusable_rift_plan(
        &storage,
        &bundled,
        "plan",
        "Retry Rift",
        &rift.payload,
        &rift.readable_markdown,
        None,
    )
    .unwrap();
    let entry = storage.join("campaign-plans").join(&plan.artifact_id);
    let confirmation = format!("permanently delete {}", plan.artifact_id);
    let file = hold(&entry.join("plan.md"));
    let failed =
        delete_reusable_campaign_plan(&storage, &plan.artifact_id, &plan.content_sha256, &confirmation);
    drop(file);
    let error = failed.unwrap_err();
    assert_eq!((error.python_class(), error.message()), ("OSError", RESTORED));
    assert_eq!(file_names(&entry), ["plan.json", "plan.md", "record.json"]);
    let catalog = reusable_campaign_plan_catalog(&storage, None, None, &bundled).unwrap();
    assert_eq!(
        catalog.iter().map(|item| item.artifact_id.as_str()).collect::<Vec<_>>(),
        [plan.artifact_id.as_str()]
    );
    assert!(delete_reusable_campaign_plan(&storage, &plan.artifact_id, &plan.content_sha256, &confirmation)
        .unwrap());
    let _ = std::fs::remove_dir_all(&storage);
}
