//! Package activation, the store half: `sqlite_packages.activation_hit` and `commit_activation`
//! (with `_new_activation_state_identity` and `_lock_legacy_representation`),
//! `sqlite_state_ownership.activation_owner`, and `SQLiteAuthorityStore.activation_hit`,
//! `activation_basis`, `_activation_old_authority_is_intact` and `commit_package_activation`.
//!
//! `commit_package_activation` resolves a commit that raised the way Python does: a durable
//! activation row with this payload is the committed result (`durable_commit_resolved`); old
//! authority left exactly as it was is `activation_commit_rolled_back`; anything else is
//! `activation_commit_uncertain`. The faults `before_activation_commit`, `activation_commit`
//! (in place of `COMMIT`) and `after_activation_commit` stand in for Python's
//! `_before_activation_commit`, a commit that raises, and `_after_activation_commit`.

use crate::authority_store::AuthorityStore;
use crate::campaigns::{current_lock_record, read_lock_record};
use crate::error::{rejected, StoreError, StoreResult};
use crate::guided_start::insert_campaign_lock;
use crate::json_text::dump;
use crate::packages::{
    activation_result_from_row, compatible_migration_identity, read_candidate, verify_published_lock,
    COMPATIBLE_UPDATE_AUTHORITY,
};
use crate::rows::{named_rows, require_active_campaign, Named};
use crate::snapshots::read_state;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeMap;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::PackageLock;
use sylvia_domain::package_library::{
    ActivationResult, ActivationStatus, CandidateStatus, PackageCandidate, PackageLockRecord,
};

/// `sqlite_packages.activation_hit`: the stored result and its payload hash.
pub fn activation_hit(
    connection: &Connection,
    activation_id: &str,
) -> StoreResult<Option<(String, ActivationResult)>> {
    let (columns, mut rows) = named_rows(
        connection,
        "SELECT * FROM package_activations WHERE activation_id = ?",
        &[&activation_id],
    )?;
    if rows.is_empty() {
        return Ok(None);
    }
    let result = activation_result_from_row(&Named { columns: &columns, values: rows.swap_remove(0) })?;
    Ok(Some((result.payload_sha256.clone(), result)))
}

fn migration_invalid(message: &str) -> StoreError {
    rejected(message, "migration_invalid")
}

/// `_prefix_matches`: the package ids that own `namespace` (equal, or a dotted prefix).
fn prefix_matches<'a>(package_ids: &[&'a str], namespace: &str) -> Vec<&'a str> {
    package_ids
        .iter()
        .copied()
        .filter(|id| {
            namespace == *id || namespace.strip_prefix(*id).is_some_and(|rest| rest.starts_with('.'))
        })
        .collect()
}

/// `sqlite_state_ownership.activation_owner`: replacement ownership under the new lock.
pub fn activation_owner(
    package_lock: &PackageLock,
    namespace: &str,
    previous_owner: Option<&str>,
) -> StoreResult<Option<String>> {
    let ids: Vec<&str> = package_lock.entries().iter().map(|entry| entry.package_id()).collect();
    let ambiguous =
        || rejected("Campaign state namespace ownership is ambiguous", "state_namespace_ownership_invalid");
    let matches = prefix_matches(&ids, namespace);
    match matches.len() {
        1 => return Ok(Some(matches[0].to_owned())),
        0 => {}
        _ => return Err(ambiguous()),
    }
    if let Some(previous) = previous_owner.filter(|previous| ids.contains(previous)) {
        return Ok(Some(previous.to_owned()));
    }
    match ids.len() {
        1 => Ok(Some(ids[0].to_owned())),
        0 => Ok(None),
        _ => Err(ambiguous()),
    }
}

/// `_new_activation_state_identity`: a new relational key from one exact package id.
fn new_activation_state_identity(
    flat_key: &str,
    package_lock: &PackageLock,
) -> StoreResult<(String, String)> {
    let matches: Vec<&str> = package_lock
        .entries()
        .iter()
        .map(|entry| entry.package_id())
        .filter(|id| flat_key.starts_with(&format!("{id}.")))
        .collect();
    if matches.len() != 1 {
        return Err(migration_invalid(
            "Migrated state identity has undeclared or ambiguous package ownership",
        ));
    }
    let namespace = matches[0];
    let key = &flat_key[namespace.len() + 1..];
    if key.is_empty() {
        return Err(migration_invalid("Migrated state identity is invalid"));
    }
    Ok((namespace.to_owned(), key.to_owned()))
}

