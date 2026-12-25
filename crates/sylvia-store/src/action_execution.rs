//! The store reads and writes an action's execution makes before its commit: the action basis,
//! the declared package tool, whether the mutations are owned (which the commit checks again),
//! and the transport alias. The pending mechanics choices are [`crate::mechanics_choices`].

use crate::actions::{owner_for_mutation, validate_participant_mutations, MutationActor};
use crate::authority_store::AuthorityStore;
use crate::error::{idempotency_conflict, rejected, StoreError, StoreResult};
use crate::json_text::load_payload;
use crate::rows::{named_rows, stored_text, Named};
use crate::schema::CAMPAIGN_SCHEMA_VERSION;
use rusqlite::types::Value;
use sylvia_base::CodedError;
use sylvia_domain::authority::{
    ActionReceipt, ActionStatus, CampaignRecord, MechanicOutcome, PackageLock, Participant, TurnStatus,
};
use sylvia_domain::package_library::ToolDeclaration;

/// What an action is admitted against.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionBasis {
    pub campaign: CampaignRecord,
    pub turn_status: TurnStatus,
    pub state: sylvia_base::JsonMap,
    pub package_lock: PackageLock,
    pub participants: Vec<Participant>,
}

fn receipt(campaign_id: &str, action_id: &str, row: &Named<'_>) -> StoreResult<ActionReceipt> {
    let status = row.text("status")?;
    Ok(ActionReceipt {
        campaign_id: campaign_id.to_owned(),
        action_id: action_id.to_owned(),
        status: ActionStatus::parse(&status)
            .ok_or_else(|| crate::error::value_error(format!("'{status}' is not a valid ActionStatus")))?,
        result: load_payload(&row.text("result_json")?)?,
        resulting_revision: row.int("resulting_revision")?,
    })
}

impl AuthorityStore {
    /// The last thing the rules did in the campaign: the operation and its receipt.
    pub fn last_action(&self, campaign_id: &str) -> StoreResult<Option<(String, ActionReceipt)>> {
        let connection = self.connect_read_only()?;
        let (columns, rows) = named_rows(
            &connection,
            "SELECT * FROM actions WHERE campaign_id = ? ORDER BY resulting_revision DESC LIMIT 1",
            &[&campaign_id],
        )?;
        let Some(values) = rows.into_iter().next() else { return Ok(None) };
        let row = Named { columns: &columns, values };
        Ok(Some((row.text("tool_name")?, receipt(campaign_id, &row.text("action_id")?, &row)?)))
    }

    /// The campaign, its TURN's status, its state, its lock and its participants.
    pub fn action_basis(&self, campaign_id: &str, turn_id: &str) -> StoreResult<ActionBasis> {
        let connection = self.connect()?;
        let (columns, campaigns) =
            named_rows(&connection, "SELECT * FROM campaigns WHERE campaign_id = ?", &[&campaign_id])?;
        let Some(values) = campaigns.into_iter().next() else {
            return Err(rejected("Campaign is unavailable", "command_rejected"));
        };
        let campaign = crate::guided::campaign_record(&Named { columns: &columns, values })?;
        let turn = named_rows(
            &connection,
            "SELECT status FROM turns WHERE campaign_id = ? AND turn_id = ?",
            &[&campaign_id, &turn_id],
        )?
        .1;
        let Some(turn) = turn.into_iter().next() else {
            return Err(rejected("TURN is unavailable", "command_rejected"));
        };
        let status = stored_text(&turn[0])?;
        let turn_status = TurnStatus::parse(&status)
            .ok_or_else(|| crate::error::value_error(format!("'{status}' is not a valid TurnStatus")))?;
        let state = crate::snapshots::read_state(&connection, campaign_id)?;
        let version: i64 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let has_f5 = version == CAMPAIGN_SCHEMA_VERSION;
        let package_lock = crate::stored::read_lock(&connection, campaign_id)?;
        let (columns, rows) = named_rows(
            &connection,
            "SELECT * FROM participants WHERE campaign_id = ? ORDER BY participant_id",
            &[&campaign_id],
        )?;
        let participants = rows
            .into_iter()
            .map(|values| crate::snapshots::participant(&Named { columns: &columns, values }, has_f5))
            .collect::<StoreResult<Vec<_>>>()?;
        Ok(ActionBasis { campaign, turn_status, state, package_lock, participants })
    }

    pub fn declared_package_tool(
        &self,
        package_id: &str,
        version: &str,
        sha256: &str,
        tool_name: &str,
    ) -> StoreResult<Option<ToolDeclaration>> {
        crate::catalog_reads::declared_tool(&*self.connect()?, (package_id, version, sha256, tool_name))
    }

