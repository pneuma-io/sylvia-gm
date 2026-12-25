//! The store reads behind a campaign's tool catalog and its knowledge bindings: the catalog
//! basis, declared tools, compatible bindings and the lock lineage.

use crate::authority_store::AuthorityStore;
use crate::campaigns::{current_lock_record, parse_canonical, read_lock_record};
use crate::error::{StoreError, StoreResult};
use crate::json_text::json_string;
use crate::packages::{
    activation_result_from_row, compatible_migration_identity, COMPATIBLE_UPDATE_AUTHORITY,
};
use crate::rows::{named_rows, stored_text, Named};
use crate::snapshots::read_state;
use rusqlite::Connection;
use std::collections::HashSet;
use std::sync::Arc;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::PackageLockEntry;
use sylvia_domain::package_library::{
    PackageLockAvailability, PackageLockRecord, StatePredicate, ToolDeclaration,
};

/// `package_catalog_basis(campaign_id)`'s answer: the current lock, the state, the current
/// turn's status, the writer, the lifecycle and every exact package-bound tool declaration (shared
/// with the owner's kept reads, see [`crate::tool_cache`]).
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogBasis {
    pub lock: PackageLockRecord,
    pub state: JsonMap,
    pub turn_status: String,
    pub writer: String,
    pub lifecycle: String,
    pub declarations: Vec<(PackageLockEntry, Arc<ToolDeclaration>)>,
}

fn key_error(key: &str) -> StoreError {
    StoreError::Other(format!("KeyError: '{key}'"))
}

/// One stored state predicate: a mapping with text `namespace` and `key`, an `equals` value, and
/// an optional boolean `negated` (absent or `null` is false).
fn state_predicate(item: &Json) -> StoreResult<StatePredicate> {
    let item = item
        .as_object()
        .ok_or_else(|| StoreError::Other("TypeError: a predicate is not a mapping".into()))?;
    let field = |key: &str| item.get(key).ok_or_else(|| key_error(key));
    Ok(StatePredicate {
        namespace: json_string(field("namespace")?)?,
        key: json_string(field("key")?)?,
        equals: field("equals")?.clone(),
        negated: match item.get("negated") {
            None | Some(Json::Null) => false,
            Some(Json::Bool(negated)) => *negated,
            Some(_) => return Err(StoreError::Other("A stored predicate's negated is not a boolean".into())),
        },
    })
}

pub(crate) fn declared_tool(
    connection: &Connection,
    identity: (&str, &str, &str, &str),
) -> StoreResult<Option<ToolDeclaration>> {
    let (columns, rows) = named_rows(
        connection,
        "SELECT * FROM package_tools WHERE package_id = ? AND version = ? \
         AND content_sha256 = ? AND tool_name = ?",
        &[&identity.0, &identity.1, &identity.2, &identity.3],
    )?;
    let Some(values) = rows.into_iter().next() else { return Ok(None) };
    let row = Named { columns: &columns, values };
    let predicates = parse_canonical(&row.text("state_predicates_json")?)?;
    let Json::Array(predicates) = predicates else {
        return Err(StoreError::Other("TypeError: state predicates are not a list".into()));
    };
    let state_predicates = predicates.iter().map(state_predicate).collect::<StoreResult<_>>()?;
    let strings = |column: &str| -> StoreResult<Vec<String>> {
        match parse_canonical(&row.text(column)?)? {
            Json::Array(items) => items.iter().map(json_string).collect(),
            _ => Err(StoreError::Other(format!("TypeError: {column} is not a list"))),
        }
    };
    let input_schema = match parse_canonical(&row.text("input_schema_json")?)? {
        Json::Object(schema) => schema,
        _ => return Err(StoreError::Other("TypeError: the input schema is not a mapping".into())),
    };
    Ok(Some(ToolDeclaration {
        name: row.text("tool_name")?,
        capability: row.text("capability")?,
        input_schema,
        state_predicates,
        turn_statuses: strings("turn_statuses_json")?,
        writers: strings("writers_json")?,
    }))
}

