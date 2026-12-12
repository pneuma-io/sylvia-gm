//! The operating-system primitives behind database backup and portable export.
//!
//! Backup and export share one publication sequence (in [`crate::backup`]): exclusively create
//! a private temporary file beside the destination, fill and verify it, flush it, then replace
//! the destination in one atomic step. Only the primitives that sequence needs from the
//! operating system live here, with a Windows and a Linux implementation of the same functions.
//! Any other platform reports every target as lexically unsupported.
//!
//! Handles are owned [`std::fs::File`]s. Dropping a `File` cannot report failure, so
//! [`close_handle`] reports success once the handle is released.

use std::fs::File;
use std::path::Path;

#[cfg(target_os = "linux")]
pub(crate) mod linux;
#[cfg(target_os = "linux")]
use linux as sys;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as sys;
#[cfg(not(any(windows, target_os = "linux")))]
mod unsupported;
#[cfg(not(any(windows, target_os = "linux")))]
use unsupported as sys;

/// The platform's name (`SafeFiles.name`).
pub const PLATFORM: &str = sys::NAME;

/// Outcome of the final atomic replacement of a destination (`Publication`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Publication {
    /// The destination now holds the new file, durably.
    Published,
    /// Nothing was replaced.
    NotPublished,
    /// The replacement happened but its directory entry could not be made durable.
    DurabilityUncertain,
}

pub const VOLUME_UNKNOWN: &str = "unknown";
pub const VOLUME_REMOVABLE: &str = "removable";
pub const VOLUME_REMOTE: &str = "remote";
pub const VOLUME_UNSUPPORTED: &str = "unsupported";
pub const ANCESTOR_MISSING: &str = "ancestor_missing";
pub const ANCESTOR_ATTRIBUTES_UNSUPPORTED: &str = "attributes_unsupported";

/// The Linux filesystems publication trusts. `overlay` is among them: a live session's home and
/// a container's root are overlayfs, which writes, syncs and renames files on its upper layer, a
/// local filesystem, so the data folder and the files published into it are as durable as that
/// layer.
pub const LOCAL_FILESYSTEMS: [&str; 4] = ["btrfs", "ext4", "overlay", "xfs"];
pub const REMOTE_FILESYSTEMS: [&str; 16] = [
    "9p",
    "afs",
    "beegfs",
    "ceph",
    "cifs",
    "davfs",
    "fuse.rclone",
    "fuse.sshfs",
    "glusterfs",
    "gpfs",
    "lustre",
    "nfs",
    "nfs4",
    "smb3",
    "smbfs",
    "virtiofs",
];

