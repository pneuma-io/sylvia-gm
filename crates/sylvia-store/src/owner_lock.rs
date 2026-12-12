//! The cross-process lock held for an owner's lifetime.
//!
//! The owner opens `<identity>.owner.lock` for appending, writes `0` into an empty file and takes a
//! non-blocking exclusive lock with `File::try_lock`: `flock(LOCK_EX | LOCK_NB)` on Linux and
//! `LockFileEx` over the whole file on Windows. 0.4.1 locked byte 0 on Windows, inside that range,
//! so an older owner and this one exclude each other on both platforms.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use sylvia_base::CodedError;

/// Shared by authority startup and application-update recovery.
pub fn authority_lock_identity(database_path: &Path) -> PathBuf {
    let mut name = database_path.file_name().unwrap_or_default().to_os_string();
    name.push(".authority-owner");
    database_path.with_file_name(name)
}

/// The message `OwnerConflict` carries; the owner reports it with code `command_rejected`.
pub const OWNER_CONFLICT_MESSAGE: &str = "The Sylvia GM SQLite authority already has a live owner";

/// `DatabaseOwnerLock`: held until [`OwnerLock::close`] or drop.
#[derive(Debug)]
pub struct OwnerLock {
    path: PathBuf,
    file: Option<File>,
}

impl OwnerLock {
    /// Take the lock for `identity` (its file is `<identity>.owner.lock`).
    ///
    /// A held lock is refused as `OwnerConflict`; I/O failures before the lock attempt surface as
    /// I/O errors.
    pub fn acquire(identity: &Path) -> Result<Self, OwnerLockError> {
        let mut name = identity.file_name().unwrap_or_default().to_os_string();
        name.push(".owner.lock");
        let path = identity.with_file_name(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(OwnerLockError::Io)?;
        }
        // Read, append, create.
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(&path)
            .map_err(OwnerLockError::Io)?;
        let end = file.seek(SeekFrom::End(0)).map_err(OwnerLockError::Io)?;
        if end == 0 {
            file.write_all(b"0").map_err(OwnerLockError::Io)?;
            file.flush().map_err(OwnerLockError::Io)?;
        }
        file.seek(SeekFrom::Start(0)).map_err(OwnerLockError::Io)?;
        match file.try_lock() {
            Ok(()) => Ok(Self { path, file: Some(file) }),
            // Every failure of the lock call is a conflict.
            Err(TryLockError::WouldBlock | TryLockError::Error(_)) => Err(OwnerLockError::Conflict(
                crate::error::authority_coded("OwnerConflict", OWNER_CONFLICT_MESSAGE),
            )),
        }
    }

    /// The lock file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Release the lock and close the file. Idempotent.
    pub fn close(&mut self) {
        if let Some(file) = self.file.take() {
            let _ = file.unlock();
        }
    }
}

impl Drop for OwnerLock {
    fn drop(&mut self) {
        self.close();
    }
}

/// Why the lock was not taken.
#[derive(Debug, thiserror::Error)]
pub enum OwnerLockError {
    /// Another owner holds it (`OwnerConflict`).
    #[error("{0}")]
    Conflict(CodedError),
    /// The lock file could not be created or opened.
    #[error("{0}")]
    Io(std::io::Error),
}

impl From<OwnerLockError> for crate::error::StoreError {
    fn from(error: OwnerLockError) -> Self {
        match error {
            OwnerLockError::Conflict(error) => Self::Coded(error),
            OwnerLockError::Io(error) => Self::Other(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_and_file_names_match_python() {
        let identity = authority_lock_identity(Path::new("data/authority.sqlite3"));
        assert_eq!(identity, Path::new("data/authority.sqlite3.authority-owner"));
    }

    #[test]
    fn a_second_owner_is_refused_until_the_first_closes() {
        let folder = std::env::temp_dir().join(format!("sylvia-store-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let identity = authority_lock_identity(&folder.join("authority.sqlite3"));
        let mut first = OwnerLock::acquire(&identity).expect("first owner locks");
        assert_eq!(first.path(), folder.join("authority.sqlite3.authority-owner.owner.lock"));
        match OwnerLock::acquire(&identity) {
            Err(OwnerLockError::Conflict(error)) => {
                assert_eq!(error.code, "command_rejected");
                assert_eq!(error.message, OWNER_CONFLICT_MESSAGE);
                assert_eq!(error.error_type, Some("OwnerConflict"));
            }
            other => panic!("second owner was not refused: {other:?}"),
        }
        first.close();
        let second = OwnerLock::acquire(&identity).expect("lock is free after close");
        let path = second.path().to_path_buf();
        // On Windows the held range cannot be read through another handle, so read it after
        // release.
        drop(second);
        assert_eq!(std::fs::read(path).unwrap(), b"0");
        let _ = std::fs::remove_dir_all(&folder);
    }
}
