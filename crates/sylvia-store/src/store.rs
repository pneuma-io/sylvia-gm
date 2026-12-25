//! Opening and migrating the one live authority, and its lifecycle.
//!
//! The struct and its operation connections are in [`crate::authority_store`]. Every operation
//! opens a fresh connection and closes it afterwards, on the store thread
//! ([`crate::handle::StoreHandle`]), so connection settings, transactions and checkpoints never
//! carry over between operations.

use crate::authority_store::resolve;
pub use crate::authority_store::{AuthorityStore, CommitFault, Faults, StageFault};
use crate::error::{schema_identity, StoreError, StoreResult};
use crate::migrations::{
    apply_continuity_migration, apply_state_ownership_migration, migrate_legacy_campaigns,
    migrate_v4_participants,
};
use crate::owner_lock::{authority_lock_identity, OwnerLock};
use crate::rows::{stored_text, value_int};
use crate::schema::{
    self, apply_draft_lifecycle_migration, apply_effort_migration, apply_lifecycle_extension,
    apply_mechanics_choice_migration, apply_portable_recovery_extension, apply_reasoning_migration,
    execute_statements, insert_extension, record_migration, schema_identity_of, Known,
    CAMPAIGN_SCHEMA_VERSION, MIGRATION_5_NAME, PREDECESSOR_MIGRATION_5_SHA256,
    PRE_BUILDER_CHAT_SCHEMA_VERSION, PRE_CONTINUITY_SCHEMA_VERSION, PRE_DRAFT_LIFECYCLE_SCHEMA_VERSION,
    PRE_EFFORT_SCHEMA_VERSION, PRE_OWNERSHIP_CAMPAIGN_SCHEMA_VERSION, PRE_REASONING_SCHEMA_VERSION,
    SCHEMA_VERSION, SESSION_SCHEMA_VERSION, STATE_OWNERSHIP_SCHEMA_VERSION,
};
use crate::sql;
use crate::verify::{user_version, verify_exact_schema_identity};
use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::path::{Path, PathBuf};
use sylvia_base::CodedError;

/// WAL needs memory shared between connections, which a browser page's SQLite doesn't have. Its
/// database is in the page's memory, so its journal is too.
const JOURNAL_MODE: &str = if cfg!(target_family = "wasm") { "memory" } else { "wal" };

/// Run before migrations, under the ownership lock.
pub type BeforeMigration = Box<dyn FnOnce() -> Result<(), CodedError> + Send>;

impl AuthorityStore {
    /// Take the owner lock, run `before_migration`, then the startup migration chain. A damaged
    /// campaign refuses the open: for the tools and tests that open a profile to show that all of it
    /// is sound. Sylvia herself starts with [`Self::open_setting_damaged_aside`].
    pub fn open_for_application_owner(
        database_path: &Path,
        before_migration: Option<BeforeMigration>,
    ) -> StoreResult<Self> {
        let mut store = Self::open_setting_damaged_aside(database_path, before_migration)?;
        let set_aside = store.set_aside();
        match set_aside.campaigns().first() {
            Some(damaged) => {
                store.close();
                Err(StoreError::Coded(damaged.refusal.clone()))
            }
            None => Ok(store),
        }
    }

    /// The open Sylvia starts with: a damaged campaign is set aside ([`Self::set_aside`]) and the
    /// others open. Only the application owner calls this.
    pub fn open_setting_damaged_aside(
        database_path: &Path,
        before_migration: Option<BeforeMigration>,
    ) -> StoreResult<Self> {
        Self::open_for_application_owner_with_faults(database_path, before_migration, Faults::default())
    }