/// The line separators mountinfo text is split on: every Unicode line boundary, not only `\n`.
fn is_line_boundary(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// `\r\n` is one boundary and a final boundary adds no empty line.
pub(crate) fn py_splitlines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        if is_line_boundary(c) {
            lines.push(&text[start..index]);
            let mut end = index + c.len_utf8();
            if c == '\r' {
                if let Some(&(next, '\n')) = chars.peek() {
                    chars.next();
                    end = next + 1;
                }
            }
            start = end;
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// `\NNN` octal escapes become the character they name.
fn unescape_mount_field(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = String::with_capacity(value.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\'
            && index + 4 <= bytes.len()
            && bytes[index + 1..index + 4].iter().all(|digit| (b'0'..=b'7').contains(digit))
        {
            let code = u32::from(bytes[index + 1] - b'0') * 64
                + u32::from(bytes[index + 2] - b'0') * 8
                + u32::from(bytes[index + 3] - b'0');
            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
            index += 4;
        } else {
            let c = value[index..].chars().next().unwrap_or('\u{fffd}');
            out.push(c);
            index += c.len_utf8();
        }
    }
    out
}

/// The filesystem type of the mount containing an absolute resolved path. The longest matching
/// mount point wins; among equal ones the later line wins.
pub fn mount_filesystem_type(mountinfo: &str, resolved_path: &str) -> Option<String> {
    let mut best_length: isize = -1;
    let mut best_type = None;
    for line in py_splitlines(mountinfo) {
        let fields: Vec<&str> = line.split(' ').collect();
        let Some(separator) = fields.iter().skip(6).position(|field| *field == "-").map(|offset| offset + 6)
        else {
            continue;
        };
        let (Some(mount_point), Some(filesystem_type)) = (fields.get(4), fields.get(separator + 1)) else {
            continue;
        };
        let mount_point = unescape_mount_field(mount_point);
        let matches = if mount_point == "/" {
            resolved_path.starts_with('/')
        } else {
            resolved_path == mount_point
                || resolved_path.starts_with(&format!("{}/", mount_point.trim_end_matches('/')))
        };
        let length = isize::try_from(mount_point.chars().count()).unwrap_or(isize::MAX);
        if matches && length >= best_length {
            best_length = length;
            best_type = Some((*filesystem_type).to_owned());
        }
    }
    best_type
}

/// `None` admits a local journalling filesystem; otherwise the reason.
pub fn classify_filesystem(filesystem_type: Option<&str>) -> Option<&'static str> {
    match filesystem_type {
        None => Some(VOLUME_UNKNOWN),
        Some(name) if LOCAL_FILESYSTEMS.contains(&name) => None,
        Some(name) if REMOTE_FILESYSTEMS.contains(&name) => Some(VOLUME_REMOTE),
        Some(_) => Some(VOLUME_UNSUPPORTED),
    }
}

/// A file identity: `(st_dev, st_ino)` on Linux, `(volume serial, file index)` on Windows.
pub type Identity = (u64, u64);

/// `os.stat` identity: `(st_dev, st_ino)`, following links like `Path.stat()`.
pub fn stat_identity(path: &Path) -> std::io::Result<Identity> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = std::fs::metadata(path)?;
        Ok((metadata.dev(), metadata.ino()))
    }
    #[cfg(windows)]
    {
        let handle = winapi_util::Handle::from_path_any(path)?;
        let information = winapi_util::file::information(&handle)?;
        Ok((information.volume_serial_number(), information.file_index()))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = path;
        Err(std::io::Error::other("safe file operations are unsupported on this platform"))
    }
}

pub fn lexical_backup_target_supported(path: &Path) -> bool {
    sys::lexical_backup_target_supported(path)
}

pub fn lexical_export_target_supported(path: &Path) -> bool {
    sys::lexical_export_target_supported(path)
}

/// `None` when the volume is admitted, otherwise the reason.
pub fn volume_admission(path: &Path) -> Option<&'static str> {
    sys::volume_admission(path)
}

/// The filesystem type (`tmpfs`, `vfat`, ...) of the mount holding `path`'s folder, on Linux;
/// `None` elsewhere or when it can't be read. For telling a player which kind of drive was
/// refused, alongside [`volume_admission`].
pub fn volume_filesystem_type(path: &Path) -> Option<String> {
    sys::volume_filesystem_type(path)
}

/// The entry's own attributes (not a link's target), `None` when absent.
pub fn entry_attributes(path: &Path) -> std::io::Result<Option<u32>> {
    sys::entry_attributes(path)
}

pub fn attributes_supported(attributes: u32) -> bool {
    sys::attributes_supported(attributes)
}

pub fn attributes_are_link(attributes: u32) -> bool {
    sys::attributes_are_link(attributes)
}

/// `None` when every ancestor is admitted, otherwise the reason.
pub fn ancestors_admission(parent: &Path) -> std::io::Result<Option<&'static str>> {
    sys::ancestors_admission(parent)
}

/// Create a new private file, failing with `AlreadyExists` if present.
pub fn create_exclusive(path: &Path) -> std::io::Result<File> {
    sys::create_exclusive(path)
}

pub fn descriptor_identity(file: &File) -> std::io::Result<Identity> {
    sys::handle_identity(file)
}

/// A handle that denies other writers and deletion while held (Windows) or pins the identity
/// (Linux).
pub fn open_write_guard(path: &Path) -> std::io::Result<File> {
    sys::open_write_guard(path)
}

