//! Starting with a damaged campaign put to one side (`docs/design/campaign-repair.md` section 3,
//! "Sylvia refusing to start").
//!
//! The stored-content verifiers read the whole store, so one campaign's damage would refuse every
//! campaign. [`crate::damaged_campaigns`] finds the campaigns that fail them on their own, and
//! [`SetAside::hiding`] runs any verifier over the rest: for its length, a temporary view of each
//! table's own name leaves out the damaged campaigns' rows, and SQLite reads a temporary name before
//! a saved one. So the verifiers don't know about it, and one written later is covered too.
//!
//! Nothing here changes a saved row. The views and their tables are in the connection's temporary
//! database and go when the check ends.

use crate::error::{StoreError, StoreResult};
use crate::rows::{named_rows, stored_text};
use rusqlite::types::{ToSqlOutput, Value};
use rusqlite::{Connection, ErrorCode, OptionalExtension};
use std::sync::{Arc, Mutex, PoisonError};
use sylvia_base::CodedError;

/// An installed package by its exact identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DamagedPackage {
    pub package_id: String,
    pub version: String,
    pub sha256: String,
    /// Its name as far as one is saved, or its id.
    pub label: String,
}

/// A campaign that isn't opened because its saved data fails the verifiers.
#[derive(Debug, Clone, PartialEq)]
pub struct DamagedCampaign {
    pub campaign_id: String,
    /// The damaged packages it uses. When there are any, they are the damage: installing the same
    /// packages again puts it right.
    pub packages: Vec<DamagedPackage>,
}

/// What the verifiers leave out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SetAside {
    pub(crate) campaigns: Vec<DamagedCampaign>,
    pub(crate) packages: Vec<DamagedPackage>,
    pub(crate) hidden: Hidden,
    /// What the check of the whole store refused, when anything is damaged.
    pub(crate) refusal: Option<CodedError>,
}

/// The rows out of sight: campaigns by id, packages by id, version and hash, and imports by
/// install id, each as it is saved. With any of them go the strays, rows whose own session, lock or
/// import is gone; `strays` is for when they are all there is.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Hidden {
    pub(crate) campaigns: Vec<Value>,
    pub(crate) packages: Vec<[Value; 3]>,
    pub(crate) installs: Vec<Value>,
    pub(crate) strays: bool,
}

impl SetAside {
    pub fn is_empty(&self) -> bool {
        self.hidden.is_empty()
    }

    pub fn campaigns(&self) -> &[DamagedCampaign] {
        &self.campaigns
    }

    pub fn campaign(&self, campaign_id: &str) -> Option<&DamagedCampaign> {
        self.campaigns.iter().find(|damaged| damaged.campaign_id == campaign_id)
    }

    /// The damaged packages, and the missing ones a campaign set aside uses.
    pub fn packages(&self) -> &[DamagedPackage] {
        &self.packages
    }

    /// The same without `campaign_id`, whose rows are checked again from here on.
    #[must_use]
    pub(crate) fn without(&self, campaign_id: &str) -> Self {
        let mut rest = self.clone();
        rest.campaigns.retain(|damaged| damaged.campaign_id != campaign_id);
        rest.hidden.campaigns.retain(|id| *id != Value::Text(campaign_id.to_owned()));
        if (Hidden { strays: false, ..rest.hidden.clone() }).is_empty() {
            // The last deletion takes the strays with it ([`delete_strays`]).
            return Self::default();
        }
        rest
    }

    /// Run `check` on a connection that shows none of the rows set aside. `check` only reads.
    pub(crate) fn hiding<T>(
        &self,
        connection: &Connection,
        check: impl FnOnce(&Connection) -> StoreResult<T>,
    ) -> StoreResult<T> {
        self.hidden.hiding(connection, check)
    }

    /// Run `write`, which may change saved rows, with every row still in sight and only
    /// [`foreign_keys_hold`] and [`integrity_holds`] passing over the ones set aside.
    pub(crate) fn marking<T>(
        &self,
        connection: &Connection,
        write: impl FnOnce(&Connection) -> StoreResult<T>,
    ) -> StoreResult<T> {
        if self.is_empty() {
            return write(connection);
        }
        self.hidden.create_tables(connection)?;
        let written = write(connection);
        drop_tables(connection)?;
        written
    }
}