    /// [`Self::open_setting_damaged_aside`] with fault seams already set, so the startup
    /// migrations see them. For tests.
    #[doc(hidden)]
    pub fn open_for_application_owner_with_faults(
        database_path: &Path,
        before_migration: Option<BeforeMigration>,
        faults: Faults,
    ) -> StoreResult<Self> {
        let database_path = resolve(database_path);
        let owner_lock = OwnerLock::acquire(&authority_lock_identity(&database_path))?;
        let mut store = Self {
            database_path,
            owner_lock,
            created_new_database: false,
            closed: false,
            faults,
            tool_cache: std::sync::Arc::default(),
            session_schema_ready: std::sync::atomic::AtomicBool::new(false),
            damage: std::sync::Arc::default(),
        };
        // Startup admission stays under the ownership lock through migrations.
        if let Some(before_migration) = before_migration {
            before_migration()?;
        }
        store.migrate()?;
        // The migrations' own connection is not watched, and a page may hold another store's
        // reads.
        crate::display_changes::bump_campaign();
        Ok(store)
    }

    /// Finish a fresh profile's migrations before bundled packages make verified backups expensive.
    pub fn prepare_new_campaign_storage(&mut self) -> StoreResult<()> {
        if !self.created_new_database {
            return Ok(());
        }
        let connection = self.connect()?;
        let result = (|| -> StoreResult<()> {
            connection.execute_batch("BEGIN IMMEDIATE")?;
            self.ensure_campaign_schema(&connection)?;
            connection.execute_batch("COMMIT")?;
            Ok(())
        })();
        rollback_if_open(&connection);
        result?;
        self.created_new_database = false;
        Ok(())
    }

    /// Whether the current (schema 12) proof governs writes.
    pub fn campaign_schema_is_active(&self) -> StoreResult<bool> {
        let connection = self.connect()?;
        Ok(user_version(&connection)? == CAMPAIGN_SCHEMA_VERSION)
    }

