//! Every saved profile recorded in the repository opens as the application owner opens it at
//! startup: the paired runs' starting and final databases, the fixtures and the ready-made
//! profiles. A profile a run leaves behind is often compared row for row and never reopened, so a
//! state Sylvia makes but its own startup refuses would otherwise go unseen.
//!
//! A draft Builder is still making (no Ruleset, so no game basis) can be renamed, archived,
//! restored and trashed before play, and its lifecycle receipts have no basis turn or lock: the
//! lifecycle paired run's final database has such a draft.

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use sylvia_store::AuthorityStore;

const RECORDS_INVALID: &str = "Saved campaign records failed an integrity check";

/// The recorded profiles startup refuses, each with its refusal. None is a state Sylvia makes.
const REFUSED: &[(&str, &str, &str)] = &[
    (
        "sylvia-app/tests/vectors/create_campaign/characters/final.sqlite3.gz",
        RECORDS_INVALID,
        "the run creates a campaign already archived, which only a test can ask for",
    ),
    (
        "sylvia-app/tests/vectors/create_campaign/clockwork/final.sqlite3.gz",
        RECORDS_INVALID,
        "the run creates a campaign already archived, which only a test can ask for",
    ),
    (
        "sylvia-app/tests/vectors/narration_attempt/final.sqlite3.gz",
        RECORDS_INVALID,
        "the run writes a synthetic canonical event with SQL",
    ),
    (
        "sylvia-store/tests/vectors/actions/commit_then_replay.sqlite3.gz",
        RECORDS_INVALID,
        "the run commits actions straight to the store with a placeholder payload hash",
    ),
    (
        "sylvia-store/tests/vectors/actions/failed_action.sqlite3.gz",
        RECORDS_INVALID,
        "the run commits actions straight to the store with a placeholder payload hash",
    ),
    (
        "sylvia-store/tests/vectors/actions/foreign_namespace.sqlite3.gz",
        RECORDS_INVALID,
        "the run commits actions straight to the store with a placeholder payload hash",
    ),
    (
        "sylvia-store/tests/vectors/actions/interrupted_before_commit.sqlite3.gz",
        RECORDS_INVALID,
        "the run commits actions straight to the store with a placeholder payload hash",
    ),
    (
        "sylvia-store/tests/vectors/actions/stale_and_wrong_writer.sqlite3.gz",
        RECORDS_INVALID,
        "the run commits actions straight to the store with a placeholder payload hash",
    ),
    (
        "sylvia-store/tests/vectors/actions/turn_closed_then_reopened.sqlite3.gz",
        RECORDS_INVALID,
        "the run commits actions straight to the store with a placeholder payload hash",
    ),
    (
        "sylvia-store/tests/vectors/fixtures/v5_predecessor.sqlite3.gz",
        "Authority schema identity does not match its version",
        "a schema-5 database in the predecessor state has no lifecycle tables",
    ),
    (
        "sylvia-store/tests/vectors/fixtures/v5_probe01.sqlite3.gz",
        "Authority schema identity does not match its version",
        "a schema-5 database in the probe-01 state has no lifecycle tables",
    ),
    (
        "sylvia-store/tests/vectors/session_pages/children_and_review.sqlite3.gz",
        RECORDS_INVALID,
        "its generator marks it not_a_valid_starting_state: no owner command puts a Plan's source session in review",
    ),
];

/// The folders holding recorded profiles, under `crates`.
const FOLDERS: &[&str] = &[
    "sylvia-app/tests/vectors",
    "sylvia-owner/tests/vectors",
    "sylvia-store/tests/vectors",
    "sylvia-compare/fixtures",
];

fn crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn collect(folder: &Path, profiles: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, profiles);
        } else if path.to_string_lossy().ends_with(".sqlite3.gz")
            || path.to_string_lossy().ends_with(".sqlite3")
        {
            profiles.push(path);
        }
    }
}

/// `profile`'s path under `crates`, with forward slashes.
fn name(profile: &Path) -> String {
    let relative = profile.strip_prefix(crates()).unwrap();
    relative.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// Opens `profile` as startup does, in a fresh folder of its own; `Err` holds the refusal.
fn open(profile: &Path, folder: &Path) -> Result<(), String> {
    let bytes = if profile.to_string_lossy().ends_with(".gz") {
        let mut bytes = Vec::new();
        GzDecoder::new(std::fs::File::open(profile).unwrap()).read_to_end(&mut bytes).unwrap();
        bytes
    } else {
        std::fs::read(profile).unwrap()
    };
    let _ = std::fs::remove_dir_all(folder);
    std::fs::create_dir_all(folder).unwrap();
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, bytes).unwrap();
    let opened = match AuthorityStore::open_for_application_owner(&database, None) {
        Ok(mut store) => {
            store.close();
            Ok(())
        }
        Err(error) => Err(error.at_startup().message),
    };
    let _ = std::fs::remove_dir_all(folder);
    opened
}

#[test]
fn a_profile_whose_drafts_changed_before_play_opens() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("draft-lifecycle-startup");
    let profile = crates().join("sylvia-app/tests/vectors/lifecycle/lifecycle_runs.sqlite3.gz");
    open(&profile, &root).unwrap();
}

#[test]
fn every_recorded_profile_opens_at_startup() {
    let mut profiles = Vec::new();
    for folder in FOLDERS {
        collect(&crates().join(folder), &mut profiles);
    }
    profiles.sort();
    assert!(profiles.len() > 300, "found only {} recorded profiles", profiles.len());
    for (refused, _, _) in REFUSED {
        assert!(profiles.contains(&crates().join(refused)), "{refused} is not a recorded profile");
    }

    // Each profile opens on its own; the larger ones take seconds, so they share the cores.
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("recorded-profiles");
    let next = AtomicUsize::new(0);
    let failures = Mutex::new(Vec::new());
    let workers = std::thread::available_parallelism().map_or(4, |count| count.get()).min(16);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(profile) = profiles.get(index) else { break };
                let name = name(profile);
                let opened = open(profile, &root.join(index.to_string()));
                let expected = REFUSED.iter().find(|(refused, _, _)| *refused == name);
                let failure = match (opened, expected) {
                    (Ok(()), None) => None,
                    (Err(message), Some((_, refusal, _))) if message == *refusal => None,
                    (Err(message), None) => Some(format!("{name}: refused ({message})")),
                    (Err(message), Some((_, refusal, _))) => {
                        Some(format!("{name}: refused with {message:?}, not {refusal:?}"))
                    }
                    (Ok(()), Some((_, _, why))) => {
                        Some(format!("{name}: opens, but is listed as refused ({why})"))
                    }
                };
                failures.lock().unwrap().extend(failure);
            });
        }
    });
    let _ = std::fs::remove_dir_all(&root);
    let mut failures = failures.into_inner().unwrap();
    failures.sort();
    assert!(failures.is_empty(), "{} recorded profiles:\n{}", failures.len(), failures.join("\n"));
}
