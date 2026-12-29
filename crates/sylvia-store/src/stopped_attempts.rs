//! What stopping and resuming a session does to its stopped attempts: Stop Session's settlement of
//! one that followed a committed action, and Resume Session's move of the others to the campaign's
//! open TURN. A leaf module: it reads and writes `narration_interruptions` directly, so no caller
//! depends on `interruptions`.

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

/// Move each retryable interruption with no committed action to `turn_id`, where a Retry or new
/// input goes on from it. A Retry that ended without an answer is let go: what it said was saved on
/// the earlier TURN, and the integrity check wants a Retry's events on its interruption's TURN. The
/// words stay in the story, and the next Retry gets an identity of its own.
pub(crate) fn move_stopped_interruptions(
    connection: &Connection,
    campaign_id: &str,
    turn_id: &str,
) -> StoreResult<()> {
    connection.execute(
        "UPDATE narration_interruptions SET turn_id = ?, resolving_retry_id = NULL \
         WHERE campaign_id = ? AND status = 'retryable' AND last_action_id IS NULL AND turn_id != ?",
        params![turn_id, campaign_id, turn_id],
    )?;
    Ok(())
}

/// The retryable interruptions that were moved to another TURN with their Retry still named, though
/// it had spoken on the earlier one.
const MOVED_WITH_THEIR_RETRY: &str = "status = 'retryable' AND last_action_id IS NULL AND EXISTS \
     (SELECT 1 FROM canonical_events AS said \
     WHERE said.campaign_id = narration_interruptions.campaign_id \
     AND said.attempt_id = narration_interruptions.resolving_retry_id \
     AND said.turn_id != narration_interruptions.turn_id)";

/// Let go of each such Retry, as [`move_stopped_interruptions`] does: the integrity check refuses
/// these records, and nothing else about them is wrong. Data without any is only read.
pub(crate) fn let_go_of_moved_retries(connection: &Connection) -> StoreResult<()> {
    let found: bool = connection.query_row(
        &format!("SELECT EXISTS (SELECT 1 FROM narration_interruptions WHERE {MOVED_WITH_THEIR_RETRY})"),
        [],
        |row| row.get(0),
    )?;
    if found {
        connection.execute(
            &format!(
                "UPDATE narration_interruptions SET resolving_retry_id = NULL WHERE {MOVED_WITH_THEIR_RETRY}"
            ),
            [],
        )?;
    }
    Ok(())
}