    /// Whether every captured state mutation's namespace is the acting package's to write, and
    /// every live character replacement keeps its owning exact Ruleset and schema
    /// (`actions::validate_participant_mutations`). A campaign schema behind the current
    /// one is advanced first when there are either.
    pub fn mechanic_mutations_are_owned(
        &self,
        campaign_id: &str,
        package_id: &str,
        package_version: &str,
        package_sha256: &str,
        outcome: &MechanicOutcome,
    ) -> StoreResult<bool> {
        let refusal = self.mechanic_mutations_refusal(
            campaign_id,
            package_id,
            package_version,
            package_sha256,
            outcome,
        )?;
        Ok(refusal.is_none())
    }

    /// Why this package's captured mutations can't be saved, by the rule
    /// [`mechanic_mutations_are_owned`](Self::mechanic_mutations_are_owned) answers yes or no to.
    pub fn mechanic_mutations_refusal(
        &self,
        campaign_id: &str,
        package_id: &str,
        package_version: &str,
        package_sha256: &str,
        outcome: &MechanicOutcome,
    ) -> StoreResult<Option<CodedError>> {
        if !outcome.mutations.is_empty() || !outcome.participant_mutations.is_empty() {
            let connection = self.connect()?;
            connection.execute_batch("BEGIN IMMEDIATE")?;
            let advanced = self.ensure_campaign_schema(&connection).and_then(|()| {
                connection.execute_batch("COMMIT")?;
                Ok(())
            });
            if advanced.is_err() && !connection.is_autocommit() {
                let _ = connection.execute_batch("ROLLBACK");
            }
            advanced?;
        }
        let connection = self.connect_read_only()?;
        let actor = MutationActor { campaign_id, package_id, package_version, package_sha256 };
        let checked = outcome
            .mutations
            .iter()
            .try_for_each(|mutation| owner_for_mutation(&connection, &actor, &mutation.namespace).map(drop))
            .and_then(|()| validate_participant_mutations(&connection, &actor, outcome));
        match checked {
            Ok(()) => Ok(None),
            // `except CommandRejected: return False`, which takes its subclasses too.
            Err(StoreError::Coded(error)) if is_command_rejected(error.error_type) => Ok(Some(error)),
            Err(error) => Err(error),
        }
    }

    /// A new transport key reserved for a durable action's replay.
    pub fn bind_transport_alias(
        &self,
        campaign_id: &str,
        action_id: &str,
        idempotency_key: &str,
        payload_hash: &str,
    ) -> StoreResult<ActionReceipt> {
        let connection = self.connect()?;
        let outcome = (|| -> StoreResult<ActionReceipt> {
            connection.execute_batch("BEGIN IMMEDIATE")?;
            crate::rows::require_active_campaign(&connection, campaign_id)?;
            let (columns, existing) = named_rows(
                &connection,
                "SELECT payload_hash, action_id, status, result_json, resulting_revision \
                 FROM idempotency_records WHERE campaign_id = ? AND idempotency_key = ?",
                &[&campaign_id, &idempotency_key],
            )?;
            if let Some(values) = existing.into_iter().next() {
                let row = Named { columns: &columns, values };
                if row.text("payload_hash")? != payload_hash || row.text("action_id")? != action_id {
                    return Err(idempotency_conflict("Idempotency key payload does not match"));
                }
                connection.execute_batch("ROLLBACK")?;
                return receipt(campaign_id, action_id, &row);
            }
            let (columns, actions) = named_rows(
                &connection,
                "SELECT payload_hash, status, result_json, resulting_revision FROM actions \
                 WHERE campaign_id = ? AND action_id = ?",
                &[&campaign_id, &action_id],
            )?;
            let Some(values) = actions.into_iter().next() else {
                return Err(idempotency_conflict("Action identity payload does not match"));
            };
            let row = Named { columns: &columns, values };
            if row.text("payload_hash")? != payload_hash {
                return Err(idempotency_conflict("Action identity payload does not match"));
            }
            let receipt = receipt(campaign_id, action_id, &row)?;
            let resulting: Value = row.get("resulting_revision")?.clone();
            connection.execute(
                "INSERT INTO idempotency_records VALUES (?, ?, ?, ?, ?, ?, ?)",
                rusqlite::params![
                    campaign_id,
                    idempotency_key,
                    payload_hash,
                    action_id,
                    row.text("status")?,
                    row.text("result_json")?,
                    resulting,
                ],
            )?;
            connection.execute_batch("COMMIT")?;
            Ok(receipt)
        })();
        if !connection.is_autocommit() {
            let _ = connection.execute_batch("ROLLBACK");
        }
        outcome
    }
}

/// Whether an error class is `CommandRejected` or one of its subclasses. Every
/// store rejection carries its class (`DomainError::rejection` always sets it), so an untyped
/// coded error is not one, and propagates.
fn is_command_rejected(error_type: Option<&str>) -> bool {
    matches!(error_type, Some("CommandRejected" | "MechanicsRejected" | "RulesetPreconditionRejected"))
}
