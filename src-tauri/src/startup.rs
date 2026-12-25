//! Start-up checks and the words a player sees when Sylvia can't start, plus the first window's
//! size.
//!
//! An owner start can fail for different reasons, and each has its own message:
//! - the owner program (or its resources) is missing: the installation is incomplete;
//! - another copy holds the data folder's owner lock: that copy is open;
//! - the owner refused the data folder's drive (`startup_refused`): which kind of drive;
//! - anything else: the data folder was refused, named in the message.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

/// Where a player reports a problem (`sylvia_owner::problem_report::ISSUE_PAGE`).
pub(crate) const ISSUE_PAGE: &str = "https://github.com/pneuma-io/sylvia-gm/issues/new";

/// Why the owner did not start, as the player is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartFailure {
    /// An interrupted update needs repairing first.
    UpdateRepair,
    /// This portable copy (or this explicit data folder) is already open in another process.
    AlreadyOpen,
    /// Another copy holds the installed data folder.
    DataInUse,
    /// The data folder is on a kind of drive Sylvia can't keep saved data on.
    DriveRefused(RefusedDrive),
    /// The owner could not open the data folder for another reason.
    DataRefused,
}

/// The kinds of drive the owner refuses for a data folder, from its `startup_refused` reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RefusedDrive {
    Removable,
    Network,
    Memory,
    Unsupported,
    Unknown,
}

/// How an owner start error carries a `startup_refused` reply: `startup_refused:<code>:<filesystem>`.
pub(crate) const STARTUP_REFUSED: &str = "startup_refused:";

/// The owner's refusal code for saved data a newer Sylvia GM wrote.
const SAVED_DATA_NEWER_VERSION: &str = "saved_data_newer_version";

/// Whether the owner refused to start because a newer Sylvia GM last wrote the saved data.
pub(crate) fn newer_data_refused(error: &str) -> bool {
    error
        .strip_prefix(STARTUP_REFUSED)
        .is_some_and(|refusal| refusal.split(':').next() == Some(SAVED_DATA_NEWER_VERSION))
}

/// The refused kind of drive and its filesystem name, when the owner's start error is a refusal
/// of the drive.
pub(crate) fn refused_drive(error: &str) -> Option<(RefusedDrive, Option<String>)> {
    if newer_data_refused(error) {
        return None;
    }
    let refusal = error.strip_prefix(STARTUP_REFUSED)?;
    let (code, filesystem) = refusal.split_once(':').unwrap_or((refusal, ""));
    let drive = match code {
        "data_folder_removable" => RefusedDrive::Removable,
        "data_folder_network" => RefusedDrive::Network,
        "data_folder_memory" => RefusedDrive::Memory,
        "data_folder_unknown" => RefusedDrive::Unknown,
        _ => RefusedDrive::Unsupported,
    };
    Some((drive, Some(filesystem.to_owned()).filter(|name| !name.is_empty())))
}

/// Which message an owner start failure gets. Only a held owner lock blames another copy, and it
/// comes before a refused drive: a copy already open on that drive is the likelier explanation.
pub(crate) fn classify_start_failure(
    update_interrupted: bool,
    lock_held: bool,
    portable: bool,
    refused: Option<RefusedDrive>,
) -> StartFailure {
    if update_interrupted {
        StartFailure::UpdateRepair
    } else if lock_held && portable {
        StartFailure::AlreadyOpen
    } else if lock_held {
        StartFailure::DataInUse
    } else if let Some(drive) = refused {
        StartFailure::DriveRefused(drive)
    } else {
        StartFailure::DataRefused
    }
}

/// The owner's lock file for a database: `<database>.authority-owner.owner.lock`, as
/// sylvia-store's `owner_lock` names it.
pub(crate) fn owner_lock_file(database: &Path) -> PathBuf {
    let mut name = database.file_name().unwrap_or_default().to_os_string();
    name.push(".authority-owner.owner.lock");
    database.with_file_name(name)
}

