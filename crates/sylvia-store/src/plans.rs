//! Campaign Plan rows: the `campaign_plans` row ([`PlanRow`]), the accepted adventure lineage
//! ([`adventure_rows`]) and the plan record read from a row ([`read_plan`], [`plan_from_row`]).
//!
//! Python: `sqlite_sequel.adventure_rows`, `sqlite_session.plan_from_row` and `read_plan`. The
//! sequel, continuity and session families all read plans, so the reads live here rather than in
//! any one of them.

use crate::error::{value_error, StoreResult};
use crate::json_text::{bind_json, json_loads, session_payload};
use crate::rows::{first, named_rows, parse, Named};
use rusqlite::types::Value;
use rusqlite::Connection;
use std::collections::HashSet;
use sylvia_base::Json;
use sylvia_domain::campaign_sequel::MAX_ADVENTURES;
use sylvia_domain::pyops::{py_get_attr, py_item};
use sylvia_domain::session::{CampaignPlan, CampaignPlanFields, PlanAcceptanceStatus, PlanValidationOutcome};

/// One `campaign_plans` row, as `sqlite3.Row` gives it.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanRow {
    pub columns: Vec<String>,
    pub values: Vec<Value>,
}

impl PlanRow {
    pub(crate) fn named(&self) -> Named<'_> {
        Named { columns: &self.columns, values: self.values.clone() }
    }

    /// `row["plan_id"]`.
    pub fn plan_id(&self) -> StoreResult<String> {
        self.named().text("plan_id")
    }

    /// `json.loads(row["content_json"])`.
    pub fn content(&self) -> StoreResult<Json> {
        json_loads(&self.named().text("content_json")?)
    }
}

fn first_plan(
    connection: &Connection,
    query: &str,
    values: &[&dyn rusqlite::ToSql],
) -> StoreResult<Option<PlanRow>> {
    let (columns, mut rows) = named_rows(connection, query, values)?;
    Ok(if rows.is_empty() { None } else { Some(PlanRow { columns, values: rows.swap_remove(0) }) })
}

/// `adventure_rows`: follow only the accepted append lineage, oldest first; earlier Builder
/// drafts are not adventures.
pub fn adventure_rows(connection: &Connection, campaign_id: &str) -> StoreResult<Vec<PlanRow>> {
    let mut row = first_plan(
        connection,
        "SELECT * FROM campaign_plans WHERE campaign_id = ? \
         AND acceptance_status = 'accepted' ORDER BY plan_revision DESC LIMIT 1",
        &[&campaign_id],
    )?;
    let mut result: Vec<PlanRow> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    while let Some(current) = row {
        let named = current.named();
        let plan_id = named.text("plan_id")?;
        if seen.contains(&plan_id) || result.len() >= MAX_ADVENTURES {
            return Err(value_error("Campaign adventure lineage is invalid or exceeds its bound"));
        }
        seen.insert(plan_id);
        let content = current.content()?;
        let revision = named.int("plan_revision");
        result.push(current);
        let Some(Json::Object(metadata)) = py_get_attr(&content, "sequel")? else { break };
        let previous_id = bind_json(py_item(&Json::Object(metadata.clone()), "previous_plan_id")?)?;
        let previous = first_plan(
            connection,
            "SELECT * FROM campaign_plans WHERE plan_id = ? AND campaign_id = ?",
            &[&previous_id, &campaign_id],
        )?;
        let unavailable = || value_error("Campaign adventure predecessor is unavailable");
        let Some(previous) = previous else { return Err(unavailable()) };
        if previous.named().int("plan_revision")? >= revision? {
            return Err(unavailable());
        }
        row = Some(previous);
    }
    result.reverse();
    Ok(result)
}

/// `sqlite_session.plan_from_row`.
pub(crate) fn plan_from_row(row: &Named<'_>) -> StoreResult<CampaignPlan> {
    let provenance_text = row.text("provenance_json")?;
    let provenance = match crate::json_text::json_loads(&provenance_text)? {
        parsed if crate::json_text::dump(&parsed) != provenance_text => {
            return Err(value_error("Stored session JSON is not canonical"))
        }
        Json::Array(items) => items.iter().map(crate::rows::json_str).collect(),
        _ => return Err(value_error("Stored Campaign Plan provenance is not an array")),
    };
    Ok(CampaignPlan::new(CampaignPlanFields {
        plan_id: row.text("plan_id")?,
        campaign_id: row.text("campaign_id")?,
        package_lock_id: row.text("package_lock_id")?,
        source_session_id: row.text("source_session_id")?,
        content_sha256: row.text("content_sha256")?,
        content: Json::Object(session_payload(&row.text("content_json")?)?),
        provenance_evidence_ids: provenance,
        validation_outcome: parse(
            &row.text("validation_outcome")?,
            PlanValidationOutcome::parse,
            "PlanValidationOutcome",
        )?,
        acceptance_status: parse(
            &row.text("acceptance_status")?,
            PlanAcceptanceStatus::parse,
            "PlanAcceptanceStatus",
        )?,
        plan_revision: row.int("plan_revision")?,
        resulting_campaign_revision: row.int("resulting_campaign_revision")?,
        payload_sha256: row.text("payload_sha256")?,
    })?)
}

/// `sqlite_session.read_plan`.
pub(crate) fn read_plan(connection: &Connection, plan_id: &str) -> StoreResult<Option<CampaignPlan>> {
    match first(connection, "SELECT * FROM campaign_plans WHERE plan_id = ?", &[&plan_id])? {
        Some((columns, values)) => plan_from_row(&Named { columns: &columns, values }).map(Some),
        None => Ok(None),
    }
}