/// The entries from the current lock back to the exact source, following only this campaign's
/// committed compatible transitions; none when the chain does not reach it.
pub(crate) fn compatible_binding_entries(
    connection: &Connection,
    campaign_id: &str,
    source: (&str, &str, &str),
) -> StoreResult<Vec<PackageLockEntry>> {
    let mut current = current_lock_record(connection, campaign_id)?;
    let Some(mut entry) = current.package_lock.entries().iter().find(|e| e.package_id() == source.0).cloned()
    else {
        return Ok(Vec::new());
    };
    let mut entries = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    while seen.insert(current.lock_id.clone()) {
        let identity = (entry.package_id().to_owned(), entry.version().to_owned(), entry.sha256().to_owned());
        entries.push(entry.clone());
        if (identity.0.as_str(), identity.1.as_str(), identity.2.as_str()) == source {
            return Ok(entries);
        }
        let Some(predecessor) = current.predecessor_lock_id.clone() else { return Ok(Vec::new()) };
        let previous = read_lock_record(connection, &predecessor)?;
        if previous.campaign_id != campaign_id || previous.created_revision >= current.created_revision {
            return Ok(Vec::new());
        }
        let Some(prior) =
            previous.package_lock.entries().iter().find(|e| e.package_id() == entry.package_id()).cloned()
        else {
            return Ok(Vec::new());
        };
        if prior.role() != entry.role() {
            return Ok(Vec::new());
        }
        if (prior.package_id(), prior.version(), prior.sha256())
            != (identity.0.as_str(), identity.1.as_str(), identity.2.as_str())
        {
            let (columns, rows) = named_rows(
                connection,
                "SELECT * FROM package_activations WHERE campaign_id = ? \
                 AND old_lock_id = ? AND new_lock_id = ? AND status = 'committed'",
                &[&campaign_id, &previous.lock_id, &current.lock_id],
            )?;
            let Some(values) = rows.into_iter().next() else { return Ok(Vec::new()) };
            let receipt = Named { columns: &columns, values };
            let report = parse_canonical(&receipt.text("result_json")?)?;
            let compatible = compatible_migration_identity(&receipt.text("migration_id")?)
                && matches!(&report, Json::Object(map)
                    if map.get("authority") == Some(&Json::from(COMPATIBLE_UPDATE_AUTHORITY)));
            if !compatible
                || activation_result_from_row(&receipt)?.resulting_revision != current.created_revision
            {
                return Ok(Vec::new());
            }
        }
        current = previous;
        entry = prior;
    }
    Ok(Vec::new())
}

impl AuthorityStore {
    /// Availability and the exact package-bound declarations, in one transaction.
    pub fn package_catalog_basis(&self, campaign_id: &str) -> StoreResult<CatalogBasis> {
        let connection = self.connect()?;
        connection.execute_batch("BEGIN")?;
        let basis = catalog_basis_on(&connection, campaign_id, self.tool_cache())?;
        connection.execute_batch("COMMIT")?;
        Ok(basis)
    }

    /// A retained binding resolved only through this campaign's compatible lineage.
    pub fn compatible_package_binding(
        &self,
        campaign_id: &str,
        identity: (&str, &str, &str),
    ) -> StoreResult<Option<PackageLockEntry>> {
        let connection = self.connect_read_only()?;
        connection.execute_batch("BEGIN")?;
        let entries = compatible_binding_entries(&connection, campaign_id, identity);
        let _ = connection.execute_batch("ROLLBACK");
        Ok(entries?.into_iter().next())
    }

    /// Every lock the campaign has had, oldest first.
    pub fn package_lock_lineage(&self, campaign_id: &str) -> StoreResult<Vec<PackageLockRecord>> {
        crate::stored_campaigns::lock_lineage(&*self.connect()?, campaign_id)
    }
}

