//! Starting with a damaged campaign put to one side (`docs/design/campaign-repair.md` section 3,
//! "Sylvia refusing to start").
//!
//! The stored-content verifiers read the whole store, so one campaign's damage would refuse every
//! campaign. [`check`] finds the campaigns that fail them on their own, and [`SetAside::hiding`]
//! runs any verifier over the rest: for its length, a temporary view of each table's own name
//! leaves out the damaged campaigns' rows, and SQLite reads a temporary name before a saved one.
//! So the verifiers don't know about it, and one written later is covered too.
//!
//! Damage outside every campaign is only put to one side when something smaller than the store
//! holds it: an installed package, with every campaign that uses it, or an import that nothing
//! uses. Anything else refuses the start, as before.
//!
//! Nothing here changes a saved row. The views and their tables are in the connection's temporary
//! database and go when the check ends.

use crate::authority_store::AuthorityStore;
use crate::error::{StoreError, StoreResult};
use crate::rows::{named_rows, stored_text};
use rusqlite::types::Value;
use rusqlite::{Connection, ErrorCode, OptionalExtension};
use std::sync::atomic::{AtomicU64, Ordering};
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
    /// What the verifiers refused, as a start that refused would have reported it. For the
    /// diagnostics and a repair, never for the card.
    pub refusal: CodedError,
    /// The damaged packages it uses. When there are any, they are the damage: installing the same
    /// packages again puts it right.
    pub packages: Vec<DamagedPackage>,
}

/// What the verifiers leave out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SetAside {
    campaigns: Vec<DamagedCampaign>,
    packages: Vec<DamagedPackage>,
    hidden: Hidden,
}

