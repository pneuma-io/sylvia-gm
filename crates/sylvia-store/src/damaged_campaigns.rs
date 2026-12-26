//! Finding the damaged campaigns of a store (`docs/design/campaign-repair.md` section 3, "Sylvia
//! refusing to start"). [`crate::set_aside`] then leaves them out of every whole-store check.
//!
//! Damage outside every campaign is only put to one side when something smaller than the store
//! holds it: an installed package, with every campaign that uses it, or an import that nothing
//! uses. Anything else refuses the start, as before.

use crate::authority_store::AuthorityStore;
use crate::error::StoreResult;
use crate::rows::{named_rows, stored_text};
use crate::set_aside::{current, is_damage, DamagedCampaign, DamagedPackage, Hidden, SetAside};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension};
use std::sync::{Arc, PoisonError};

impl AuthorityStore {
    /// The damaged campaigns put to one side.
    pub fn set_aside(&self) -> Arc<SetAside> {
        current(&self.set_aside)
    }

    /// The saved campaign `campaign_id` was replaced or deleted whole, and its damage with it.
    pub(crate) fn no_longer_damaged(&self, campaign_id: &str) {
        self.set_aside_only(self.set_aside().without(campaign_id));
    }

    pub(crate) fn set_aside_only(&self, found: SetAside) {
        *self.set_aside.lock().unwrap_or_else(PoisonError::into_inner) = Arc::new(found);
    }

    /// Decide again what is damaged: a damaged package was installed again, or the campaign list met
    /// a campaign it couldn't read.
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

/// The campaigns, packages and imports of a store at schema `version` that are damaged.
pub(crate) fn damaged_campaigns(connection: &Connection, version: i64) -> StoreResult<SetAside> {
    // Reading the whole file again for each campaign is only worth it when a value in it is at fault.
    let file_holds = crate::set_aside::integrity_holds(connection)?;
    check(connection, |connection| {
        if !file_holds {
            crate::stored::verify_integrity(connection)?;
        }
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
    let fails_without = |hidden: &Hidden| -> StoreResult<bool> {
        match hidden.hiding(connection, &verify) {
            Ok(()) => Ok(false),
            Err(error) if is_damage(&error) => Ok(true),
            Err(error) => Err(error),
        }
    };
    let column = |query: &str| -> StoreResult<Vec<Vec<Value>>> { Ok(named_rows(connection, query, &[])?.1) };
    let ids = |rows: Vec<Vec<Value>>| -> Vec<Value> { rows.into_iter().flatten().collect() };
    let campaigns = ids(column("SELECT campaign_id FROM campaigns ORDER BY campaign_id")?);
    let packages: Vec<[Value; 3]> = column(
        "SELECT package_id, version, sha256 FROM packages \
         UNION SELECT package_id, version, sha256 FROM package_dependencies \
         UNION SELECT package_id, version, content_sha256 FROM package_manifests \
         UNION SELECT package_id, version, content_sha256 FROM package_manifest_files",
    )?
    .into_iter()
    .filter_map(|row| row.try_into().ok())
    .collect();
    let installs = ids(column("SELECT install_id FROM package_staging ORDER BY install_id")?);

    let mut all = Hidden {
        campaigns: campaigns.clone(),
        packages: packages.clone(),
        installs: installs.clone(),
        strays: true,
    };
    if fails_without(&all)? {
        return Err(refusal);
    }
    // Each kind in turn, with what the next kinds rest on already known: a package on its own, an
    // import without the damaged packages, a campaign without either.
    all.packages = Vec::new();
    if fails_without(&all)? {
        let mut damaged = Vec::new();
        for (index, package) in packages.iter().enumerate() {
            all.packages = others(&packages, index);
            if fails_without(&all)? {
                damaged.push(package.clone());
            }
        }
        all.packages = damaged;
    }
    all.installs = Vec::new();
    if fails_without(&all)? {
        let mut damaged = Vec::new();
        for (index, install) in installs.iter().enumerate() {
            all.installs = others(&installs, index);
            if fails_without(&all)? {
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
        if !fails_without(&all)? {
            continue;
        }
        // A campaign with no readable id can't be named or listed.
        let Value::Text(campaign_id) = campaign else { return Err(refusal) };
        let mut packages = Vec::new();
        if !lost_its_import(connection, campaign_id)? {
            packages = damaged_packages_of(connection, &all.packages, campaign_id)?;
            packages.extend(missing_packages_of(connection, campaign_id)?);
        }
        for package in &packages {
            if !known.contains(package) {
                known.push(package.clone());
            }
        }
        found.push(DamagedCampaign { campaign_id: campaign_id.clone(), packages });
        damaged.push(campaign.clone());
    }
    all.campaigns = damaged;
    if fails_without(&all)? {
        return Err(refusal);
    }
    Ok(SetAside { campaigns: found, packages: known, hidden: all, refusal: Some(refusal.at_startup()) })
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

/// Whether the import the campaign was made from is gone. The campaign names it, and importing the
/// package again makes another one, so that doesn't put this campaign right.
fn lost_its_import(connection: &Connection, campaign_id: &str) -> StoreResult<bool> {
    if !crate::sessions::table_exists(connection, "builder_dm_handoffs")? {
        return Ok(false);
    }
    Ok(connection
        .query_row(
            "SELECT 1 FROM (SELECT package_candidate_id AS named FROM builder_dm_handoffs WHERE campaign_id = ?1 \
             UNION ALL SELECT CASE WHEN json_valid(semantic_payload_json) \
             THEN json_extract(semantic_payload_json, '$.package_candidate_id') END \
             FROM campaign_operations WHERE campaign_id = ?1) WHERE named IS NOT NULL \
             AND named NOT IN (SELECT candidate_id FROM package_candidates) LIMIT 1",
            [campaign_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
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

/// Which of the damaged packages the campaign is or was locked to.
fn damaged_packages_of(
    connection: &Connection,
    damaged: &[[Value; 3]],
    campaign_id: &str,
) -> StoreResult<Vec<DamagedPackage>> {
    let mut used = Vec::new();
    for identity in damaged {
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
            used.push(package);
        }
    }
    Ok(used)
}
