//! The GM response context's player-action reads, the application half: the canonical replay
//! (with private tool inputs projected and the owner's provisional state), the player action
//! context, the response context and the action sequence response results.
//!
//! A reply makes these reads one after another, so none loads the whole history: each asks the
//! store for its own part (`sylvia_store`'s `campaign_events_after`, `campaign_session_contexts`,
//! `response_window_actions`, `player_action_markers` and `actions_of`) as it is saved then. The
//! saved-outcome readers are [`crate::player_actions`] and [`crate::action_sequences`].

use super::narration::NarrationState;
use super::snapshots::engine_private_keys;
use crate::action_sequences;
use crate::player_actions::player_action_record;
use std::collections::BTreeSet;
use std::sync::Arc;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{CampaignSnapshot, CanonicalReplay};
use sylvia_domain::player_actions::PLAYER_ACTION_ORIGIN;
use sylvia_domain::session::ContentKind;
use sylvia_domain::session::SessionMessageKind;
use sylvia_store::{AuthorityStore, StoreHandle, StoreResult};

/// The parameters of every action and tool call of a package with engine-private state are hidden
/// from readers; the stored bytes stay as they are.
pub fn project_private_tool_inputs(
    store: &AuthorityStore,
    mut snapshot: CampaignSnapshot,
) -> StoreResult<CampaignSnapshot> {
    project_private_records(
        store,
        &snapshot.state.package_lock,
        &mut snapshot.actions,
        &mut snapshot.events,
    )?;
    Ok(snapshot)
}

/// The snapshot's or display snapshot's actions and events without private tool inputs.
pub(super) fn project_private_records(
    store: &AuthorityStore,
    lock: &sylvia_domain::authority::PackageLock,
    actions: &mut [sylvia_domain::authority::ActionRecord],
    events: &mut [sylvia_domain::authority::CanonicalEvent],
) -> StoreResult<()> {
    let private_keys = engine_private_keys(store, lock)?;
    super::snapshots::hide_private_tool_inputs(lock, &private_keys, actions, events);
    Ok(())
}

/// The canonical events after the acknowledged sequence, the owner's provisional state and the high
/// water mark.
pub async fn canonical_replay(
    store: &StoreHandle,
    narration: &NarrationState,
    campaign_id: &str,
    acknowledged_sequence: i64,
) -> StoreResult<CanonicalReplay> {
    let _operation = store.operation()?;
    canonical_replay_in_operation(store, narration, campaign_id, acknowledged_sequence, None).await
}

/// The replay for an operation that already holds the owner's operation guard
/// (`reconnect_narration`), up to the `presented` sequence when one is given.
pub(super) async fn canonical_replay_in_operation(
    store: &StoreHandle,
    narration: &NarrationState,
    campaign_id: &str,
    acknowledged_sequence: i64,
    presented: Option<i64>,
) -> StoreResult<CanonicalReplay> {
    if acknowledged_sequence < 0 {
        return Err(sylvia_store::error::value_error("Acknowledged canonical sequence cannot be negative"));
    }
    let id = campaign_id.to_owned();
    let (head, events) = store
        .call(move |store| {
            let (head, mut events) = store.campaign_events_after(&id, acknowledged_sequence)?;
            project_private_records(store, &head.state.package_lock, &mut [], &mut events)?;
            Ok((head, events))
        })
        .await?;
    Ok(CanonicalReplay {
        canonical: events
            .into_iter()
            .filter(|event| presented.is_none_or(|point| event.sequence <= point))
            .collect(),
        provisional: narration.provisional_projection(campaign_id),
        high_water: head.last_event_sequence,
    })
}

