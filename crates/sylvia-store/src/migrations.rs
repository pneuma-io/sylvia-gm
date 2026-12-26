//! The data steps of the schema migrations: each backfills or repairs stored rows, using the
//! store families' own reads and writes (continuity, packages), after or around its schema DDL.
//!
//! The DDL, the migration identities and the exact schema identity stay in [`crate::schema`],
//! which depends on no family. The open path ([`crate::store`]) runs these steps.

use crate::campaigns::parse_mapping;
use crate::error::{schema_identity, StoreResult};
use crate::rows::{stored_text, value_int};
use crate::schema::{all_rows, execute_script, execute_statements};
use crate::sql;
use rusqlite::types::Value;
use rusqlite::{params, Connection, OptionalExtension};
use sylvia_base::hash::sha256_hex;
use sylvia_base::json::canonical_bytes;
use sylvia_base::{Json, JsonMap};

/// The schema-6 DDL, then the deterministic owner backfill for every namespace already in the
/// campaign state.
pub fn apply_state_ownership_migration(connection: &Connection) -> StoreResult<()> {
    // Run statement by statement, in order.
    execute_script(connection, sql::MIGRATION_6)?;
    let namespaces = all_rows(
        connection,
        "SELECT DISTINCT campaign_id, namespace FROM campaign_state ORDER BY campaign_id, namespace",
    )?;
    for row in namespaces {
        // State without its owner fails the ownership check that follows the upgrade.
        leaving_out_damage(connection, || {
            let campaign_id = stored_text(&row[0])?;
            let namespace = stored_text(&row[1])?;
            let owner = backfill_owner(connection, &campaign_id, &namespace)?;
            connection.execute(
                "INSERT INTO campaign_state_namespace_owners \
                 (campaign_id, namespace, owner_package_id) VALUES (?, ?, ?)",
                rusqlite::params![campaign_id, namespace, owner],
            )?;
            Ok(())
        })?;
    }
    Ok(())
}

/// One campaign's part of a data upgrade. Damage in its rows undoes that part and doesn't stop the
/// other campaigns' upgrade. It may only be used where a campaign left without that part fails the
/// checks after the upgrade, which then put it to one side ([`crate::set_aside`]).
fn leaving_out_damage(connection: &Connection, part: impl FnOnce() -> StoreResult<()>) -> StoreResult<()> {
    connection.execute_batch("SAVEPOINT campaign_upgrade")?;
    match part() {
        Ok(()) => {}
        Err(error) if crate::set_aside::is_damage(&error) => {
            connection.execute_batch("ROLLBACK TO campaign_upgrade")?;
        }
        Err(error) => return Err(error),
    }
    connection.execute_batch("RELEASE campaign_upgrade")?;
    Ok(())
}

fn string_column(connection: &Connection, query: &str, params: &[&str]) -> StoreResult<Vec<String>> {
    let mut statement = connection.prepare(query)?;
    let rows =
        statement.query_map(rusqlite::params_from_iter(params.iter()), |row| row.get::<_, Value>(0))?;
    rows.map(|value| stored_text(&value?)).collect()
}

fn backfill_owner(
    connection: &Connection,
    campaign_id: &str,
    namespace: &str,
) -> StoreResult<Option<String>> {
    let package_ids = string_column(
        connection,
        "SELECT membership.package_id FROM campaigns AS campaign \
         JOIN campaign_lock_memberships AS membership \
         ON membership.lock_id = campaign.current_lock_id \
         WHERE campaign.campaign_id = ? ORDER BY membership.closure_order",
        &[campaign_id],
    )?;
    let writers = string_column(
        connection,
        "SELECT DISTINCT action.package_id FROM mutations AS mutation \
         JOIN actions AS action ON action.campaign_id = mutation.campaign_id \
         AND action.action_id = mutation.action_id \
         WHERE mutation.campaign_id = ? AND mutation.namespace = ? \
         ORDER BY action.package_id",
        &[campaign_id, namespace],
    )?;
    let matches: Vec<&String> = package_ids
        .iter()
        .filter(|package_id| {
            namespace == package_id.as_str() || namespace.starts_with(&format!("{package_id}."))
        })
        .collect();
    if writers.iter().any(|writer| !package_ids.contains(writer)) {
        return Err(schema_identity("Campaign state namespace ownership writer is absent from current lock"));
    }
    if writers.len() > 1 || matches.len() > 1 {
        return Err(schema_identity("Campaign state namespace ownership is ambiguous"));
    }
    if let Some(writer) = writers.first() {
        if let Some(prefix) = matches.first() {
            if *prefix != writer {
                return Err(schema_identity("Campaign state namespace ownership conflicts with its prefix"));
            }
        }
        return Ok(Some(writer.clone()));
    }
    if let Some(prefix) = matches.first() {
        return Ok(Some((*prefix).clone()));
    }
    if package_ids.len() == 1 {
        return Ok(Some(package_ids[0].clone()));
    }
    let primary = string_column(
        connection,
        "SELECT membership.package_id FROM campaigns AS campaign \
         JOIN campaign_lock_memberships AS membership \
         ON membership.lock_id = campaign.current_lock_id \
         WHERE campaign.campaign_id = ? AND membership.role = 'primary' \
         ORDER BY membership.package_id",
        &[campaign_id],
    )?;
    if primary.len() == 1 {
        return Ok(Some(primary[0].clone()));
    }
    if package_ids.is_empty() {
        return Ok(None);
    }
    Err(schema_identity("Campaign state namespace ownership is ambiguous"))
}

