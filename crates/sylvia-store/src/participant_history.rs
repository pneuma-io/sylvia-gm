//! `participant_history.participant_data_history`: former live character data, recovered from
//! committed `participant_updated` consequences and from the values a rules update corrected.

use crate::error::{json_error, value_error, StoreError, StoreResult};
use crate::packages::activation_corrections;
use crate::rows::{named_rows, stored_text, value_int, Named};
use rusqlite::Connection;
use sylvia_base::{CodedError, Json, JsonMap};
use sylvia_domain::corrections::{CorrectedRecord, ValueCorrection};

fn discontinuous() -> StoreError {
    value_error("Participant update history is discontinuous")
}

/// What each rules update corrected on this sheet, by its revision, the latest first.
fn sheet_corrections(
    connection: &Connection,
    campaign_id: &str,
    participant_id: &str,
) -> StoreResult<Vec<(i64, Vec<ValueCorrection>)>> {
    let (columns, rows) = named_rows(
        connection,
        "SELECT resulting_revision, result_json FROM package_activations \
         WHERE campaign_id = ? AND status = 'committed' ORDER BY resulting_revision DESC",
        &[&campaign_id],
    )?;
    let mut found = Vec::new();
    for values in rows {
        let row = Named { columns: &columns, values };
        let mut corrections = activation_corrections(&row)?;
        corrections.retain(|correction| {
            matches!(&correction.record, CorrectedRecord::Sheet { participant_id: id } if id == participant_id)
        });
        if !corrections.is_empty() {
            found.push((row.int("resulting_revision")?, corrections));
        }
    }
    Ok(found)
}

/// The sheet as it was before `corrections`, added to its earlier values.
fn undo_corrections(values: &mut Vec<Json>, corrections: &[ValueCorrection]) -> StoreResult<()> {
    let mut before = values.last().cloned().unwrap_or(Json::Null);
    if !corrections.iter().rev().all(|correction| correction.undo(&mut before)) {
        return Err(discontinuous());
    }
    values.push(before);
    Ok(())
}

/// `current` first, then each earlier value, walking the contiguous reverse history.
pub(crate) fn participant_data_history(
    connection: &Connection,
    campaign_id: &str,
    participant_id: &str,
    current: JsonMap,
) -> StoreResult<Vec<Json>> {
    let mut values = vec![Json::Object(current)];
    let mut corrected = sheet_corrections(connection, campaign_id, participant_id)?.into_iter().peekable();
    let rows = named_rows(
        connection,
        "SELECT e.safe_payload_json, a.resulting_revision FROM canonical_events e JOIN actions a \
         ON a.campaign_id = e.campaign_id AND a.action_id = e.action_id \
         WHERE e.campaign_id = ? AND e.event_type = 'consequence' \
         AND a.status = 'committed' ORDER BY e.sequence DESC",
        &[&campaign_id],
    )?
    .1;
    for row in rows {
        let payload = sylvia_base::json::loads(&stored_text(&row[0])?).map_err(json_error)?;
        // Anything but an object is a fault. (The stored-authority verifier refuses such event
        // payloads first.)
        let Json::Object(payload) = payload else {
            let class = match payload {
                Json::Array(_) => "list",
                Json::String(_) => "str",
                Json::Bool(_) => "bool",
                Json::Null => "NoneType",
                Json::Number(ref number) if number.is_f64() => "float",
                Json::Number(_) => "int",
                Json::Object(_) => unreachable!(),
            };
            return Err(StoreError::Coded(
                CodedError::new("internal_error", format!("'{class}' object has no attribute 'get'"))
                    .with_error_type("AttributeError"),
            ));
        };
        if payload.get("kind") != Some(&Json::String("participant_updated".into()))
            || payload.get("participant_id") != Some(&Json::String(participant_id.into()))
        {
            continue;
        }
        let revision = value_int(&row[1]).ok_or_else(discontinuous)?;
        while let Some((_, corrections)) = corrected.next_if(|(corrected_at, _)| *corrected_at > revision) {
            undo_corrections(&mut values, &corrections)?;
        }
        let last = values.last().cloned().unwrap_or(Json::Null);
        let after_matches = payload.get("after").is_some_and(|after| after == &last);
        let Some(before @ Json::Object(_)) = payload.get("before") else {
            return Err(discontinuous());
        };
        if !after_matches {
            return Err(discontinuous());
        }
        values.push(before.clone());
    }
    for (_, corrections) in corrected {
        undo_corrections(&mut values, &corrections)?;
    }
    Ok(values)
}