/// What is set aside, shared by the store and its handle.
pub(crate) type Shared = Arc<Mutex<Arc<SetAside>>>;

/// What `shared` holds now.
pub(crate) fn current(shared: &Shared) -> Arc<SetAside> {
    Arc::clone(&shared.lock().unwrap_or_else(PoisonError::into_inner))
}

const IS_HIDDEN_CAMPAIGN: &str = "campaign_id IN (SELECT campaign_id FROM temp.hidden_campaigns)";

/// A candidate of an import set aside, or one that holds a package set aside.
const IS_HIDDEN_CANDIDATE: &str = "(install_id IN (SELECT install_id FROM temp.hidden_installs) \
     OR install_id NOT IN (SELECT install_id FROM main.package_staging) \
     OR candidate_id IN (SELECT held.candidate_id FROM main.package_candidate_memberships AS held \
     JOIN temp.hidden_packages AS hidden ON hidden.package_id = held.package_id \
     AND hidden.version = held.version AND hidden.sha256 = held.content_sha256))";

/// The condition under which a row of `table` belongs to something set aside, or `None` for a
/// table no campaign, package or import owns.
fn hidden_rows(table: &str, has_campaign_id: bool) -> Option<String> {
    let package = |sha256: &str| {
        format!(
            "EXISTS (SELECT 1 FROM temp.hidden_packages AS hidden \
             WHERE hidden.package_id = \"{table}\".package_id AND hidden.version = \"{table}\".version \
             AND hidden.sha256 = \"{table}\".{sha256})"
        )
    };
    Some(match table {
        "agent_session_messages" => {
            format!("session_id NOT IN (SELECT session_id FROM main.agent_sessions WHERE ({IS_HIDDEN_CAMPAIGN}) IS NOT TRUE)")
        }
        "provider_private_records" => format!(
            "agent_session_id NOT IN (SELECT session_id FROM main.agent_sessions WHERE ({IS_HIDDEN_CAMPAIGN}) IS NOT TRUE)"
        ),
        "campaign_lock_memberships" => {
            format!("lock_id NOT IN (SELECT lock_id FROM main.campaign_locks WHERE ({IS_HIDDEN_CAMPAIGN}) IS NOT TRUE)")
        }
        // An adaptation belongs to the campaigns that play the character it made, and to the one
        // the character came from only when none does.
        "participant_adaptations" => format!(
            "operation_id NOT IN (SELECT adaptation_id FROM main.participants \
             WHERE adaptation_id IS NOT NULL AND ({IS_HIDDEN_CAMPAIGN}) IS NOT TRUE) \
             AND (source_campaign_id IN (SELECT campaign_id FROM temp.hidden_campaigns) \
             OR operation_id IN (SELECT adaptation_id FROM main.participants WHERE {IS_HIDDEN_CAMPAIGN}))"
        ),
        "packages" | "package_dependencies" => package("sha256"),
        "package_manifests"
        | "package_manifest_files"
        | "package_exact_dependencies"
        | "package_capabilities"
        | "package_tools"
        | "package_prompt_fragments"
        | "package_ui_surfaces"
        | "package_participant_artifacts" => package("content_sha256"),
        "package_candidates" => IS_HIDDEN_CANDIDATE.to_owned(),
        "package_candidate_memberships" => format!(
            "candidate_id NOT IN (SELECT candidate_id FROM main.package_candidates WHERE ({IS_HIDDEN_CANDIDATE}) IS NOT TRUE)"
        ),
        "package_staging" | "package_staging_chunks" => format!(
            "install_id IN (SELECT install_id FROM temp.hidden_installs) \
             OR install_id NOT IN (SELECT install_id FROM main.package_staging) OR install_id IN \
             (SELECT install_id FROM main.package_candidates WHERE {IS_HIDDEN_CANDIDATE})"
        ),
        // With a package set aside, only the files the others name are left.
        "package_blobs" | "package_blob_chunks" => "EXISTS (SELECT 1 FROM temp.hidden_packages) \
             AND blob_sha256 NOT IN (SELECT named.blob_sha256 FROM main.package_manifest_files AS named \
             WHERE NOT EXISTS (SELECT 1 FROM temp.hidden_packages AS hidden \
             WHERE hidden.package_id = named.package_id AND hidden.version = named.version \
             AND hidden.sha256 = named.content_sha256))"
            .to_owned(),
        _ if has_campaign_id => IS_HIDDEN_CAMPAIGN.to_owned(),
        _ => return None,
    })
}

