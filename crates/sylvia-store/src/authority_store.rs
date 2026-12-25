//! The [`AuthorityStore`] itself: its fields, the fault seams tests set, and the operation
//! connections every store family opens.
//!
//! Each family (`actions`, `sessions`, `packages`, ...) adds its operations in its own
//! `impl AuthorityStore` block. Opening and migrating the store is in [`crate::store`]. Keeping the
//! struct here, in a leaf, lets the families use it without depending on the open path, which
//! depends on them.

use crate::error::{StoreError, StoreResult};
use crate::owner_lock::OwnerLock;
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// `timeout=30.0` on every operation connection.
const BUSY_TIMEOUT: Duration = Duration::from_secs(30);

/// The only adapter that opens the live SQLite authority.
#[derive(Debug)]
pub struct AuthorityStore {
    pub(crate) database_path: PathBuf,
    pub(crate) owner_lock: OwnerLock,
    pub(crate) created_new_database: bool,
    pub(crate) closed: bool,
    pub(crate) faults: Faults,
    /// The package tool and runtime payload caches, shared with the store handle.
    pub(crate) tool_cache: std::sync::Arc<crate::tool_cache::ToolCache>,
    /// Set once [`Self::ensure_session_schema`] has found the session schema in place; the owner
    /// lock keeps any other writer from taking it back.
    pub(crate) session_schema_ready: std::sync::atomic::AtomicBool,
    /// The damaged campaigns this start put to one side ([`crate::set_aside`]).
    pub(crate) set_aside: std::sync::Mutex<std::sync::Arc<crate::set_aside::SetAside>>,
}

/// A fault seam that receives the stage it is called at.
pub type StageFault = Box<dyn Fn(&str) -> StoreResult<()> + Send>;

/// A fault run in place of a transaction's `COMMIT`, on its connection.
pub type CommitFault = Box<dyn Fn(&rusqlite::Connection) -> StoreResult<()> + Send>;

/// Deterministic fault seams: tests set one to make an operation fail between its writes and its
/// commit.
#[derive(Default)]
pub struct Faults {
    /// In `commit_action`.
    pub before_commit: Option<Box<dyn Fn() -> StoreResult<()> + Send>>,
    /// In `publish_package_archive`.
    pub before_package_publication: Option<Box<dyn Fn() -> StoreResult<()> + Send>>,
    /// In `commit_lifecycle_operation`.
    pub before_lifecycle_commit: Option<Box<dyn Fn() -> StoreResult<()> + Send>>,
    /// In `commit_lifecycle_operation`, after the commit: the lost acknowledgement.
    pub after_lifecycle_commit: Option<Box<dyn Fn() -> StoreResult<()> + Send>>,
    /// At each stage of a portable export.
    pub export_stage: Option<StageFault>,
    /// In `recover_campaign`.
    pub before_recovery_commit: Option<Box<dyn Fn() -> StoreResult<()> + Send>>,
    /// In `recover_campaign`, after the commit: the lost acknowledgement.
    pub after_recovery_commit: Option<Box<dyn Fn() -> StoreResult<()> + Send>>,
    /// In `swap_campaign`.
    pub before_repair_swap_commit: Option<Box<dyn Fn() -> StoreResult<()> + Send>>,
    /// In `swap_campaign`, after the commit: the lost acknowledgement.
    pub after_repair_swap_commit: Option<Box<dyn Fn() -> StoreResult<()> + Send>>,
    /// In `commit_package_activation`.
    pub before_activation_commit: Option<Box<dyn Fn() -> StoreResult<()> + Send>>,
    /// In place of `COMMIT` in `commit_package_activation`: a commit that raises, after it
    /// committed, rolled back or left the campaign changed.
    pub activation_commit: Option<CommitFault>,
    /// In `commit_package_activation`, after the commit: the lost acknowledgement.
    pub after_activation_commit: Option<Box<dyn Fn() -> StoreResult<()> + Send>>,
    /// After a migration step's writes and before its commit: `"reasoning"` (schema 11) and
    /// `"effort"` (schema 12), at startup and in `ensure_campaign_schema`. Startup faults need
    /// [`AuthorityStore::open_for_application_owner_with_faults`].
    pub before_migration_commit: Option<StageFault>,
}