/// The schema-9 DDL, then continuity seeded from accepted campaign plans (each campaign's latest)
/// and legacy DM evidence.
pub fn apply_continuity_migration(connection: &Connection) -> StoreResult<()> {
    execute_statements(connection, sql::MIGRATION_9)?;
    crate::continuity::seed_accepted_plans(connection)?;
    crate::continuity::backfill_legacy_messages(connection)?;
    Ok(())
}

/// Schema-1/2 campaigns become explicit metadata-only unavailable locks.
pub fn migrate_legacy_campaigns(connection: &Connection) -> StoreResult<()> {
    let campaigns = all_rows(connection, "SELECT campaign_id, revision FROM campaigns ORDER BY campaign_id")?;
    for campaign in campaigns {
        // Without its lock a campaign fails the lock check that follows the upgrade.
        leaving_out_damage(connection, || {
            let campaign_id = stored_text(&campaign[0])?;
            let rows = {
                let mut statement = connection.prepare(
                    "SELECT package_id, version, sha256, role, load_order \
                 FROM campaign_package_memberships WHERE campaign_id = ? ORDER BY load_order",
                )?;
                let rows = statement.query_map([&campaign_id], |row| {
                    (0..5).map(|index| row.get::<_, Value>(index)).collect()
                })?;
                rows.collect::<Result<Vec<Vec<Value>>, _>>()?
            };
            let mut representation = Vec::with_capacity(rows.len());
            for row in &rows {
                let load_order = value_int(&row[4])
                    .ok_or_else(|| crate::error::value_error("invalid literal for int() with base 10"))?;
                let mut item = JsonMap::new();
                item.insert("id".into(), Json::String(stored_text(&row[0])?));
                item.insert("version".into(), Json::String(stored_text(&row[1])?));
                item.insert("content_sha256".into(), Json::String(stored_text(&row[2])?));
                item.insert("role".into(), Json::String(stored_text(&row[3])?));
                item.insert("load_order".into(), Json::from(load_order));
                representation.push(Json::Object(item));
            }
            let closure = sha256_hex(canonical_bytes(&Json::Array(representation)));
            let lock_id = format!("legacy-lock-{}", &sha256_hex(campaign_id.as_bytes())[..32]);
            connection.execute(
                "INSERT INTO campaign_locks VALUES (?, ?, ?, 'legacy_unavailable', NULL, 0)",
                rusqlite::params![lock_id, campaign_id, closure],
            )?;
            for row in &rows {
                let load_order = value_int(&row[4])
                    .ok_or_else(|| crate::error::value_error("invalid literal for int() with base 10"))?;
                connection.execute(
                    "INSERT INTO campaign_lock_memberships VALUES (?, ?, ?, ?, ?, ?)",
                    rusqlite::params![
                        lock_id,
                        load_order,
                        stored_text(&row[0])?,
                        stored_text(&row[1])?,
                        stored_text(&row[2])?,
                        stored_text(&row[3])?,
                    ],
                )?;
            }
            connection.execute(
                "UPDATE campaigns SET current_lock_id = ? WHERE campaign_id = ?",
                rusqlite::params![lock_id, campaign_id],
            )?;
            connection.execute(
                "UPDATE actions SET lock_id = ? WHERE campaign_id = ?",
                rusqlite::params![lock_id, campaign_id],
            )?;
            Ok(())
        })?;
    }
    Ok(())
}