/// Each saved table that can hold a row set aside, with that condition.
fn conditions(connection: &Connection) -> StoreResult<Vec<(String, String)>> {
    let tables = named_rows(
        connection,
        "SELECT saved.name, EXISTS (SELECT 1 FROM pragma_table_info(saved.name, 'main') \
         WHERE name = 'campaign_id') FROM main.sqlite_master AS saved \
         WHERE saved.type = 'table' ORDER BY saved.name",
        &[],
    )?
    .1;
    let mut found = Vec::new();
    for row in tables {
        let table = stored_text(&row[0])?;
        if let Some(condition) = hidden_rows(&table, row[1] == Value::Integer(1)) {
            found.push((table, condition));
        }
    }
    // An old profile lacks some of the tables the conditions read; nothing in it needs those.
    let has = |name: &str| found.iter().any(|(table, _)| table == name);
    let missing: Vec<&str> =
        ["participants", "package_candidates", "package_staging", "package_manifest_files", "agent_sessions"]
            .into_iter()
            .filter(|name| !has(name))
            .collect();
    found.retain(|(_, condition)| !missing.iter().any(|name| condition.contains(&format!("main.{name}"))));
    Ok(found)
}

fn drop_tables(connection: &Connection) -> StoreResult<()> {
    Ok(connection.execute_batch(
        "DROP TABLE IF EXISTS temp.hidden_campaigns; DROP TABLE IF EXISTS temp.hidden_packages; \
         DROP TABLE IF EXISTS temp.hidden_installs;",
    )?)
}

impl Hidden {
    fn is_empty(&self) -> bool {
        self.campaigns.is_empty() && self.packages.is_empty() && self.installs.is_empty() && !self.strays
    }

    fn create_tables(&self, connection: &Connection) -> StoreResult<()> {
        drop_tables(connection)?;
        connection.execute_batch(
            "CREATE TEMP TABLE hidden_campaigns (campaign_id PRIMARY KEY); \
             CREATE TEMP TABLE hidden_packages (package_id, version, sha256, \
             PRIMARY KEY (package_id, version, sha256)); \
             CREATE TEMP TABLE hidden_installs (install_id PRIMARY KEY);",
        )?;
        for id in &self.campaigns {
            connection.execute("INSERT INTO temp.hidden_campaigns VALUES (?)", [id])?;
        }
        for identity in &self.packages {
            connection.execute(
                "INSERT INTO temp.hidden_packages VALUES (?, ?, ?)",
                rusqlite::params_from_iter(identity),
            )?;
        }
        for id in &self.installs {
            connection.execute("INSERT INTO temp.hidden_installs VALUES (?)", [id])?;
        }
        Ok(())
    }

    pub(crate) fn hiding<T>(
        &self,
        connection: &Connection,
        check: impl FnOnce(&Connection) -> StoreResult<T>,
    ) -> StoreResult<T> {
        if self.is_empty() {
            return check(connection);
        }
        let conditions = conditions(connection)?;
        // A connection told not to write refuses temporary names too.
        let query_only: bool = connection.query_row("PRAGMA query_only", [], |row| row.get(0))?;
        connection.execute_batch("PRAGMA query_only = OFF")?;
        self.create_tables(connection)?;
        let checked = (|| {
            for (table, condition) in &conditions {
                // A view has no `rowid` of its own, and some checks read or order by it.
                connection.execute_batch(&format!(
                    "CREATE TEMP VIEW \"{table}\" AS SELECT *, rowid AS rowid FROM main.\"{table}\" \
                     WHERE ({condition}) IS NOT TRUE"
                ))?;
            }
            check(connection)
        })();
        for (table, _) in &conditions {
            connection.execute_batch(&format!("DROP VIEW IF EXISTS temp.\"{table}\""))?;
        }
        drop_tables(connection)?;
        connection.execute_batch(&format!("PRAGMA query_only = {}", i32::from(query_only)))?;
        checked
    }
}

