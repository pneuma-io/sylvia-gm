//! A start-up that failed because the data folder is on a drive the store won't keep data on: a
//! removable drive, a network drive, memory-only storage (tmpfs), or another kind of filesystem.
//! The owner then replies `startup_refused` with the kind, so the desktop can say which and what
//! to do, and its diagnostics record the kind instead of `internal_error`.
//!
//! The store refuses such a folder at the first start's pre-migration backup
//! (`safe_file::volume_admission`); a start that failed there is told apart from any other
//! failure by asking the same admission about the data folder afterwards.

use serde_json::{json, Value as Json};
use std::path::Path;
use sylvia_store::safe_file::{
    volume_admission, volume_filesystem_type, VOLUME_REMOTE, VOLUME_REMOVABLE, VOLUME_UNKNOWN,
};

/// The diagnostics and reply codes, one per kind of refused drive.
pub const DATA_FOLDER_REMOVABLE: &str = "data_folder_removable";
pub const DATA_FOLDER_NETWORK: &str = "data_folder_network";
pub const DATA_FOLDER_MEMORY: &str = "data_folder_memory";
pub const DATA_FOLDER_UNSUPPORTED: &str = "data_folder_unsupported";
pub const DATA_FOLDER_UNKNOWN: &str = "data_folder_unknown";

/// Filesystems held only in memory, emptied when the computer restarts.
const MEMORY_FILESYSTEMS: [&str; 2] = ["tmpfs", "ramfs"];

/// The code for an admission refusal (`safe_file::VOLUME_*`) and the folder's filesystem type.
pub fn refusal_code(reason: &str, filesystem: Option<&str>) -> &'static str {
    if filesystem.is_some_and(|name| MEMORY_FILESYSTEMS.contains(&name)) {
        DATA_FOLDER_MEMORY
    } else if reason == VOLUME_REMOVABLE {
        DATA_FOLDER_REMOVABLE
    } else if reason == VOLUME_REMOTE {
        DATA_FOLDER_NETWORK
    } else if reason == VOLUME_UNKNOWN {
        DATA_FOLDER_UNKNOWN
    } else {
        DATA_FOLDER_UNSUPPORTED
    }
}

/// The refusal for a database whose folder the store won't admit, or `None` when it would.
pub fn for_database(database: &Path) -> Option<(&'static str, Option<String>)> {
    let reason = volume_admission(database)?;
    let filesystem = volume_filesystem_type(database);
    Some((refusal_code(reason, filesystem.as_deref()), filesystem))
}

/// The saved data was last written by a newer Sylvia GM than this one.
pub const SAVED_DATA_NEWER_VERSION: &str = "saved_data_newer_version";

/// The reply when the saved data was last written by a newer Sylvia GM.
pub fn newer_version_reply() -> Json {
    json!({
        "ok": false,
        "type": "startup_refused",
        "error": {
            "code": SAVED_DATA_NEWER_VERSION,
            "message": "This saved data was last used by a newer version of Sylvia GM",
            "filesystem": null,
        },
    })
}

/// The reply the desktop reads in place of `ready`.
pub fn reply(code: &str, filesystem: Option<&str>) -> Json {
    json!({
        "ok": false,
        "type": "startup_refused",
        "error": {
            "code": code,
            "message": "Sylvia can't keep its saved data on this kind of drive",
            "filesystem": filesystem,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sylvia_store::safe_file::{classify_filesystem, VOLUME_UNSUPPORTED};

    #[test]
    fn each_refused_kind_has_its_own_code() {
        // Windows drive types.
        assert_eq!(refusal_code(VOLUME_REMOVABLE, None), DATA_FOLDER_REMOVABLE);
        assert_eq!(refusal_code(VOLUME_REMOTE, None), DATA_FOLDER_NETWORK);
        assert_eq!(refusal_code(VOLUME_UNKNOWN, None), DATA_FOLDER_UNKNOWN);
        assert_eq!(refusal_code(VOLUME_UNSUPPORTED, None), DATA_FOLDER_UNSUPPORTED);
        // Linux filesystems, as the store classifies them.
        for (filesystem, code) in [
            ("tmpfs", DATA_FOLDER_MEMORY),
            ("ramfs", DATA_FOLDER_MEMORY),
            ("nfs4", DATA_FOLDER_NETWORK),
            ("cifs", DATA_FOLDER_NETWORK),
            ("vfat", DATA_FOLDER_UNSUPPORTED),
            ("exfat", DATA_FOLDER_UNSUPPORTED),
            ("squashfs", DATA_FOLDER_UNSUPPORTED),
        ] {
            let reason = classify_filesystem(Some(filesystem)).expect("the store refuses it");
            assert_eq!(refusal_code(reason, Some(filesystem)), code, "{filesystem}");
        }
        for admitted in ["ext4", "xfs", "btrfs", "overlay"] {
            assert_eq!(classify_filesystem(Some(admitted)), None, "{admitted}");
        }
    }

    #[test]
    fn newer_saved_data_has_its_own_refusal() {
        let refused = newer_version_reply();
        assert_eq!(refused["type"], "startup_refused");
        assert_eq!(refused["ok"], false);
        assert_eq!(refused["error"]["code"], SAVED_DATA_NEWER_VERSION);
        assert!(refused["error"]["filesystem"].is_null());
    }

    #[test]
    fn the_reply_names_the_kind_and_the_filesystem() {
        let refused = reply(DATA_FOLDER_MEMORY, Some("tmpfs"));
        assert_eq!(refused["type"], "startup_refused");
        assert_eq!(refused["ok"], false);
        assert_eq!(refused["error"]["code"], DATA_FOLDER_MEMORY);
        assert_eq!(refused["error"]["filesystem"], "tmpfs");
        assert!(reply(DATA_FOLDER_REMOVABLE, None)["error"]["filesystem"].is_null());
    }

    #[test]
    fn a_folder_on_a_local_disk_is_not_refused() {
        let folder = std::env::temp_dir().join(format!("sylvia-startup-refusal-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        // The test machines keep their temporary folder on a fixed disk (Windows) or ext4 (Linux).
        if volume_admission(&folder.join("authority.sqlite3")).is_none() {
            assert_eq!(for_database(&folder.join("authority.sqlite3")), None);
        }
        let _ = std::fs::remove_dir_all(&folder);
    }
}