/// One `commit_activation` call: Python's keyword arguments.
#[derive(Debug, Clone, Copy)]
pub struct ActivationCommit<'a> {
    pub campaign_id: &'a str,
    pub activation_id: &'a str,
    pub candidate_id: &'a str,
    pub payload_sha256: &'a str,
    pub expected_revision: i64,
    pub expected_lock_id: &'a str,
    pub migration_id: &'a str,
    pub migrated_state: &'a JsonMap,
    pub compatible_update: bool,
}

/// The `turns` query `activation_basis` and `commit_activation` share: a completed TURN and no
/// open one.
fn completed_turn(connection: &Connection, campaign_id: &str) -> StoreResult<bool> {
    Ok(connection
        .query_row(
            "SELECT 1 FROM turns WHERE campaign_id = ? AND status = 'completed' \
             AND NOT EXISTS (SELECT 1 FROM turns WHERE campaign_id = ? AND status = 'open') LIMIT 1",
            params![campaign_id, campaign_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// `sqlite_packages.commit_activation`, inside the caller's transaction.
pub fn commit_activation(
    connection: &Connection,
    commit: &ActivationCommit<'_>,
) -> StoreResult<ActivationResult> {
    let compatible_prefix = commit.migration_id.starts_with("compatible-update-");
    if compatible_prefix != commit.compatible_update
        || commit.compatible_update && !compatible_migration_identity(commit.migration_id)
    {
        return Err(rejected(
            "Compatible update authority is reserved for reviewed adoption",
            "reserved_migration_identity",
        ));
    }
    if let Some((payload, existing)) = activation_hit(connection, commit.activation_id)? {
        if payload != commit.payload_sha256 {
            return Err(StoreError::Coded(crate::error::authority_coded(
                "IdempotencyConflict",
                "Activation identity payload does not match",
            )));
        }
        return Ok(existing);
    }
    let (columns, mut rows) = named_rows(
        connection,
        "SELECT revision, current_lock_id FROM campaigns WHERE campaign_id = ?",
        &[&commit.campaign_id],
    )?;
    if rows.is_empty() {
        return Err(rejected("Campaign is unavailable", "command_rejected"));
    }
    let campaign = Named { columns: &columns, values: rows.swap_remove(0) };
    let current_lock = match campaign.get("current_lock_id")? {
        rusqlite::types::Value::Null => "None".to_owned(),
        other => crate::pytext::py_str(other),
    };
    if campaign.int("revision")? != commit.expected_revision || current_lock != commit.expected_lock_id {
        return Err(rejected("Activation authority changed", "stale_revision"));
    }
    if !completed_turn(connection, commit.campaign_id)? {
        return Err(rejected("Activation requires a completed TURN", "command_rejected"));
    }
    let candidate = read_candidate(connection, commit.candidate_id)?;
    if !matches!(candidate.status(), CandidateStatus::Validated | CandidateStatus::Activated) {
        return Err(rejected("Candidate is not validated", "candidate_unavailable"));
    }
    verify_published_lock(connection, candidate.package_lock())?;
    let old = read_lock_record(connection, commit.expected_lock_id)?;
    let resulting_revision = commit.expected_revision + 1;
    let new = insert_campaign_lock(
        connection,
        commit.campaign_id,
        candidate.package_lock(),
        resulting_revision,
        Some(&old.lock_id),
    )?;
    let mut prior_flat_keys: BTreeMap<String, (String, String)> = BTreeMap::new();
    {
        let mut statement =
            connection.prepare("SELECT namespace, state_key FROM campaign_state WHERE campaign_id = ?")?;
        let rows = statement.query_map([commit.campaign_id], |row| {
            Ok((row.get::<_, rusqlite::types::Value>(0)?, row.get::<_, rusqlite::types::Value>(1)?))
        })?;
        for row in rows {
            let (namespace, key) = row?;
            let relational = (crate::pytext::py_str(&namespace), crate::pytext::py_str(&key));
            let flat = format!("{}.{}", relational.0, relational.1);
            if prior_flat_keys.insert(flat, relational).is_some() {
                return Err(migration_invalid("Migrated state identity is ambiguous"));
            }
        }
    }
    let mut prior_owners: BTreeMap<String, Option<String>> = BTreeMap::new();
    {
        let mut statement = connection.prepare(
            "SELECT namespace, owner_package_id FROM campaign_state_namespace_owners WHERE campaign_id = ?",
        )?;
        let rows = statement.query_map([commit.campaign_id], |row| {
            Ok((row.get::<_, rusqlite::types::Value>(0)?, row.get::<_, rusqlite::types::Value>(1)?))
        })?;
        for row in rows {
            let (namespace, owner) = row?;
            let owner = match owner {
                rusqlite::types::Value::Null => None,
                other => Some(crate::pytext::py_str(&other)),
            };
            prior_owners.insert(crate::pytext::py_str(&namespace), owner);
        }
    }
    let mut migrated_rows: Vec<(String, String, &Json)> = Vec::new();
    let mut migrated_owners: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut flat_keys: Vec<&String> = commit.migrated_state.keys().collect();
    flat_keys.sort();
    for flat_key in flat_keys {
        if !flat_key.contains('.') {
            return Err(migration_invalid("Migrated state identity is invalid"));
        }
        let (namespace, key) = match prior_flat_keys.get(flat_key) {
            Some(preserved) => preserved.clone(),
            None => new_activation_state_identity(flat_key, candidate.package_lock())?,
        };
        let owner = activation_owner(
            candidate.package_lock(),
            &namespace,
            prior_owners.get(&namespace).and_then(Option::as_deref),
        )?;
        if migrated_owners.get(&namespace).is_some_and(|known| *known != owner) {
            return Err(migration_invalid("Migrated state ownership is ambiguous"));
        }
        migrated_owners.insert(namespace.clone(), owner);
        migrated_rows.push((namespace, key, &commit.migrated_state[flat_key]));
    }
    connection.execute("DELETE FROM campaign_state WHERE campaign_id = ?", [commit.campaign_id])?;
    connection
        .execute("DELETE FROM campaign_state_namespace_owners WHERE campaign_id = ?", [commit.campaign_id])?;
    connection.execute(
        "UPDATE campaigns SET revision = ?, current_lock_id = ?, lock_hash = ? WHERE campaign_id = ?",
        params![
            resulting_revision,
            new.lock_id,
            crate::stored::lock_representation(&new.package_lock),
            commit.campaign_id
        ],
    )?;
    for (namespace, owner) in &migrated_owners {
        connection.execute(
            "INSERT INTO campaign_state_namespace_owners VALUES (?, ?, ?)",
            params![commit.campaign_id, namespace, owner],
        )?;
    }
    for (namespace, key, value) in &migrated_rows {
        connection.execute(
            "INSERT INTO campaign_state VALUES (?, ?, ?, ?)",
            params![commit.campaign_id, namespace, key, dump(value)],
        )?;
    }
    let offset = resulting_revision * 100_000;
    let mut existing = std::collections::BTreeSet::new();
    {
        let mut statement = connection.prepare(
            "SELECT package_id, version, sha256 FROM campaign_package_memberships WHERE campaign_id = ?",
        )?;
        let rows = statement.query_map([commit.campaign_id], |row| {
            Ok((
                row.get::<_, rusqlite::types::Value>(0)?,
                row.get::<_, rusqlite::types::Value>(1)?,
                row.get::<_, rusqlite::types::Value>(2)?,
            ))
        })?;
        for row in rows {
            let (id, version, sha) = row?;
            existing.insert((
                crate::pytext::py_str(&id),
                crate::pytext::py_str(&version),
                crate::pytext::py_str(&sha),
            ));
        }
    }
    for entry in new.package_lock.entries() {
        let identity = (entry.package_id().to_owned(), entry.version().to_owned(), entry.sha256().to_owned());
        if !existing.contains(&identity) {
            connection.execute(
                "INSERT INTO campaign_package_memberships VALUES (?, ?, ?, ?, ?, ?)",
                params![
                    commit.campaign_id,
                    identity.0,
                    identity.1,
                    identity.2,
                    entry.role().as_str(),
                    offset + entry.load_order()
                ],
            )?;
        }
    }
    let result = ActivationResult {
        campaign_id: commit.campaign_id.to_owned(),
        activation_id: commit.activation_id.to_owned(),
        status: ActivationStatus::Committed,
        old_lock_id: old.lock_id.clone(),
        new_lock_id: new.lock_id.clone(),
        resulting_revision,
        payload_sha256: commit.payload_sha256.to_owned(),
        replayed: false,
        resolution: "confirmed_commit".into(),
    };
    let mut report = JsonMap::new();
    report.insert("campaign_id".into(), commit.campaign_id.into());
    report.insert("activation_id".into(), commit.activation_id.into());
    report.insert("status".into(), "committed".into());
    report.insert("old_lock_id".into(), old.lock_id.clone().into());
    report.insert("new_lock_id".into(), new.lock_id.clone().into());
    report.insert("resulting_revision".into(), resulting_revision.into());
    report.insert("payload_sha256".into(), commit.payload_sha256.into());
    if commit.compatible_update {
        report.insert("authority".into(), COMPATIBLE_UPDATE_AUTHORITY.into());
    }
    connection.execute(
        "INSERT INTO package_activations VALUES (?, ?, ?, ?, ?, ?, ?, 'committed', ?, ?)",
        params![
            commit.activation_id,
            commit.campaign_id,
            commit.payload_sha256,
            commit.candidate_id,
            old.lock_id,
            new.lock_id,
            commit.migration_id,
            resulting_revision,
            dump(&Json::Object(report))
        ],
    )?;
    connection.execute(
        "INSERT INTO campaign_revisions(campaign_id, revision, action_id, activation_id) VALUES (?, ?, NULL, ?)",
        params![commit.campaign_id, resulting_revision, commit.activation_id],
    )?;
    connection.execute(
        "UPDATE package_candidates SET status = 'activated' WHERE candidate_id = ?",
        [commit.candidate_id],
    )?;
    Ok(result)
}

/// What `activation_basis` reads in one transaction: the campaign's revision, its current lock,
/// the candidate, its state and whether it has a completed TURN with none open.
#[derive(Debug, Clone)]
pub struct ActivationBasis {
    pub revision: i64,
    pub current: PackageLockRecord,
    pub candidate: PackageCandidate,
    pub state: JsonMap,
    pub completed: bool,
}

/// Run `body` in a deferred transaction, rolled back on failure, committed on success.
fn read_transaction<T>(connection: &Connection, body: impl FnOnce() -> StoreResult<T>) -> StoreResult<T> {
    connection.execute_batch("BEGIN")?;
    match body() {
        Ok(value) => {
            connection.execute_batch("COMMIT")?;
            Ok(value)
        }
        Err(error) => {
            if !connection.is_autocommit() {
                connection.execute_batch("ROLLBACK")?;
            }
            Err(error)
        }
    }
}

impl AuthorityStore {
    /// `activation_hit`: the stored result for `activation_id` and its payload hash.
    pub fn activation_hit(&self, activation_id: &str) -> StoreResult<Option<(String, ActivationResult)>> {
        activation_hit(&self.connect()?, activation_id)
    }

    /// `activation_basis(campaign_id, candidate_id)`.
    pub fn activation_basis(&self, campaign_id: &str, candidate_id: &str) -> StoreResult<ActivationBasis> {
        let connection = self.connect()?;
        read_transaction(&connection, || {
            let revision: Option<rusqlite::types::Value> = connection
                .query_row("SELECT revision FROM campaigns WHERE campaign_id = ?", [campaign_id], |row| {
                    row.get(0)
                })
                .optional()?;
            let Some(revision) = revision else {
                return Err(rejected("Campaign is unavailable", "command_rejected"));
            };
            let current = current_lock_record(&connection, campaign_id)?;
            let candidate = read_candidate(&connection, candidate_id)?;
            let state = read_state(&connection, campaign_id)?;
            let completed = completed_turn(&connection, campaign_id)?;
            let revision = crate::pytext::py_int(&revision)
                .ok_or_else(|| crate::error::value_error("invalid literal for int() with base 10"))?;
            Ok(ActivationBasis { revision, current, candidate, state, completed })
        })
    }

    /// `_activation_old_authority_is_intact`: no activation row, and the campaign's revision,
    /// lock and state exactly as before. Any read failure is `false`.
    fn activation_old_authority_is_intact(
        &self,
        campaign_id: &str,
        activation_id: &str,
        revision: i64,
        lock_id: &str,
        state: &JsonMap,
    ) -> bool {
        let Ok(connection) = self.connect() else { return false };
        let intact = (|| -> StoreResult<bool> {
            connection.execute_batch("BEGIN")?;
            let campaign: Option<(rusqlite::types::Value, rusqlite::types::Value)> = connection
                .query_row(
                    "SELECT revision, current_lock_id FROM campaigns WHERE campaign_id = ?",
                    [campaign_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let activation = connection
                .query_row(
                    "SELECT 1 FROM package_activations WHERE activation_id = ?",
                    [activation_id],
                    |_| Ok(()),
                )
                .optional()?;
            let current_state = read_state(&connection, campaign_id)?;
            Ok(activation.is_none()
                && campaign.is_some_and(|(current_revision, current_lock)| {
                    crate::pytext::py_int(&current_revision) == Some(revision)
                        && crate::pytext::py_str(&current_lock) == lock_id
                })
                && current_state == *state)
        })()
        .unwrap_or(false);
        if !connection.is_autocommit() {
            let _ = connection.execute_batch("ROLLBACK");
        }
        intact
    }

    /// `commit_package_activation(...)`: the activation in one immediate transaction, with a
    /// commit that raised resolved as Python resolves it (see the module note).
    pub fn commit_package_activation(&self, commit: &ActivationCommit<'_>) -> StoreResult<ActivationResult> {
        let connection = self.connect()?;
        let mut commit_started = false;
        let mut old_authority: Option<(i64, String, JsonMap)> = None;
        let outcome = (|| -> StoreResult<ActivationResult> {
            connection.execute_batch("BEGIN IMMEDIATE")?;
            self.ensure_campaign_schema(&connection)?;
            require_active_campaign(&connection, commit.campaign_id)?;
            let campaign: Option<(rusqlite::types::Value, rusqlite::types::Value)> = connection
                .query_row(
                    "SELECT revision, current_lock_id FROM campaigns WHERE campaign_id = ?",
                    [commit.campaign_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some((revision, lock_id)) =
                campaign.filter(|(_, lock)| *lock != rusqlite::types::Value::Null)
            else {
                return Err(rejected("Campaign activation authority is unavailable", "command_rejected"));
            };
            let revision = crate::pytext::py_int(&revision)
                .ok_or_else(|| crate::error::value_error("invalid literal for int() with base 10"))?;
            old_authority = Some((
                revision,
                crate::pytext::py_str(&lock_id),
                read_state(&connection, commit.campaign_id)?,
            ));
            let result = commit_activation(&connection, commit)?;
            if let Some(fault) = &self.faults.before_activation_commit {
                fault()?;
            }
            commit_started = true;
            match &self.faults.activation_commit {
                Some(fault) => fault(&connection)?,
                None => connection.execute_batch("COMMIT")?,
            }
            Ok(result)
        })();
        let resolved = |store: &Self| -> StoreResult<Option<ActivationResult>> {
            Ok(store
                .activation_hit(commit.activation_id)?
                .filter(|(payload, _)| payload == commit.payload_sha256)
                .map(|(_, replay)| ActivationResult {
                    replayed: false,
                    resolution: "durable_commit_resolved".into(),
                    ..replay
                }))
        };
        let uncertain = || rejected("Activation commit outcome is uncertain", "activation_commit_uncertain");
        // After `COMMIT` was attempted: a durable result, a confirmed rollback, or uncertainty.
        let after_commit_failure = || -> StoreResult<ActivationResult> {
            if let Some(result) = resolved(self)? {
                return Ok(result);
            }
            if let Some((revision, lock_id, state)) = &old_authority {
                if self.activation_old_authority_is_intact(
                    commit.campaign_id,
                    commit.activation_id,
                    *revision,
                    lock_id,
                    state,
                ) {
                    return Err(rejected(
                        "Activation commit was confirmed rolled back",
                        "activation_commit_rolled_back",
                    ));
                }
            }
            Err(uncertain())
        };
        match outcome {
            Ok(result) => {
                if let Some(fault) = &self.faults.after_activation_commit {
                    if fault().is_err() {
                        // Python's inner handler: the durable result, else `uncertain`, which its
                        // outer handler then resolves again.
                        return match resolved(self)? {
                            Some(result) => Ok(result),
                            None => after_commit_failure(),
                        };
                    }
                }
                Ok(result)
            }
            Err(error) => {
                if !connection.is_autocommit() {
                    connection.execute_batch("ROLLBACK")?;
                }
                if !commit_started {
                    return Err(error);
                }
                after_commit_failure()
            }
        }
    }
}