    /// The startup chain. Old campaign schemas (5 to 11) advance to 12 here; a fresh database stops
    /// at schema 3, and schema 3 or 4 advance lazily.
    fn migrate(&mut self) -> StoreResult<()> {
        let exists = self.database_path.exists();
        if exists && std::fs::metadata(&self.database_path)?.len() == 0 {
            return Err(schema_identity("Authority schema identity is incomplete"));
        }
        if let Some(parent) = self.database_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // sqlite3.connect(path, isolation_level=None): read-write, create, default 5 s timeout.
        let connection = Connection::open_with_flags(
            &self.database_path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let result = self.migrate_steps(&connection, !exists);
        rollback_if_open(&connection);
        result.map_err(|error| StoreError::Coded(error.at_startup()))
    }

    fn migrate_steps(&mut self, connection: &Connection, new_database: bool) -> StoreResult<()> {
        connection.execute_batch("PRAGMA foreign_keys = ON")?;
        let mut version = user_version(connection)?;
        if version > CAMPAIGN_SCHEMA_VERSION {
            return Err(schema_identity("Authority schema identity is unsupported"));
        }
        if version == PRE_OWNERSHIP_CAMPAIGN_SCHEMA_VERSION {
            verify_exact_schema_identity(connection, Some(version))?;
            self.preserve_pre_migration_source(version)?;
            let live = schema_identity_of(connection)?;
            if &live != Known::W12Campaign.identity() && &live != Known::PurgeCampaign.identity() {
                self.upgrade_predecessor_campaign_schema(connection)?;
            }
            self.upgrade_w12_recovery_extension(connection)?;
            self.upgrade_state_ownership_schema(connection)?;
            version = STATE_OWNERSHIP_SCHEMA_VERSION;
        }
        if version == STATE_OWNERSHIP_SCHEMA_VERSION {
            verify_exact_schema_identity(connection, Some(version))?;
            self.preserve_pre_migration_source(version)?;
            self.upgrade_step(
                connection,
                version,
                PRE_BUILDER_CHAT_SCHEMA_VERSION,
                apply_mechanics_choice_migration,
            )?;
            version = PRE_BUILDER_CHAT_SCHEMA_VERSION;
        }
        if version == PRE_BUILDER_CHAT_SCHEMA_VERSION {
            verify_exact_schema_identity(connection, Some(version))?;
            self.preserve_pre_migration_source(version)?;
            self.upgrade_step(connection, version, PRE_CONTINUITY_SCHEMA_VERSION, |connection| {
                execute_statements(connection, sql::MIGRATION_8)
            })?;
            version = PRE_CONTINUITY_SCHEMA_VERSION;
        }
        if version == PRE_CONTINUITY_SCHEMA_VERSION {
            verify_exact_schema_identity(connection, Some(version))?;
            self.preserve_pre_migration_source(version)?;
            self.upgrade_step(
                connection,
                version,
                PRE_DRAFT_LIFECYCLE_SCHEMA_VERSION,
                apply_continuity_migration,
            )?;
            version = PRE_DRAFT_LIFECYCLE_SCHEMA_VERSION;
        }
        if version == PRE_DRAFT_LIFECYCLE_SCHEMA_VERSION {
            verify_exact_schema_identity(connection, Some(version))?;
            self.preserve_pre_migration_source(version)?;
            self.upgrade_step(
                connection,
                version,
                PRE_REASONING_SCHEMA_VERSION,
                apply_draft_lifecycle_migration,
            )?;
            version = PRE_REASONING_SCHEMA_VERSION;
        }
        if version == PRE_REASONING_SCHEMA_VERSION {
            verify_exact_schema_identity(connection, Some(version))?;
            self.preserve_pre_migration_source(version)?;
            connection.execute_batch("BEGIN IMMEDIATE")?;
            apply_reasoning_step(connection)?;
            self.before_migration_commit("reasoning")?;
            connection.execute_batch("COMMIT")?;
            version = PRE_EFFORT_SCHEMA_VERSION;
        }
        if version == PRE_EFFORT_SCHEMA_VERSION {
            verify_exact_schema_identity(connection, Some(version))?;
            self.preserve_pre_migration_source(version)?;
            connection.execute_batch("BEGIN IMMEDIATE")?;
            apply_effort_step(connection)?;
            self.before_migration_commit("effort")?;
            connection.execute_batch("COMMIT")?;
            version = CAMPAIGN_SCHEMA_VERSION;
        }
        if version == 0 {
            connection.execute_batch(&format!("BEGIN IMMEDIATE;\n{}", sql::MIGRATION_1))?;
            record_migration(connection, 1)?;
            connection.execute_batch("COMMIT")?;
            self.created_new_database = new_database;
            version = 1;
        }
        if version == 1 {
            connection.execute_batch(&format!("BEGIN IMMEDIATE;\n{}", sql::MIGRATION_2))?;
            record_migration(connection, 2)?;
            connection.execute_batch("COMMIT")?;
            version = 2;
        }
        if version == 2 {
            connection.execute_batch(&format!("BEGIN IMMEDIATE;\n{}", sql::MIGRATION_3))?;
            migrate_legacy_campaigns(connection)?;
            record_migration(connection, 3)?;
            connection.execute_batch("COMMIT")?;
            version = 3;
        }
        verify_exact_schema_identity(connection, Some(version))?;
        connection.execute("DELETE FROM package_read_leases", [])?;
        self.find_damaged_campaigns(connection, version)?;
        if version == CAMPAIGN_SCHEMA_VERSION {
            // Exclusive owner startup cannot inherit a live provider attempt.
            connection.execute(
                "UPDATE provider_private_records SET status = 'interrupted' WHERE status = 'partial'",
                [],
            )?;
        }
        let journal_mode: Option<Value> = connection
            .query_row(&format!("PRAGMA journal_mode = {JOURNAL_MODE}"), [], |row| row.get(0))
            .optional()?;
        match journal_mode {
            Some(mode) if schema::casefold_equals(&stored_text(&mode)?, JOURNAL_MODE) => Ok(()),
            _ => Err(schema_identity("Authority schema identity could not be verified")),
        }
    }

    /// Check everything saved and put to one side what fails on its own. The one place that
    /// decides it: start-up, and again when a check later finds damage.
    pub(crate) fn find_damaged_campaigns(&self, connection: &Connection, version: i64) -> StoreResult<()> {
        crate::stored::verify_integrity(connection)?;
        self.set_aside_only(crate::set_aside::damaged_campaigns(connection, version)?);
        Ok(())
    }

    /// One upgrade step from `from` to `to`: verify, apply in one transaction, record the
    /// migration, verify the result, commit.
    fn upgrade_step(
        &self,
        connection: &Connection,
        from: i64,
        to: i64,
        apply: impl FnOnce(&Connection) -> StoreResult<()>,
    ) -> StoreResult<()> {
        verify_exact_schema_identity(connection, Some(from))?;
        connection.execute_batch("BEGIN IMMEDIATE")?;
        apply(connection)?;
        record_migration(connection, to)?;
        verify_exact_schema_identity(connection, Some(to))?;
        connection.execute_batch("COMMIT")?;
        Ok(())
    }

    fn upgrade_predecessor_campaign_schema(&self, connection: &Connection) -> StoreResult<()> {
        let live = schema_identity_of(connection)?;
        if &live == Known::Campaign.identity() {
            return Ok(());
        }
        let predecessor: Vec<(i64, String, String)> = (1..=4)
            .map(schema::migration_row)
            .map(|(version, name, sha256)| (version, name.to_owned(), sha256.to_owned()))
            .chain(std::iter::once((
                5,
                MIGRATION_5_NAME.to_owned(),
                PREDECESSOR_MIGRATION_5_SHA256.to_owned(),
            )))
            .collect();
        let mut current = predecessor[..4].to_vec();
        let (version, name, sha256) = schema::migration_row(5);
        current.push((version, name.to_owned(), sha256.to_owned()));
        let rows: Vec<(i64, String, String)> = schema::all_rows(
            connection,
            "SELECT version, applied_name, sql_sha256 FROM schema_migrations ORDER BY version",
        )?
        .iter()
        .map(|row| {
            let version = value_int(&row[0])
                .ok_or_else(|| crate::error::value_error("invalid literal for int() with base 10"))?;
            Ok((version, stored_text(&row[1])?, stored_text(&row[2])?))
        })
        .collect::<StoreResult<_>>()?;
        connection.execute_batch("BEGIN IMMEDIATE")?;
        if &live == Known::PredecessorCampaign.identity() {
            if rows != predecessor {
                return Err(schema_identity("Predecessor campaign schema identity is not exact"));
            }
            execute_statements(connection, sql::CAMPAIGN_IDENTITY_DELTA)?;
            insert_extension(connection, &schema::campaign_identity_extension_row())?;
        } else if &live == Known::Probe01Campaign.identity() {
            if rows != predecessor && rows != current {
                return Err(schema_identity("Saved campaign migration identity does not match"));
            }
            let extension = schema::all_rows(
                connection,
                "SELECT extension_name, extension_sha256, predecessor_migration_name, \
                 predecessor_sql_sha256 FROM authority_schema_extensions",
            )?;
            let wanted = schema::campaign_identity_extension_row();
            let matches = extension.first().is_some_and(|row| {
                row.len() == 4
                    && row
                        .iter()
                        .zip(&wanted)
                        .all(|(value, text)| matches!(value, Value::Text(stored) if stored == text))
            });
            if !matches {
                return Err(schema_identity("Saved campaign extension identity does not match"));
            }
        } else {
            return Err(schema_identity("Predecessor campaign schema identity is not exact"));
        }
        apply_lifecycle_extension(connection)?;
        insert_extension(connection, &schema::lifecycle_extension_row())?;
        connection.execute_batch("COMMIT")?;
        Ok(())
    }

    fn upgrade_w12_recovery_extension(&self, connection: &Connection) -> StoreResult<()> {
        let live = schema_identity_of(connection)?;
        if &live == Known::W12Campaign.identity() || &live == Known::PurgeCampaign.identity() {
            return Ok(());
        }
        if &live != Known::Campaign.identity() {
            return Err(schema_identity("W12 predecessor campaign schema identity is not exact"));
        }
        connection.execute_batch("BEGIN IMMEDIATE")?;
        let rows = schema::all_rows(
            connection,
            "SELECT extension_name, extension_sha256, predecessor_migration_name, \
             predecessor_sql_sha256 FROM authority_schema_extensions \
             ORDER BY extension_name",
        )?;
        let wanted = schema::expected_campaign_extension_rows(false, false);
        let same = rows.len() == wanted.len()
            && rows.iter().zip(&wanted).all(|(row, expected)| {
                row.len() == 4
                    && row
                        .iter()
                        .zip(expected)
                        .all(|(value, text)| matches!(value, Value::Text(stored) if stored == text))
            });
        if !same {
            return Err(schema_identity("W12 predecessor extension identity is not exact"));
        }
        apply_portable_recovery_extension(connection)?;
        connection.execute_batch("COMMIT")?;
        Ok(())
    }

    fn upgrade_state_ownership_schema(&self, connection: &Connection) -> StoreResult<()> {
        self.upgrade_step(
            connection,
            PRE_OWNERSHIP_CAMPAIGN_SCHEMA_VERSION,
            STATE_OWNERSHIP_SCHEMA_VERSION,
            apply_state_ownership_migration,
        )
    }

    /// Additive migration 4 when the session surface is first used.
    pub fn ensure_session_schema(&self) -> StoreResult<()> {
        use std::sync::atomic::Ordering;
        // Checked once per open store: the version only moves forward, and only through here or
        // the startup chain.
        if self.session_schema_ready.load(Ordering::SeqCst) {
            return Ok(());
        }
        let connection = self.connect()?;
        let result = (|| -> StoreResult<()> {
            connection.execute_batch("BEGIN IMMEDIATE;")?;
            let version = user_version(&connection)?;
            // 5, 7, 8 and 9 are absent, so those versions are refused below.
            if matches!(
                version,
                SESSION_SCHEMA_VERSION
                    | STATE_OWNERSHIP_SCHEMA_VERSION
                    | PRE_REASONING_SCHEMA_VERSION
                    | PRE_EFFORT_SCHEMA_VERSION
                    | CAMPAIGN_SCHEMA_VERSION
            ) {
                connection.execute_batch("ROLLBACK")?;
                return Ok(());
            }
            if version != SCHEMA_VERSION {
                return Err(schema_identity("Session schema cannot migrate from this authority version"));
            }
            self.preserve_pre_migration_source(version)?;
            execute_statements(&connection, sql::MIGRATION_4)?;
            record_migration(&connection, 4)?;
            connection.execute_batch("COMMIT")?;
            Ok(())
        })();
        rollback_if_open(&connection);
        if result.is_ok() {
            self.session_schema_ready.store(true, Ordering::SeqCst);
        }
        result
    }

    /// Advance to schema 12 inside the caller's transaction.
    pub fn ensure_campaign_schema(&self, connection: &Connection) -> StoreResult<()> {
        let mut version = verify_exact_schema_identity(connection, None)?;
        if version == CAMPAIGN_SCHEMA_VERSION {
            return Ok(());
        }
        self.preserve_pre_migration_source(version)?;
        if version == PRE_REASONING_SCHEMA_VERSION {
            apply_reasoning_step(connection)?;
            version = PRE_EFFORT_SCHEMA_VERSION;
        }
        if version == PRE_EFFORT_SCHEMA_VERSION {
            apply_effort_step(connection)?;
            return self.before_migration_commit("effort");
        }
        if version == SCHEMA_VERSION {
            execute_statements(connection, sql::MIGRATION_4)?;
            record_migration(connection, 4)?;
            version = SESSION_SCHEMA_VERSION;
        }
        if version == SESSION_SCHEMA_VERSION {
            execute_statements(connection, &sql::migration_5())?;
            migrate_v4_participants(connection)?;
            insert_extension(connection, &schema::campaign_identity_extension_row())?;
            apply_lifecycle_extension(connection)?;
            insert_extension(connection, &schema::lifecycle_extension_row())?;
            record_migration(connection, 5)?;
            version = PRE_OWNERSHIP_CAMPAIGN_SCHEMA_VERSION;
        }
        if version == PRE_OWNERSHIP_CAMPAIGN_SCHEMA_VERSION {
            let mut live = schema_identity_of(connection)?;
            if &live == Known::Campaign.identity() {
                apply_portable_recovery_extension(connection)?;
                live = schema_identity_of(connection)?;
            }
            if &live != Known::W12Campaign.identity() && &live != Known::PurgeCampaign.identity() {
                return Err(schema_identity("State ownership migration predecessor is not exact"));
            }
            apply_state_ownership_migration(connection)?;
            record_migration(connection, 6)?;
            version = STATE_OWNERSHIP_SCHEMA_VERSION;
        }
        if version == STATE_OWNERSHIP_SCHEMA_VERSION {
            apply_mechanics_choice_migration(connection)?;
            record_migration(connection, 7)?;
            version = PRE_BUILDER_CHAT_SCHEMA_VERSION;
        }
        if version == PRE_BUILDER_CHAT_SCHEMA_VERSION {
            execute_statements(connection, sql::MIGRATION_8)?;
            record_migration(connection, 8)?;
            version = PRE_CONTINUITY_SCHEMA_VERSION;
        }
        if version == PRE_CONTINUITY_SCHEMA_VERSION {
            apply_continuity_migration(connection)?;
            record_migration(connection, 9)?;
            version = PRE_DRAFT_LIFECYCLE_SCHEMA_VERSION;
        }
        if version != PRE_DRAFT_LIFECYCLE_SCHEMA_VERSION {
            return Err(schema_identity("Draft lifecycle migration predecessor is invalid"));
        }
        apply_draft_lifecycle_migration(connection)?;
        record_migration(connection, 10)?;
        apply_reasoning_step(connection)?;
        apply_effort_step(connection)?;
        self.before_migration_commit("effort")
    }

    /// The `before_migration_commit` fault seam, at `stage`.
    fn before_migration_commit(&self, stage: &str) -> StoreResult<()> {
        match &self.faults.before_migration_commit {
            Some(fault) => fault(stage),
            None => Ok(()),
        }
    }

    pub fn pre_migration_source_path(&self, version: i64) -> PathBuf {
        let stem = self.database_path.file_stem().unwrap_or_default().to_string_lossy();
        self.database_path
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .join("migration-sources")
            .join(format!("{stem}.pre-migration-v{version}.sqlite3"))
    }

    /// One backup before material schema DDL.
    fn preserve_pre_migration_source(&self, version: i64) -> StoreResult<()> {
        let target = self.pre_migration_source_path(version);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        self.backup_database(&target).map(drop)
    }

    /// Durably publish one coherent online copy in the supported local envelope (Windows fixed
    /// disks, or Linux ext4, xfs, btrfs or overlay). The caller must manage the target directory
    /// exclusively for the whole call. Fails with `backup_<phase>_<reason>`. A damaged campaign is
    /// copied as it is, and the answer names each one in the copy.
    pub fn backup_database(&self, target: &Path) -> StoreResult<crate::set_aside::SetAside> {
        crate::backup::Backup::new(&self.database_path).run(target).map_err(StoreError::Backup)
    }
}

/// The reasoning migration (schema 11), in the caller's transaction.
fn apply_reasoning_step(connection: &Connection) -> StoreResult<()> {
    verify_exact_schema_identity(connection, Some(PRE_REASONING_SCHEMA_VERSION))?;
    apply_reasoning_migration(connection)?;
    record_migration(connection, 11)?;
    verify_exact_schema_identity(connection, Some(PRE_EFFORT_SCHEMA_VERSION))?;
    Ok(())
}

/// The effort migration (schema 12), in the caller's transaction.
fn apply_effort_step(connection: &Connection) -> StoreResult<()> {
    verify_exact_schema_identity(connection, Some(PRE_EFFORT_SCHEMA_VERSION))?;
    apply_effort_migration(connection)?;
    record_migration(connection, 12)?;
    verify_exact_schema_identity(connection, Some(CAMPAIGN_SCHEMA_VERSION))?;
    Ok(())
}

fn rollback_if_open(connection: &Connection) {
    if !connection.is_autocommit() {
        let _ = connection.execute_batch("ROLLBACK");
    }
}