/// Delete the strays: messages and private records whose session is gone, packages of a lock that is
/// gone, and what is left of an import that is gone. While another campaign is damaged they may be
/// what is left of it.
pub(crate) fn delete_strays(connection: &Connection) -> StoreResult<()> {
    Ok(connection.execute_batch(
        "DELETE FROM agent_session_messages WHERE session_id NOT IN (SELECT session_id FROM agent_sessions); \
         DELETE FROM provider_private_records \
         WHERE agent_session_id NOT IN (SELECT session_id FROM agent_sessions); \
         DELETE FROM campaign_lock_memberships WHERE lock_id NOT IN (SELECT lock_id FROM campaign_locks); \
         DELETE FROM package_candidates WHERE install_id NOT IN (SELECT install_id FROM package_staging); \
         DELETE FROM package_candidate_memberships \
         WHERE candidate_id NOT IN (SELECT candidate_id FROM package_candidates); \
         DELETE FROM package_staging_chunks \
         WHERE install_id NOT IN (SELECT install_id FROM package_staging);",
    )?)
}

/// Whether rows are set aside on this connection now.
fn is_hiding(connection: &Connection) -> StoreResult<bool> {
    Ok(connection
        .query_row("SELECT 1 FROM sqlite_temp_master WHERE name = 'hidden_campaigns'", [], |_| Ok(()))
        .optional()?
        .is_some())
}

/// The tables with a row that breaks a `CHECK` of its own, by SQLite's `integrity_check`; `None`
/// when it finds anything else, which is damage to the file and never one campaign's.
pub(crate) fn tables_breaking_checks(connection: &Connection) -> StoreResult<Option<Vec<String>>> {
    // One line per row, and by default only the first hundred.
    let found = named_rows(connection, &format!("PRAGMA integrity_check({})", i32::MAX), &[])?.1;
    let mut tables = Vec::new();
    for line in &found {
        let line = stored_text(&line[0])?;
        if found.len() == 1 && sylvia_base::text::casefold(&line) == "ok" {
            break;
        }
        let Some(table) = line.strip_prefix("CHECK constraint failed in ") else { return Ok(None) };
        if !tables.iter().any(|known| known == table) {
            tables.push(table.to_owned());
        }
    }
    Ok(Some(tables))
}

