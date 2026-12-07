//! Stop Session's settlement of a stopped attempt that followed a committed action (#779), for
//! `actions::stop_turn` and `sessions::resume_agent_session`. A leaf module: it reads and writes
//! `narration_interruptions` directly, so neither caller depends on `interruptions`.

use crate::error::StoreResult;
use rusqlite::{params, Connection};

/// Settle each retryable interruption that follows a committed action on a TURN that `turns`
/// selects (an SQL condition on `turns`' columns, bound after `campaign_id` to `turn_params`).
/// Neither a Retry nor new input could carry such a stopped attempt on once its TURN is
/// completed: a continuation's mechanics need an open TURN, and the action belongs to this one.
/// So the attempt is resolved by its own identity (or the Retry already reserved for it) at its
/// action's last event, the form the startup integrity check accepts; what it committed stays.
/// The answer is the settled interruptions' ids.
pub(crate) fn settle_stopped_interruptions(
    connection: &Connection,
    campaign_id: &str,
    turns: &str,
    turn_params: &[&dyn rusqlite::ToSql],
) -> StoreResult<Vec<String>> {
    let mut bound: Vec<&dyn rusqlite::ToSql> = vec![&campaign_id, &campaign_id];
    bound.extend_from_slice(turn_params);
    let stopped: Vec<(String, String, Option<String>, String)> = connection
        .prepare(&format!(
            "SELECT interruption_id, failed_attempt_id, resolving_retry_id, last_action_id              FROM narration_interruptions WHERE campaign_id = ? AND status = 'retryable'              AND last_action_id IS NOT NULL AND turn_id IN              (SELECT turn_id FROM turns WHERE campaign_id = ? AND {turns}) ORDER BY rowid"
        ))?
        .query_map(bound.as_slice(), |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
        .collect::<Result<_, _>>()?;
    let mut settled = Vec::new();
    for (interruption_id, failed_attempt_id, resolving_retry_id, action_id) in stopped {
        let sequence: Option<i64> = connection.query_row(
            "SELECT MAX(sequence) FROM canonical_events WHERE campaign_id = ? AND action_id = ?",
            params![campaign_id, action_id],
            |row| row.get(0),
        )?;
        let Some(sequence) = sequence else { continue };
        connection.execute(
            "UPDATE narration_interruptions SET status = 'resolved', resolving_retry_id = ?,              resolved_sequence = ? WHERE campaign_id = ? AND interruption_id = ?",
            params![resolving_retry_id.unwrap_or(failed_attempt_id), sequence, campaign_id, interruption_id],
        )?;
        settled.push(interruption_id);
    }
    Ok(settled)
}