/// One package's tool declarations in their stored order, kept for the package identity.
fn package_declarations(
    connection: &Connection,
    entry: &PackageLockEntry,
    cache: &crate::tool_cache::ToolCache,
) -> StoreResult<Arc<Vec<Arc<ToolDeclaration>>>> {
    let identity = (entry.package_id().to_owned(), entry.version().to_owned(), entry.sha256().to_owned());
    if let Some(kept) = cache.with(|inner| inner.kept_declarations(&identity)) {
        return Ok(kept);
    }
    let tools = named_rows(
        connection,
        "SELECT tool_name FROM package_tools WHERE package_id = ? AND version = ? \
         AND content_sha256 = ? ORDER BY tool_order",
        &[&entry.package_id(), &entry.version(), &entry.sha256()],
    )?
    .1;
    let mut declarations = Vec::new();
    for row in tools {
        let name = stored_text(&row[0])?;
        if let Some(declaration) =
            declared_tool(connection, (entry.package_id(), entry.version(), entry.sha256(), &name))?
        {
            declarations.push(Arc::new(declaration));
        }
    }
    let declarations = Arc::new(declarations);
    // A package with no stored tools yet is read again next time.
    if !declarations.is_empty() {
        cache.with(|inner| inner.keep_declarations(identity, Arc::clone(&declarations)));
    }
    Ok(declarations)
}

fn catalog_basis_on(
    connection: &Connection,
    campaign_id: &str,
    cache: &crate::tool_cache::ToolCache,
) -> StoreResult<CatalogBasis> {
    let lock = current_lock_record(connection, campaign_id)?;
    if lock.availability != PackageLockAvailability::Available {
        return Err(crate::error::rejected("Campaign package bytes are unavailable", "command_rejected"));
    }
    let campaign = named_rows(
        connection,
        "SELECT writer, lifecycle FROM campaigns WHERE campaign_id = ?",
        &[&campaign_id],
    )?
    .1
    .into_iter()
    .next();
    // Narration-only turns share a revision; their opaque IDs do not order them. The current
    // open turn owns admission even when an older ID sorts later.
    let turn = named_rows(
        connection,
        "SELECT status FROM turns WHERE campaign_id = ? \
         ORDER BY (status = 'open') DESC, created_revision DESC, turn_id DESC LIMIT 1",
        &[&campaign_id],
    )?
    .1
    .into_iter()
    .next();
    let (Some(campaign), Some(turn)) = (campaign, turn) else {
        return Err(crate::error::rejected("Campaign catalog basis is unavailable", "command_rejected"));
    };
    let state = read_state(connection, campaign_id)?;
    let mut declarations = Vec::new();
    for entry in lock.package_lock.entries() {
        for declaration in package_declarations(connection, entry, cache)?.iter() {
            declarations.push((entry.clone(), Arc::clone(declaration)));
        }
    }
    Ok(CatalogBasis {
        turn_status: stored_text(&turn[0])?,
        writer: stored_text(&campaign[0])?,
        lifecycle: stored_text(&campaign[1])?,
        lock,
        state,
        declarations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_predicates_negated_must_be_a_boolean() {
        let predicate =
            |negated: Json| json!({"namespace": "srd", "key": "hp", "equals": 0, "negated": negated});
        assert!(!state_predicate(&json!({"namespace": "srd", "key": "hp", "equals": 0})).unwrap().negated);
        assert!(!state_predicate(&predicate(Json::Null)).unwrap().negated);
        assert!(state_predicate(&predicate(json!(true))).unwrap().negated);
        assert!(!state_predicate(&predicate(json!(false))).unwrap().negated);
        // Only a JSON bool is a flag; another type is a damaged record.
        for value in [json!(1), json!("yes"), json!([true]), json!({"x": 1})] {
            assert!(
                matches!(state_predicate(&predicate(value.clone())), Err(StoreError::Other(_))),
                "{value}"
            );
        }
        // Namespaces and keys are text (VS4).
        assert!(state_predicate(&json!({"namespace": 5, "key": "hp", "equals": 0})).is_err());
    }
}