/// Declaration proof backfilled from every published manifest, then each participant validated
/// against its uniquely reachable revision-0 declaration, or quarantined.
pub fn migrate_v4_participants(connection: &Connection) -> StoreResult<()> {
    for row in all_rows(
        connection,
        "SELECT canonical_json FROM package_manifests          WHERE status = 'published' ORDER BY package_id, version, content_sha256",
    )? {
        let record = Json::Object(parse_mapping(&stored_text(&row[0])?)?);
        let manifest = sylvia_domain::package_library::manifest_from_record(&record, None)?;
        crate::packages::insert_or_compare_declarations(connection, &manifest)?;
    }
    for row in all_rows(
        connection,
        "SELECT campaign_id, participant_id, kind, package_id, package_version, data_json          FROM participants ORDER BY campaign_id, participant_id",
    )? {
        // What a character holds that can't be read here can't be read by the check after it either.
        leaving_out_damage(connection, || {
            let (campaign_id, participant_id) = (stored_text(&row[0])?, stored_text(&row[1])?);
            let (package_id, package_version) = (stored_text(&row[3])?, stored_text(&row[4])?);
            let content_rows: Vec<Vec<Value>> = {
                let mut statement = connection.prepare(
                    "SELECT DISTINCT membership.content_sha256                  FROM campaign_locks AS lock                  JOIN campaign_lock_memberships AS membership ON membership.lock_id = lock.lock_id                  WHERE lock.campaign_id = ? AND lock.created_revision = 0                  AND membership.package_id = ? AND membership.version = ?",
                )?;
                let rows = statement.query_map(params![campaign_id, package_id, package_version], |row| {
                    Ok(vec![row.get::<_, Value>(0)?])
                })?;
                rows.collect::<Result<_, _>>()?
            };
            let mut package_sha256: Option<String> = None;
            let mut declaration: Option<(Value, Value, Value)> = None;
            if content_rows.len() == 1 {
                let sha256 = stored_text(&content_rows[0][0])?;
                declaration = connection
                    .query_row(
                        "SELECT schema_id, schema_sha256, schema_json                      FROM package_participant_artifacts WHERE package_id = ? AND version = ?                      AND content_sha256 = ? AND kind = ?",
                        params![package_id, package_version, sha256, stored_text(&row[2])?],
                        |found| Ok((found.get(0)?, found.get(1)?, found.get(2)?)),
                    )
                    .optional()?;
                package_sha256 = Some(sha256);
            }
            let mut validated = false;
            if let Some((schema_id, schema_sha256, schema_json)) = &declaration {
                let data = parse_mapping(&stored_text(&row[5])?)?;
                let schema = parse_mapping(&stored_text(schema_json)?)?;
                match sylvia_domain::schema_admission::validate_json_value(
                    &Json::Object(data),
                    &schema,
                    &format!("Participant {participant_id}"),
                ) {
                    Ok(()) => {
                        connection.execute(
                            "UPDATE participants SET package_sha256 = ?, schema_id = ?,                          schema_sha256 = ?, validation_status = 'validated'                          WHERE campaign_id = ? AND participant_id = ?",
                            params![package_sha256, stored_text(schema_id)?, stored_text(schema_sha256)?, campaign_id, participant_id],
                        )?;
                        validated = true;
                    }
                    // Only a rejected command is caught; anything else escapes.
                    Err(sylvia_domain::DomainError::Rejected { error_type: "CommandRejected", .. }) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            if validated {
                connection.execute(
                    "DELETE FROM participant_quarantines WHERE campaign_id = ? AND participant_id = ?",
                    params![campaign_id, participant_id],
                )?;
            } else {
                connection.execute(
                    "UPDATE participants SET package_sha256 = ?, schema_id = NULL,                  schema_sha256 = NULL, validation_status = 'quarantined'                  WHERE campaign_id = ? AND participant_id = ?",
                    params![package_sha256, campaign_id, participant_id],
                )?;
                connection.execute(
                    "INSERT INTO participant_quarantines(campaign_id, participant_id, reason_code)                  VALUES (?, ?, 'exact_schema_proof_unavailable')",
                    params![campaign_id, participant_id],
                )?;
            }
            Ok(())
        })?;
    }
    Ok(())
}