pub fn open_content_seal(path: &Path) -> std::io::Result<File> {
    sys::open_content_seal(path)
}

/// Names the final component itself, link or not.
pub fn open_identity_handle(path: &Path) -> std::io::Result<File> {
    sys::open_identity_handle(path)
}

pub fn open_cleanup_handle(path: &Path) -> std::io::Result<File> {
    sys::open_cleanup_handle(path)
}

pub fn handle_identity(file: &File) -> std::io::Result<Identity> {
    sys::handle_identity(file)
}

pub fn flush_handle(file: &File) -> bool {
    sys::flush_handle(file)
}

/// Release the handle.
pub fn close_handle(file: File) -> bool {
    drop(file);
    true
}

/// Delete the file the handle holds, only while `path` still names it.
pub fn delete_by_handle(file: &File, path: &Path) -> bool {
    sys::delete_by_handle(file, path)
}

/// Atomically replace `target` with `source` inside the pinned parent.
pub fn publish_replace(source: &Path, target: &Path, parent_identity: Identity) -> Publication {
    #[cfg(test)]
    if let Some(reported) = publication_fault::reported() {
        if reported == Publication::NotPublished {
            return reported;
        }
        assert_eq!(sys::publish_replace(source, target, parent_identity), Publication::Published);
        return reported;
    }
    sys::publish_replace(source, target, parent_identity)
}

/// Unit-test override of the publication step backups and exports share: on this
/// thread, refuse publication (`NotPublished`), or publish for real and then report `reported`.
#[cfg(test)]
pub(crate) mod publication_fault {
    use super::Publication;
    use std::cell::Cell;

    thread_local! {
        static REPORTED: Cell<Option<Publication>> = const { Cell::new(None) };
    }

    pub(crate) fn set(reported: Option<Publication>) {
        REPORTED.with(|cell| cell.set(reported));
    }

    pub(super) fn reported() -> Option<Publication> {
        REPORTED.with(Cell::get)
    }
}

/// Absolute and lexically normalised (`.` and `..` collapsed).
pub fn abspath(path: &Path) -> std::path::PathBuf {
    sys::abspath(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitlines_matches_python() {
        assert_eq!(py_splitlines("a\r\nb\rc\n"), ["a", "b", "c"]);
        assert_eq!(py_splitlines("a\n\nb"), ["a", "", "b"]);
        assert_eq!(py_splitlines("a\u{2028}b\u{85}c"), ["a", "b", "c"]);
        assert!(py_splitlines("").is_empty());
    }

    #[test]
    fn an_overlay_mount_is_a_local_filesystem() {
        // A live session's home and a container's root, with tmpfs and squashfs beside it.
        let mountinfo = [
            "25 1 0:22 / / rw,relatime - overlay overlay rw,lowerdir=/ro,upperdir=/rw/upper,workdir=/rw/work",
            "26 25 0:23 / /dev/shm rw - tmpfs tmpfs rw",
            "27 25 7:0 / /cdrom ro - squashfs /dev/loop0 ro",
        ]
        .join("\n");
        let mountinfo = mountinfo.as_str();
        let home = mount_filesystem_type(mountinfo, "/home/ubuntu/.local/share/com.pneuma-io.sylvia-gm");
        assert_eq!(home.as_deref(), Some("overlay"));
        assert_eq!(classify_filesystem(home.as_deref()), None);
        let shm = mount_filesystem_type(mountinfo, "/dev/shm/x");
        assert_eq!(classify_filesystem(shm.as_deref()), Some(VOLUME_UNSUPPORTED));
        let cdrom = mount_filesystem_type(mountinfo, "/cdrom/x");
        assert_eq!(classify_filesystem(cdrom.as_deref()), Some(VOLUME_UNSUPPORTED));
    }

    #[test]
    fn unescapes_octal_fields() {
        assert_eq!(unescape_mount_field("/my\\040disk"), "/my disk");
        assert_eq!(unescape_mount_field("/x\\04"), "/x\\04");
        assert_eq!(unescape_mount_field("/x\\0400"), "/x 0");
    }
}