/// Whether a running owner holds this database's lock. The probe never creates the lock file,
/// and a lock it takes is released at once, so it changes nothing an owner relies on.
pub(crate) fn owner_lock_held(database: &Path) -> bool {
    let Ok(file) = File::options().read(true).open(owner_lock_file(database)) else {
        return false;
    };
    match file.try_lock() {
        Ok(()) => {
            let _ = file.unlock();
            false
        }
        Err(TryLockError::WouldBlock) => true,
        Err(TryLockError::Error(_)) => false,
    }
}

/// The packaged files a desktop program needs beside it, when one is missing: the owner
/// program, and in a release build its staged resources folder. `None` when nothing is missing.
/// Engineering launches that name their own owner or resources are not checked.
pub(crate) fn missing_installation_part(
    program_folder: &Path,
    owner: &Path,
    check_resources: bool,
) -> Option<String> {
    if !owner.is_file() {
        return Some(
            owner
                .file_name()
                .map_or_else(|| owner.display().to_string(), |name| name.to_string_lossy().into_owned()),
        );
    }
    if check_resources && !resources_present(program_folder) {
        return Some("resources".into());
    }
    None
}

/// sylvia-base's `packaged_root_for` without an explicit root: `resources` beside the program
/// (Windows and the portable folder) or `../lib/<product>/resources` (the Linux AppImage),
/// marked by `sylvia-gm-resources.json`.
fn resources_present(program_folder: &Path) -> bool {
    const MARKER: &str = "sylvia-gm-resources.json";
    if program_folder.join("resources").join(MARKER).is_file() {
        return true;
    }
    let Some(libraries) = program_folder.parent().map(|parent| parent.join("lib")) else {
        return false;
    };
    std::fs::read_dir(libraries)
        .map(|entries| {
            entries.filter_map(Result::ok).any(|entry| entry.path().join("resources").join(MARKER).is_file())
        })
        .unwrap_or(false)
}

pub(crate) const TITLE_INSTALLATION_INCOMPLETE: &str = "Sylvia GM - installation incomplete";
pub(crate) const TITLE_ALREADY_OPEN: &str = "Sylvia GM - already open";
pub(crate) const TITLE_DATA_IN_USE: &str = "Sylvia GM - data folder in use";
pub(crate) const TITLE_DATA_UNAVAILABLE: &str = "Sylvia GM - data folder unavailable";
pub(crate) const TITLE_UPDATE_REPAIR: &str = "Sylvia GM - update repair required";
pub(crate) const TITLE_NEWER_DATA: &str = "Sylvia GM - update needed";

pub(crate) fn installation_incomplete_text(program_folder: &Path, missing: &str) -> String {
    let how_to_repair = if cfg!(windows) {
        "If you started Sylvia from inside its ZIP file, extract the whole ZIP first (right-click it and \
         choose Extract All), then start Sylvia GM.exe from the extracted folder. If you installed Sylvia, \
         run its installer again."
    } else {
        "Download Sylvia again and start the new copy."
    };
    format!(
        "Sylvia can't start because some of its files are missing from this folder:\n{}\n\nMissing: {missing}\n\n{how_to_repair}\n\nYour saved campaigns have not been changed.",
        program_folder.display()
    )
}

pub(crate) const ALREADY_OPEN_TEXT: &str =
    "This copy of Sylvia is already open. Switch to its window to carry on.";

pub(crate) fn data_in_use_text(data: &Path) -> String {
    format!(
        "Another Sylvia copy is using this data folder:\n{}\n\nClose that copy, then start Sylvia again. A different installed or portable copy keeps its own data.",
        data.display()
    )
}

pub(crate) fn data_refused_text(data: &Path, detail: Option<&str>) -> String {
    let detail = detail.map(|detail| format!("\n\nDetails: {detail}")).unwrap_or_default();
    format!(
        "Sylvia couldn't open its saved data in this folder:\n{}\n\nNothing in it was changed. Sylvia needs a folder on a local drive that it can write to, with some free space. Check the folder, then start Sylvia again.{detail}",
        data.display()
    )
}