impl std::fmt::Debug for Faults {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Faults")
            .field("before_commit", &self.before_commit.is_some())
            .field("before_package_publication", &self.before_package_publication.is_some())
            .field("before_lifecycle_commit", &self.before_lifecycle_commit.is_some())
            .field("after_lifecycle_commit", &self.after_lifecycle_commit.is_some())
            .field("export_stage", &self.export_stage.is_some())
            .field("before_recovery_commit", &self.before_recovery_commit.is_some())
            .field("after_recovery_commit", &self.after_recovery_commit.is_some())
            .field("before_repair_swap_commit", &self.before_repair_swap_commit.is_some())
            .field("after_repair_swap_commit", &self.after_repair_swap_commit.is_some())
            .field("before_activation_commit", &self.before_activation_commit.is_some())
            .field("activation_commit", &self.activation_commit.is_some())
            .field("after_activation_commit", &self.after_activation_commit.is_some())
            .field("before_migration_commit", &self.before_migration_commit.is_some())
            .finish()
    }
}

impl AuthorityStore {
    /// Set or clear the fault seams, for tests.
    #[doc(hidden)]
    pub fn set_faults(&mut self, faults: Faults) {
        self.faults = faults;
    }

    /// The owner's package tool caches ([`crate::tool_cache`]).
    pub fn tool_cache(&self) -> &crate::tool_cache::ToolCache {
        &self.tool_cache
    }

    /// Share the handle's tool caches with the store thread.
    pub(crate) fn share_tool_cache(&mut self, cache: std::sync::Arc<crate::tool_cache::ToolCache>) {
        self.tool_cache = cache;
    }

    /// The resolved database path.
    pub fn database_path(&self) -> &Path {
        &self.database_path
    }

    /// Whether this open created the database (cleared by [`Self::prepare_new_campaign_storage`]).
    pub fn created_new_database(&self) -> bool {
        self.created_new_database
    }

    /// A read-write operation connection with the store's connection settings, whose committed
    /// changes tell the player's page whether to read again (`crate::display_changes`).
    pub fn connect(&self) -> StoreResult<crate::display_changes::WatchedConnection> {
        if self.closed {
            return Err(StoreError::Other("SQLite authority store is closed".into()));
        }
        let connection = Connection::open_with_flags(
            &self.database_path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        connection.execute_batch("PRAGMA foreign_keys = ON")?;
        connection.execute_batch("PRAGMA synchronous = FULL")?;
        Ok(crate::display_changes::watch(connection)?)
    }

    /// Existing bytes, no persistent settings or side effects.
    pub fn connect_read_only(&self) -> StoreResult<Connection> {
        if self.closed {
            return Err(StoreError::Other("SQLite authority store is closed".into()));
        }
        let connection = Connection::open_with_flags(
            &self.database_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(BUSY_TIMEOUT)?;
        connection.execute_batch("PRAGMA foreign_keys = ON")?;
        connection.execute_batch("PRAGMA query_only = ON")?;
        Ok(connection)
    }

    /// Release the owner lock. Later operations are refused.
    pub fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.owner_lock.close();
    }
}

impl Drop for AuthorityStore {
    fn drop(&mut self) {
        self.close();
    }
}

/// Absolute, with the existing part's links resolved.
pub(crate) fn resolve(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    if let Ok(canonical) = std::fs::canonicalize(&absolute) {
        return strip_verbatim(canonical);
    }
    match (absolute.parent(), absolute.file_name()) {
        (Some(parent), Some(name)) => match std::fs::canonicalize(parent) {
            Ok(parent) => strip_verbatim(parent).join(name),
            Err(_) => absolute,
        },
        _ => absolute,
    }
}

/// Windows `canonicalize` returns `\\?\C:\...`; the stored and compared form is `C:\...`.
fn strip_verbatim(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        if rest.as_bytes().get(1) == Some(&b':') {
            return PathBuf::from(rest);
        }
        if let Some(unc) = rest.strip_prefix("UNC\\") {
            return PathBuf::from(format!(r"\\{unc}"));
        }
    }
    path
}