/// The rows out of sight: campaigns by id, packages by id, version and hash, and imports by
/// install id, each as it is saved.
#[derive(Debug, Clone, Default, PartialEq)]
struct Hidden {
    campaigns: Vec<Value>,
    packages: Vec<[Value; 3]>,
    installs: Vec<Value>,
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
    /// [`foreign_keys_hold`] passing over the ones set aside.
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

/// What a running owner knows of damage: the campaigns put to one side, and how often store work
/// has failed the way damaged data makes it fail since ([`DamageWatch::met`]).
#[derive(Debug, Default)]
pub struct DamageWatch {
    set_aside: Mutex<Arc<SetAside>>,
    met: AtomicU64,
    meeting: tokio::sync::Notify,
}

impl DamageWatch {
    /// The damaged campaigns put to one side.
    pub fn set_aside(&self) -> Arc<SetAside> {
        Arc::clone(&self.set_aside.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// How many times store work has failed on what looks like damaged data. When it grows, what is
    /// damaged is decided again ([`AuthorityStore::check_saved_data_again`]).
    pub fn met(&self) -> u64 {
        self.met.load(Ordering::SeqCst)
    }

    /// Wait until [`Self::met`] grows.
    pub async fn meeting(&self) {
        self.meeting.notified().await;
    }

    pub(crate) fn meet<T>(&self, result: &StoreResult<T>) {
        if result.as_ref().is_err_and(looks_like_damage) {
            self.meet_now();
        }
    }

    pub(crate) fn meet_now(&self) {
        self.met.fetch_add(1, Ordering::SeqCst);
        self.meeting.notify_one();
    }
}

/// Whether a failure outside a verifier is the kind saved damage causes. A command the player may
/// not give is refused with a code of its own, which says nothing about what is saved.
fn looks_like_damage(error: &StoreError) -> bool {
    match error {
        StoreError::Coded(coded) => {
            error.is_schema_identity()
                || coded.record.is_some()
                || coded.error_type == Some("JSONDecodeError")
                // A saved number that isn't one.
                || coded.message.starts_with("invalid literal for int()")
        }
        other => is_damage(other),
    }
}

impl AuthorityStore {
    /// The damaged campaigns put to one side.
    pub fn set_aside(&self) -> Arc<SetAside> {
        self.damage.set_aside()
    }

    /// The watch the store's handle shares.
    pub(crate) fn damage_watch(&self) -> Arc<DamageWatch> {
        Arc::clone(&self.damage)
    }

    /// The saved campaign `campaign_id` was replaced or deleted whole, so it is damaged no longer.
    pub(crate) fn no_longer_damaged(&self, campaign_id: &str) {
        self.set_aside_only(self.set_aside().without(campaign_id));
    }

    pub(crate) fn set_aside_only(&self, found: SetAside) {
        *self.damage.set_aside.lock().unwrap_or_else(PoisonError::into_inner) = Arc::new(found);
    }

    /// Decide again what is damaged, after a check met damage while Sylvia was running or a damaged
    /// package was installed again.
    pub fn check_saved_data_again(&self) -> StoreResult<Arc<SetAside>> {
        let connection = self.connect()?;
        connection.execute_batch("BEGIN IMMEDIATE")?;
        let version = crate::verify::user_version(&connection)?;
        let decided = self.find_damaged_campaigns(&connection, version);
        // Nothing was written.
        let _ = connection.execute_batch("ROLLBACK");
        decided.map(|()| self.set_aside())
    }

    /// The set-aside campaign `session_id` is a session of.
    pub fn set_aside_campaign_of_session(&self, session_id: &str) -> StoreResult<Option<String>> {
        let set_aside = self.set_aside();
        if set_aside.campaigns().is_empty() {
            return Ok(None);
        }
        let campaign_id: Option<Value> = self
            .connect_read_only()?
            .query_row("SELECT campaign_id FROM agent_sessions WHERE session_id = ?", [session_id], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(match campaign_id {
            Some(Value::Text(id)) if set_aside.campaign(&id).is_some() => Some(id),
            _ => None,
        })
    }

    /// Run `check`, a verifier of the whole store, over every campaign that isn't set aside.
    pub(crate) fn verify_others<T>(
        &self,
        connection: &Connection,
        check: impl FnOnce(&Connection) -> StoreResult<T>,
    ) -> StoreResult<T> {
        self.set_aside().hiding(connection, check)
    }
}

const IS_HIDDEN_CAMPAIGN: &str = "campaign_id IN (SELECT campaign_id FROM temp.hidden_campaigns)";

/// A candidate of an import set aside, or one that holds a package set aside.
const IS_HIDDEN_CANDIDATE: &str = "(install_id IN (SELECT install_id FROM temp.hidden_installs) \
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
            format!("session_id IN (SELECT session_id FROM main.agent_sessions WHERE {IS_HIDDEN_CAMPAIGN})")
        }
        "provider_private_records" => format!(
            "agent_session_id IN (SELECT session_id FROM main.agent_sessions WHERE {IS_HIDDEN_CAMPAIGN})"
        ),
        "campaign_lock_memberships" => {
            format!("lock_id IN (SELECT lock_id FROM main.campaign_locks WHERE {IS_HIDDEN_CAMPAIGN})")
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
            "candidate_id IN (SELECT candidate_id FROM main.package_candidates WHERE {IS_HIDDEN_CANDIDATE})"
        ),
        "package_staging" | "package_staging_chunks" => format!(
            "install_id IN (SELECT install_id FROM temp.hidden_installs) OR install_id IN \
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
        ["participants", "package_candidates", "package_manifest_files", "agent_sessions"]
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
        self.campaigns.is_empty() && self.packages.is_empty() && self.installs.is_empty()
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

    fn hiding<T>(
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
                connection.execute_batch(&format!(
                    "CREATE TEMP VIEW \"{table}\" AS SELECT * FROM main.\"{table}\" \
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

/// `PRAGMA foreign_key_check` over what is in sight. The pragma reads the saved tables, views or
/// not, so a violation inside a row set aside is passed over here.
pub(crate) fn foreign_keys_hold(connection: &Connection) -> StoreResult<bool> {
    let hiding = connection
        .query_row("SELECT 1 FROM sqlite_temp_master WHERE name = 'hidden_campaigns'", [], |_| Ok(()))
        .optional()?
        .is_some();
    if !hiding {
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

/// The campaigns, packages and imports of a store at schema `version` that are damaged.
pub(crate) fn damaged_campaigns(connection: &Connection, version: i64) -> StoreResult<SetAside> {
    check(connection, |connection| {
        crate::stored::verify_every_row(connection, version)?;
        crate::campaigns::verify_listing(connection)
    })
}

/// Run `verify`, which reads the whole store, and when it refuses find the campaigns, packages and
/// imports that fail it on their own. The refusal itself is returned when the rest would still
/// fail without them.
fn check(connection: &Connection, verify: impl Fn(&Connection) -> StoreResult<()>) -> StoreResult<SetAside> {
    let refusal = match verify(connection) {
        Ok(()) => return Ok(SetAside::default()),
        Err(error) if is_damage(&error) => error,
        Err(error) => return Err(error),
    };
    let verified_without = |hidden: &Hidden| -> StoreResult<Option<StoreError>> {
        match hidden.hiding(connection, &verify) {
            Ok(()) => Ok(None),
            Err(error) if is_damage(&error) => Ok(Some(error)),
            Err(error) => Err(error),
        }
    };
    let column = |query: &str| -> StoreResult<Vec<Vec<Value>>> { Ok(named_rows(connection, query, &[])?.1) };
    let ids = |rows: Vec<Vec<Value>>| -> Vec<Value> { rows.into_iter().flatten().collect() };
    let campaigns = ids(column("SELECT campaign_id FROM campaigns ORDER BY campaign_id")?);
    let packages: Vec<[Value; 3]> = column(
        "SELECT package_id, version, sha256 FROM packages \
         UNION SELECT package_id, version, content_sha256 FROM package_manifests",
    )?
    .into_iter()
    .filter_map(|row| row.try_into().ok())
    .collect();
    let installs = ids(column("SELECT install_id FROM package_staging ORDER BY install_id")?);

    let mut all =
        Hidden { campaigns: campaigns.clone(), packages: packages.clone(), installs: installs.clone() };
    if verified_without(&all)?.is_some() {
        return Err(refusal);
    }
    // Each kind in turn, with what the next kinds rest on already known: a package on its own, an
    // import without the damaged packages, a campaign without either.
    let mut package_refusals: Vec<CodedError> = Vec::new();
    all.packages = Vec::new();
    if verified_without(&all)?.is_some() {
        let mut damaged = Vec::new();
        for (index, package) in packages.iter().enumerate() {
            all.packages = others(&packages, index);
            if let Some(error) = verified_without(&all)? {
                damaged.push(package.clone());
                package_refusals.push(error.at_startup());
            }
        }
        all.packages = damaged;
    }
    all.installs = Vec::new();
    if verified_without(&all)?.is_some() {
        let mut damaged = Vec::new();
        for (index, install) in installs.iter().enumerate() {
            all.installs = others(&installs, index);
            if verified_without(&all)?.is_some() {
                damaged.push(install.clone());
            }
        }
        all.installs = damaged;
    }
    let mut known = Vec::new();
    for identity in &all.packages {
        known.extend(damaged_package(connection, identity)?);
    }
    let mut found = Vec::new();
    let mut damaged = Vec::new();
    for (index, campaign) in campaigns.iter().enumerate() {
        all.campaigns = others(&campaigns, index);
        let Some(error) = verified_without(&all)? else { continue };
        // A campaign with no readable id can't be named, listed or repaired.
        let Value::Text(campaign_id) = campaign else { return Err(refusal) };
        let used = damaged_packages_of(connection, &all.packages, campaign_id)?;
        let refusal = match used.first() {
            Some((index, _)) => package_refusals[*index].clone(),
            None => error.at_startup(),
        };
        let mut packages: Vec<_> = used.into_iter().map(|(_, package)| package).collect();
        packages.extend(missing_packages_of(connection, campaign_id)?);
        for package in &packages {
            if !known.contains(package) {
                known.push(package.clone());
            }
        }
        found.push(DamagedCampaign { campaign_id: campaign_id.clone(), refusal, packages });
        damaged.push(campaign.clone());
    }
    all.campaigns = damaged;
    if verified_without(&all)?.is_some() {
        return Err(refusal);
    }
    Ok(SetAside { campaigns: found, packages: known, hidden: all })
}

/// A package's identity as text, or `None` when it isn't saved as text.
fn damaged_package(connection: &Connection, identity: &[Value; 3]) -> StoreResult<Option<DamagedPackage>> {
    let [Value::Text(package_id), Value::Text(version), Value::Text(sha256)] = identity else {
        return Ok(None);
    };
    // Its own name first; when that doesn't read, the name another version of it has.
    let names = named_rows(
        connection,
        "SELECT metadata_json FROM package_manifests WHERE package_id = ? \
         ORDER BY version = ? AND content_sha256 = ? DESC, version DESC",
        &[package_id, version, sha256],
    )?
    .1;
    let label = names.iter().find_map(|row| {
        let metadata = sylvia_base::json::loads(&stored_text(&row[0]).ok()?).ok()?;
        let label = sylvia_base::text::strip(metadata.get("label")?.as_str()?).to_owned();
        (!label.is_empty()).then_some(label)
    });
    Ok(Some(DamagedPackage {
        package_id: package_id.clone(),
        version: version.clone(),
        sha256: sha256.clone(),
        label: label.unwrap_or_else(|| package_id.clone()),
    }))
}

/// The packages the campaign is or was locked to that aren't installed at all. One saved under the
/// same version with other content means the campaign's own record of it is what is damaged.
fn missing_packages_of(connection: &Connection, campaign_id: &str) -> StoreResult<Vec<DamagedPackage>> {
    let rows = named_rows(
        connection,
        "SELECT DISTINCT held.package_id, held.version, held.content_sha256 \
         FROM campaign_lock_memberships AS held JOIN campaign_locks AS lock ON lock.lock_id = held.lock_id \
         WHERE lock.campaign_id = ? AND NOT EXISTS (SELECT 1 FROM package_manifests AS saved \
         WHERE saved.package_id = held.package_id AND saved.version = held.version) \
         ORDER BY held.package_id, held.version",
        &[&campaign_id],
    )?
    .1;
    let mut missing = Vec::new();
    for row in rows {
        if let Ok(identity) = <[Value; 3]>::try_from(row) {
            missing.extend(damaged_package(connection, &identity)?);
        }
    }
    Ok(missing)
}

/// Every item but the one at `index`.
fn others<T: Clone>(items: &[T], index: usize) -> Vec<T> {
    items.iter().enumerate().filter(|(other, _)| *other != index).map(|(_, item)| item.clone()).collect()
}

/// Which of the damaged packages the campaign is or was locked to, each with its place in
/// `damaged`.
fn damaged_packages_of(
    connection: &Connection,
    damaged: &[[Value; 3]],
    campaign_id: &str,
) -> StoreResult<Vec<(usize, DamagedPackage)>> {
    let mut used = Vec::new();
    for (index, identity) in damaged.iter().enumerate() {
        let [package_id, version, sha256] = identity;
        let Some(package) = damaged_package(connection, identity)? else { continue };
        let uses = connection
            .query_row(
                "SELECT 1 FROM campaign_lock_memberships AS held \
                 JOIN campaign_locks AS lock ON lock.lock_id = held.lock_id WHERE lock.campaign_id = ? \
                 AND held.package_id = ? AND held.version = ? AND held.content_sha256 = ? LIMIT 1",
                rusqlite::params![campaign_id, package_id, version, sha256],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if uses {
            used.push((index, package));
        }
    }
    Ok(used)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        drop(connection);
        store.close();
        let _ = std::fs::remove_dir_all(&folder);
    }
}