/// The message when a newer Sylvia GM last used the data folder.
pub(crate) fn newer_data_text(data: &Path) -> String {
    format!(
        "This data folder was last used by a newer version of Sylvia GM:\n{}\n\nThis older version can't open it. Install the latest Sylvia GM, then start it again.\n\nYour saved campaigns have not been changed.",
        data.display()
    )
}

/// The message for a data folder on a refused kind of drive: which kind, the folder, and what to
/// do. A portable copy keeps its data beside the program, so it moves as a whole.
pub(crate) fn drive_refused_text(
    data: &Path,
    drive: RefusedDrive,
    filesystem: Option<&str>,
    portable: bool,
) -> String {
    let kind = match drive {
        RefusedDrive::Removable => "a removable drive, such as a USB stick or a memory card".to_owned(),
        RefusedDrive::Network => "a network drive".to_owned(),
        RefusedDrive::Memory => {
            "memory-only storage (tmpfs), which is emptied when the computer restarts".to_owned()
        }
        RefusedDrive::Unsupported => match filesystem {
            Some(name) => format!("this kind of drive ({name})"),
            None => "this kind of drive".to_owned(),
        },
        RefusedDrive::Unknown => "a drive Sylvia can't identify".to_owned(),
    };
    let what_to_do = if portable {
        "Move the whole Sylvia GM folder to a drive inside this computer, then start Sylvia again."
    } else if cfg!(windows) {
        "Sylvia's data folder has to be on a drive inside this computer."
    } else {
        "Set XDG_DATA_HOME to a folder on a drive inside this computer, then start Sylvia again."
    };
    format!(
        "This data folder is on {kind}:\n{}\n\nSylvia can't keep its saved data there. {what_to_do}\n\nNothing in the folder was changed.",
        data.display()
    )
}

pub(crate) const UPDATE_REPAIR_TEXT: &str = "Sylvia could not start the update recovery component. Keep saved data and retained update files intact. Repair with the same or a newer compatible official Sylvia version. For an installed copy, use its ordinary installer. For a portable copy, replace only application files and keep isolated-data in place. Do not open an older app against migrated data; use checkpoint recovery after repairing the application.";

/// The first main window's size, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FirstWindow {
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) min_width: f64,
    pub(crate) min_height: f64,
    pub(crate) maximized: bool,
}

const PREFERRED: (f64, f64) = (1400.0, 900.0);
const MINIMUM: (f64, f64) = (960.0, 640.0);
/// Room for the window's borders and title bar around its content, in logical pixels.
const FRAME: (f64, f64) = (16.0, 48.0);