/// `PRAGMA integrity_check` over what is in sight. It names only the table of a row that breaks a
/// `CHECK`, so the rows in sight of that table are tried against it again.
pub(crate) fn integrity_holds(connection: &Connection) -> StoreResult<bool> {
    let Some(tables) = tables_breaking_checks(connection)? else { return Ok(false) };
    if tables.is_empty() {
        return Ok(true);
    }
    if !is_hiding(connection)? {
        return Ok(false);
    }
    let conditions = conditions(connection)?;
    for table in &tables {
        let Some((_, condition)) = conditions.iter().find(|(name, _)| name == table) else {
            return Ok(false);
        };
        if !rows_in_sight_hold(connection, table, condition)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether the rows of `table` that aren't set aside can be saved into an empty table like it.
fn rows_in_sight_hold(connection: &Connection, table: &str, condition: &str) -> StoreResult<bool> {
    let empty = Connection::open_in_memory()?;
    empty.execute_batch("PRAGMA foreign_keys = OFF")?;
    let create: String = connection.query_row(
        "SELECT sql FROM main.sqlite_master WHERE type = 'table' AND name = ?",
        [table],
        |row| row.get(0),
    )?;
    empty.execute_batch(&create)?;
    let mut saved =
        connection.prepare(&format!("SELECT * FROM main.\"{table}\" WHERE ({condition}) IS NOT TRUE"))?;
    let width = saved.column_count();
    let mut insert =
        empty.prepare(&format!("INSERT INTO \"{table}\" VALUES ({})", vec!["?"; width].join(", ")))?;
    let mut rows = saved.query([])?;
    while let Some(row) = rows.next()? {
        let values = (0..width)
            .map(|index| Ok(ToSqlOutput::Borrowed(row.get_ref(index)?)))
            .collect::<Result<Vec<_>, rusqlite::Error>>()?;
        match insert.execute(rusqlite::params_from_iter(values)) {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(failure, _))
                if failure.code == ErrorCode::ConstraintViolation =>
            {
                return Ok(false);
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(true)
}

/// `PRAGMA foreign_key_check` over what is in sight. The pragma reads the saved tables, views or
/// not, so a violation inside a row set aside is passed over here.
pub(crate) fn foreign_keys_hold(connection: &Connection) -> StoreResult<bool> {
    if !is_hiding(connection)? {
        return Ok(connection.query_row("PRAGMA foreign_key_check", [], |_| Ok(())).optional()?.is_none());
    }
    let conditions = conditions(connection)?;
    for violation in named_rows(connection, "PRAGMA main.foreign_key_check", &[])?.1 {
        let table = stored_text(&violation[0])?;
        let Some((_, condition)) = conditions.iter().find(|(name, _)| *name == table) else {
            return Ok(false);
        };
        let query = format!("SELECT 1 FROM main.\"{table}\" WHERE rowid = ? AND ({condition})");
        if connection.query_row(&query, [&violation[1]], |_| Ok(())).optional()?.is_none() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether a verifier failed because of what is saved, rather than because the check couldn't
/// run: a full disk or a busy file says nothing about a campaign.
pub(crate) fn is_damage(error: &StoreError) -> bool {
    match error {
        StoreError::Coded(_) | StoreError::Other(_) => true,
        StoreError::Backup(_) => false,
        StoreError::Sqlite(rusqlite::Error::SqliteFailure(failure, _)) => matches!(
            failure.code,
            ErrorCode::Unknown | ErrorCode::ConstraintViolation | ErrorCode::TypeMismatch | ErrorCode::TooBig
        ),
        StoreError::Sqlite(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authority_store::AuthorityStore;

    /// Tables whose rows belong to no campaign, package or import: every whole-store check reads all
    /// of them, whatever is set aside.
    const OWNED_BY_NOBODY: &[&str] = &[
        "authority_schema_extensions",
        "package_read_leases",
        "package_recovery_roots",
        "schema_migrations",
        "standalone_builder_chat_messages",
        "standalone_builder_chats",
    ];

    /// Each saved table is either hidden with its campaign or package, or named above: a table added
    /// later without a decision would let one campaign's damage in it refuse the start again.
    #[test]
    fn every_saved_table_has_an_owner_or_is_named_as_shared() {
        let folder = std::env::temp_dir().join(format!("sylvia-set-aside-tables-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut store =
            AuthorityStore::open_for_application_owner(&folder.join("authority.sqlite3"), None).unwrap();
        store.prepare_new_campaign_storage().unwrap();
        let connection = store.connect().unwrap();
        let hidden: Vec<String> =
            conditions(&connection).unwrap().into_iter().map(|(table, _)| table).collect();
        let tables = named_rows(
            &connection,
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
            &[],
        )
        .unwrap()
        .1;
        let shared: Vec<String> = tables
            .iter()
            .map(|row| stored_text(&row[0]).unwrap())
            .filter(|table| !hidden.contains(table))
            .collect();
        assert_eq!(shared, OWNED_BY_NOBODY);
        // With something set aside, every table still answers what a saved one does.
        let nothing_real =
            Hidden { campaigns: vec![Value::Text("campaign-none".to_owned())], ..Hidden::default() };
        nothing_real
            .hiding(&connection, |connection| {
                for table in &hidden {
                    named_rows(connection, &format!("SELECT *, rowid FROM \"{table}\" ORDER BY rowid"), &[])?;
                }
                Ok(())
            })
            .unwrap();
        drop(connection);
        store.close();
        let _ = std::fs::remove_dir_all(&folder);
    }
}
