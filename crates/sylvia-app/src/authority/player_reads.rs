//! The GM response context's player-action reads, the application half: the canonical replay
//! (with private tool inputs projected and the owner's provisional state), the player action
//! context, the response context and the action sequence response results.
//!
//! A reply makes these reads one after another, so none loads the whole history: each asks the
//! store for its own part (`sylvia_store`'s `campaign_events_after`, its chats' ends,
//! `response_window_actions`, `player_action_markers` and `actions_of`) as it is saved then. The
//! saved-outcome readers are [`crate::player_actions`] and [`crate::action_sequences`].

use super::narration::NarrationState;
use super::snapshots::engine_private_keys;
use super::unanswered::{recent_actions, response_action_ids, was_requested};
use crate::action_sequences;
use crate::player_actions::player_action_record;
use std::sync::Arc;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{CampaignSnapshot, CanonicalReplay};
use sylvia_domain::player_actions::PLAYER_ACTION_ORIGIN;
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

/// `player_action_context(campaign_id)` on the store thread.
fn player_action_context_on(store: &AuthorityStore, id: &str) -> StoreResult<Vec<JsonMap>> {
    player_action_records(store, id, &recent_actions(store, id)?.unanswered())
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
            let recent = recent_actions(store, &campaign_id)?;
            let is_recent = recent.actions.contains(&action_id);
            if recent.reserved.contains(&action_id)
                || (!is_recent && was_requested(store, &campaign_id, &action_id)?)
            {
                return Err(rejected(
                    "A response was already requested for this action; use Retry response if it was interrupted",
                    "player_action_response_started",
                ));
            }
            if !is_recent {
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