/// The first window's size for a monitor work area (logical pixels). The preferred size when it
/// fits; otherwise the window opens maximized, and its restored and minimum sizes still fit.
pub(crate) fn first_window(work_area: Option<(f64, f64)>) -> FirstWindow {
    let Some((width, height)) = work_area.filter(|(width, height)| *width > 0.0 && *height > 0.0) else {
        return FirstWindow {
            width: PREFERRED.0,
            height: PREFERRED.1,
            min_width: MINIMUM.0,
            min_height: MINIMUM.1,
            maximized: false,
        };
    };
    let room = ((width - FRAME.0).max(1.0), (height - FRAME.1).max(1.0));
    FirstWindow {
        width: PREFERRED.0.min(room.0),
        height: PREFERRED.1.min(room.1),
        min_width: MINIMUM.0.min(room.0),
        min_height: MINIMUM.1.min(room.1),
        maximized: PREFERRED.0 > room.0 || PREFERRED.1 > room.1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn folder(name: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "sylvia-startup-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn only_a_held_lock_blames_another_copy() {
        assert_eq!(classify_start_failure(false, false, false, None), StartFailure::DataRefused);
        assert_eq!(classify_start_failure(false, false, true, None), StartFailure::DataRefused);
        assert_eq!(classify_start_failure(false, true, false, None), StartFailure::DataInUse);
        assert_eq!(classify_start_failure(false, true, true, None), StartFailure::AlreadyOpen);
        assert_eq!(classify_start_failure(true, true, true, None), StartFailure::UpdateRepair);
        assert_eq!(classify_start_failure(true, false, false, None), StartFailure::UpdateRepair);
        let usb = Some(RefusedDrive::Removable);
        assert_eq!(
            classify_start_failure(false, false, true, usb),
            StartFailure::DriveRefused(RefusedDrive::Removable)
        );
        // A copy already open on that drive explains a held lock better than the drive does.
        assert_eq!(classify_start_failure(false, true, true, usb), StartFailure::AlreadyOpen);
        assert_eq!(classify_start_failure(true, false, true, usb), StartFailure::UpdateRepair);
    }

    #[test]
    fn newer_saved_data_is_not_a_refused_drive() {
        let error = "startup_refused:saved_data_newer_version:";
        assert!(newer_data_refused(error));
        assert_eq!(refused_drive(error), None);
        assert!(!newer_data_refused("startup_refused:data_folder_removable:"));
        assert!(!newer_data_refused("Sylvia GM authority handshake failed"));
        let text = newer_data_text(Path::new("data"));
        assert!(text.contains("newer version of Sylvia GM") && text.contains("Install the latest"), "{text}");
    }

    #[test]
    fn each_refused_drive_is_named_with_what_to_do() {
        assert_eq!(refused_drive("Sylvia GM authority reply pipe closed"), None);
        for (error, drive, filesystem) in [
            ("startup_refused:data_folder_removable:", RefusedDrive::Removable, None),
            ("startup_refused:data_folder_network:nfs4", RefusedDrive::Network, Some("nfs4")),
            ("startup_refused:data_folder_memory:tmpfs", RefusedDrive::Memory, Some("tmpfs")),
            ("startup_refused:data_folder_unsupported:vfat", RefusedDrive::Unsupported, Some("vfat")),
            ("startup_refused:data_folder_unknown:", RefusedDrive::Unknown, None),
            // A code this desktop doesn't know yet still reads as a refused drive.
            ("startup_refused:data_folder_later", RefusedDrive::Unsupported, None),
        ] {
            assert_eq!(refused_drive(error), Some((drive, filesystem.map(str::to_owned))), "{error}");
        }

        let data = Path::new("E:/Sylvia GM/isolated-data");
        for (drive, filesystem, kind) in [
            (RefusedDrive::Removable, None, "a removable drive, such as a USB stick"),
            (RefusedDrive::Network, None, "a network drive"),
            (RefusedDrive::Memory, Some("tmpfs"), "memory-only storage (tmpfs)"),
            (RefusedDrive::Unsupported, Some("vfat"), "this kind of drive (vfat)"),
            (RefusedDrive::Unknown, None, "a drive Sylvia can't identify"),
        ] {
            let portable = drive_refused_text(data, drive, filesystem, true);
            assert!(portable.starts_with(&format!("This data folder is on {kind}")), "{portable}");
            assert!(portable.contains(&data.display().to_string()), "{portable}");
            assert!(
                portable.contains("Move the whole Sylvia GM folder to a drive inside this computer"),
                "{portable}"
            );
            assert!(portable.ends_with("Nothing in the folder was changed."), "{portable}");
            let installed = drive_refused_text(data, drive, filesystem, false);
            assert!(!installed.contains("Move the whole Sylvia GM folder"), "{installed}");
        }
    }

    #[test]
    fn the_lock_file_name_matches_the_store() {
        assert_eq!(
            owner_lock_file(Path::new("data/authority.sqlite3")),
            Path::new("data/authority.sqlite3.authority-owner.owner.lock")
        );
    }

    #[test]
    fn the_lock_probe_sees_a_held_lock_and_creates_nothing() {
        let root = folder("lock");
        let database = root.join("authority.sqlite3");
        assert!(!owner_lock_held(&database));
        assert!(!owner_lock_file(&database).exists(), "the probe never creates the lock file");

        std::fs::write(owner_lock_file(&database), b"0").unwrap();
        assert!(!owner_lock_held(&database), "a lock file nobody holds is free");
        let holder = File::options().read(true).append(true).open(owner_lock_file(&database)).unwrap();
        holder.try_lock().unwrap();
        assert!(owner_lock_held(&database));
        holder.unlock().unwrap();
        assert!(!owner_lock_held(&database));
        // The probe released what it took: the owner can still lock it.
        holder.try_lock().expect("the probe left the lock free");
        drop(holder);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_missing_owner_or_resources_folder_is_an_incomplete_installation() {
        let root = folder("install");
        let program = root.join("bin");
        std::fs::create_dir_all(&program).unwrap();
        let owner = program.join("sylvia-gm-owner.exe");
        assert_eq!(missing_installation_part(&program, &owner, true).as_deref(), Some("sylvia-gm-owner.exe"));

        std::fs::write(&owner, b"").unwrap();
        assert_eq!(missing_installation_part(&program, &owner, false), None);
        assert_eq!(missing_installation_part(&program, &owner, true).as_deref(), Some("resources"));

        // Windows and portable: resources beside the program.
        std::fs::create_dir_all(program.join("resources")).unwrap();
        assert_eq!(
            missing_installation_part(&program, &owner, true).as_deref(),
            Some("resources"),
            "unmarked"
        );
        std::fs::write(program.join("resources/sylvia-gm-resources.json"), b"{}").unwrap();
        assert_eq!(missing_installation_part(&program, &owner, true), None);

        // Linux AppImage: usr/bin beside usr/lib/<product>/resources.
        std::fs::remove_dir_all(program.join("resources")).unwrap();
        let staged = root.join("lib").join("Sylvia GM").join("resources");
        std::fs::create_dir_all(&staged).unwrap();
        std::fs::write(staged.join("sylvia-gm-resources.json"), b"{}").unwrap();
        assert_eq!(missing_installation_part(&program, &owner, true), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn messages_name_the_folder_and_say_what_to_do() {
        let data = Path::new("/home/player/.local/share/com.pneuma-io.sylvia-gm");
        let refused = data_refused_text(data, None);
        assert!(refused.contains(&data.display().to_string()));
        assert!(!refused.contains("another") && !refused.contains("Another"), "{refused}");
        assert!(data_refused_text(data, Some("Permission denied")).ends_with("Details: Permission denied"));
        let in_use = data_in_use_text(data);
        assert!(in_use.contains(&data.display().to_string()) && in_use.starts_with("Another Sylvia copy"));
        let incomplete =
            installation_incomplete_text(Path::new("C:/Temp/Temp1_Sylvia"), "sylvia-gm-owner.exe");
        assert!(incomplete.contains("Missing: sylvia-gm-owner.exe"));
        assert!(incomplete.contains("have not been changed"));
        if cfg!(windows) {
            assert!(incomplete.contains("Extract All"));
        }
    }

    #[test]
    fn the_first_window_fits_its_work_area() {
        // A large screen keeps the preferred size.
        let large = first_window(Some((1920.0, 1040.0)));
        assert_eq!((large.width, large.height, large.maximized), (1400.0, 900.0, false));
        assert_eq!((large.min_width, large.min_height), (960.0, 640.0));
        // No monitor information: the preferred size.
        assert_eq!(first_window(None), large);
        assert_eq!(first_window(Some((0.0, 0.0))), large);

        // 1024x768 with a 40-pixel taskbar, 1366x768, and 1920x1080 at 125 %.
        for work_area in [(1024.0, 728.0), (1366.0, 728.0), (1536.0, 824.0), (800.0, 560.0)] {
            let first = first_window(Some(work_area));
            assert!(first.maximized, "{work_area:?}");
            assert!(
                first.width + FRAME.0 <= work_area.0 && first.height + FRAME.1 <= work_area.1,
                "{work_area:?}"
            );
            assert!(first.min_width <= first.width && first.min_height <= first.height, "{work_area:?}");
        }
        let small = first_window(Some((1024.0, 728.0)));
        assert_eq!((small.min_width, small.min_height), (960.0, 640.0));
    }
}