/// The saved response batch's actions: its explicit `player_action_ids`, else the response window
/// up to its `canonical_start_sequence`, else its one `player_action_id`.
fn response_action_ids(
    store: &AuthorityStore,
    campaign_id: &str,
    basis: &JsonMap,
) -> StoreResult<Vec<String>> {
    if let Some(Json::Array(identities)) = basis.get("player_action_ids") {
        return Ok(identities.iter().filter_map(|key| key.as_str().map(str::to_owned)).collect());
    }
    // `isinstance(boundary, int)`: a boolean is an integer too.
    let boundary = match basis.get("canonical_start_sequence") {
        Some(Json::Bool(flag)) => Some(i64::from(*flag)),
        Some(Json::Number(number)) => number.as_i64(),
        _ => None,
    };
    if let Some(boundary) = boundary {
        return store.response_window_actions(campaign_id, &[], Some(boundary));
    }
    Ok(match basis.get("player_action_id") {
        Some(Json::String(key)) => vec![key.clone()],
        _ => Vec::new(),
    })
}

/// The actions saved responses already answer, and the narration attempts that are those responses.
pub(super) fn player_response_reservations(
    store: &AuthorityStore,
    campaign_id: &str,
) -> StoreResult<(BTreeSet<String>, BTreeSet<String>)> {
    let (mut reserved, mut attempts) = (BTreeSet::new(), BTreeSet::new());
    let contexts = store.campaign_session_contexts(
        campaign_id,
        &["player_action_response", "player_action_response_retry", "gm_turn_activity", "action_sequence"],
    )?;
    for context in &contexts {
        // `{message.message_id: message ...}`: a repeated identity keeps its first place, last value.
        let mut requests: Vec<(&str, &JsonMap)> = Vec::new();
        for message in &context.messages {
            if message.kind() == SessionMessageKind::Evidence
                && message.content_kind() == Some(ContentKind::PlayerActionResponse)
            {
                match requests.iter_mut().find(|(id, _)| *id == message.message_id()) {
                    Some(entry) => entry.1 = message.content(),
                    None => requests.push((message.message_id(), message.content())),
                }
            }
        }
        for (_, content) in &requests {
            reserved.extend(response_action_ids(store, campaign_id, content)?);
            if let Some(Json::String(attempt)) = content.get("attempt_id") {
                attempts.insert(attempt.clone());
            }
        }
        for message in &context.messages {
            let content = message.content();
            let follows = matches!(
                message.content_kind(),
                Some(ContentKind::PlayerActionResponseRetry | ContentKind::GmTurnActivity)
            );
            let basis = content.get("basis_message_id").and_then(Json::as_str);
            if message.kind() == SessionMessageKind::Evidence
                && follows
                && basis.is_some_and(|basis| requests.iter().any(|(id, _)| *id == basis))
            {
                if let Some(Json::String(attempt)) = content.get("attempt_id") {
                    attempts.insert(attempt.clone());
                }
            }
        }
    }
    let (queue_reserved, queue_attempts) = action_sequences::response_reservations(store, &contexts)?;
    reserved.extend(queue_reserved);
    attempts.extend(queue_attempts);
    Ok((reserved, attempts))
}

/// The saved outcomes of those of `action_ids` the player started, in the order they were saved.
fn player_action_records(
    store: &AuthorityStore,
    campaign_id: &str,
    action_ids: &[&str],
) -> StoreResult<Vec<JsonMap>> {
    let actions = store.actions_of(campaign_id, action_ids)?;
    let markers = store.player_action_markers(campaign_id, action_ids, PLAYER_ACTION_ORIGIN)?;
    let origin_of = |action_id: &str| {
        markers.iter().find(|marker| marker["action_id"].as_str() == Some(action_id))?["origin"].as_object()
    };
    Ok(actions
        .iter()
        .filter_map(|action| Some(player_action_record(action, origin_of(&action.action_id)?)))
        .collect())
}

/// The saved outcomes since the last ordinary GM narration that no saved response has answered yet.
pub async fn player_action_context(store: &StoreHandle, campaign_id: &str) -> StoreResult<Vec<JsonMap>> {
    let _operation = store.operation()?;
    let id = campaign_id.to_owned();
    store.call(move |store| player_action_context_on(store, &id)).await
}

/// The actions since the last ordinary GM narration: a saved response's own words don't count.
fn unanswered_window(
    store: &AuthorityStore,
    campaign_id: &str,
    response_attempts: BTreeSet<String>,
) -> StoreResult<Vec<String>> {
    store.response_window_actions(campaign_id, &response_attempts.into_iter().collect::<Vec<_>>(), None)
}

/// `player_action_context(campaign_id)` on the store thread.
fn player_action_context_on(store: &AuthorityStore, id: &str) -> StoreResult<Vec<JsonMap>> {
    let (reserved, response_attempts) = player_response_reservations(store, id)?;
    let recent = unanswered_window(store, id, response_attempts)?;
    let pending: Vec<&str> =
        recent.iter().map(String::as_str).filter(|action_id| !reserved.contains(*action_id)).collect();
    player_action_records(store, id, &pending)
}

/// The saved player action a response request in its own GM session answers. Refused when the
/// action is another session's or missing, when an automatic response was not what the Ruleset
/// asked for, when a response was already requested, and when Sylvia has already answered it.
pub async fn player_action_response_basis(
    store: &StoreHandle,
    session_id: &str,
    action_id: &str,
    automatic: bool,
) -> StoreResult<JsonMap> {
    let _operation = store.operation()?;
    let (session_id, action_id) = (session_id.to_owned(), action_id.to_owned());
    store
        .call(move |store| {
            let session = super::content_reads::active_dm_session(store, &session_id)?;
            let campaign_id = session.campaign_id().unwrap_or_default().to_owned();
            let record = player_action_records(store, &campaign_id, &[&action_id])?.pop();
            let rejected = |message: &str, code: &str| -> sylvia_store::StoreError {
                sylvia_domain::DomainError::command_rejected_with(message, code, Vec::new()).into()
            };
            let origin = record.as_ref().and_then(|record| record.get("origin")).and_then(Json::as_object);
            let own = |origin: &JsonMap| match origin.get("session_id") {
                None | Some(Json::Null) => true,
                Some(found) => found == &Json::from(session_id.as_str()),
            };
            let (Some(record), Some(origin)) = (&record, origin) else {
                return Err(rejected("The saved player action is unavailable to this session", "command_rejected"));
            };
            if !own(origin) {
                return Err(rejected("The saved player action is unavailable to this session", "command_rejected"));
            }
            let response = origin.get("policy").and_then(Json::as_object).and_then(|policy| policy.get("response"));
            if automatic && response != Some(&Json::from("automatic")) {
                return Err(rejected("The Ruleset did not request an automatic response", "command_rejected"));
            }
            let (reserved, response_attempts) = player_response_reservations(store, &campaign_id)?;
            if reserved.contains(&action_id) {
                return Err(rejected(
                    "A response was already requested for this action; use Retry response if it was interrupted",
                    "player_action_response_started",
                ));
            }
            if !unanswered_window(store, &campaign_id, response_attempts)?.contains(&action_id) {
                return Err(rejected("Sylvia has already responded to this action", "command_rejected"));
            }
            Ok(record.clone())
        })
        .await
}

/// Exactly the saved outcomes one response is assigned, retries included.
pub async fn player_action_response_context(
    store: &StoreHandle,
    campaign_id: &str,
    basis: &JsonMap,
) -> StoreResult<Vec<JsonMap>> {
    let _operation = store.operation()?;
    let (id, basis) = (campaign_id.to_owned(), Arc::new(basis.clone()));
    store
        .call(move |store| {
            let identities = response_action_ids(store, &id, &basis)?;
            player_action_records(store, &id, &identities.iter().map(String::as_str).collect::<Vec<_>>())
        })
        .await
}

pub async fn action_sequence_response_results(
    store: &StoreHandle,
    session_id: &str,
    basis_message_id: Option<&str>,
) -> StoreResult<Vec<JsonMap>> {
    let _operation = store.operation()?;
    let (session_id, basis) = (session_id.to_owned(), basis_message_id.map(str::to_owned));
    store.call(move |store| action_sequences::response_results(store, &session_id, basis.as_deref())).await
}
