//! A GM-controlled actor's turn the player chose to leave. When the model could not finish such a
//! turn (an enemy's or a companion's), the player's choice to stop there ends it through the
//! Ruleset's first declared turn-end boundary tool, with no model call: the actor does nothing
//! more. This read names that tool; the GM turn runs it as an automatic action, and a refusal
//! leaves the turn as it was, for the GM to play as before.

use super::content_reads::catalog;
use super::turn_reads::model_decision_boundary;
use crate::package_mechanic::runtime_guarantees;
use crate::package_runtime::{parse_runtime, PACKAGE_RUNTIME_BYTE_LIMIT, PACKAGE_RUNTIME_PATH};
use sylvia_domain::authority::ModelDecisionOwner;
use sylvia_store::{AuthorityStore, StoreHandle, StoreResult};

/// The turn end a GM-controlled actor's left turn takes: the tool, its package and the actor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GmActorTurnEnd {
    pub package_id: String,
    pub tool_name: String,
    pub actor_id: String,
    pub actor_name: String,
}

/// The first turn-end boundary tool a runtime in the campaign's lock declares, with its package.
fn turn_end_tool(store: &AuthorityStore, campaign_id: &str) -> StoreResult<Option<(String, String)>> {
    let lock = store.current_package_lock(campaign_id)?;
    for entry in lock.package_lock.entries() {
        let (id, version, sha256) = (entry.package_id(), entry.version(), entry.sha256());
        let manifest = store.exact_package_manifest(id, version, sha256)?;
        if !manifest.files.iter().any(|file| file.path() == PACKAGE_RUNTIME_PATH) {
            continue;
        }
        let limit = PACKAGE_RUNTIME_BYTE_LIMIT as i64;
        let Some(bytes) = store.package_file_bytes(id, version, sha256, PACKAGE_RUNTIME_PATH, limit)? else {
            continue;
        };
        let Ok(runtime) = parse_runtime(id, &bytes) else { continue };
        let guarantees = runtime_guarantees(&runtime);
        if let Some(tool) = guarantees.and_then(|guarantees| guarantees.boundaries.turn_end.first().cloned())
        {
            return Ok(Some((id.to_owned(), tool)));
        }
    }
    Ok(None)
}

/// The turn end for the current decision boundary, when it is a GM-controlled actor's turn with no
/// mechanics choice waiting and the Ruleset declares a turn end the catalog offers now.
pub async fn gm_actor_turn_end(
    store: &StoreHandle,
    campaign_id: &str,
) -> StoreResult<Option<GmActorTurnEnd>> {
    let Some(boundary) = model_decision_boundary(store, campaign_id).await? else { return Ok(None) };
    let Some(actor_id) = boundary.actor_id.clone() else { return Ok(None) };
    if boundary.owner != ModelDecisionOwner::Gm || boundary.preparation.is_some() {
        return Ok(None);
    }
    let campaign = campaign_id.to_owned();
    let tool = store
        .call(move |store| {
            if store.pending_mechanics_action(&campaign)?.is_some() {
                return Ok(None);
            }
            turn_end_tool(store, &campaign)
        })
        .await?;
    let Some((package_id, tool_name)) = tool else { return Ok(None) };
    let offered = catalog(store, campaign_id, false).await?;
    if !offered.iter().any(|tool| tool.package_id == package_id && tool.name == tool_name) {
        return Ok(None);
    }
    let actor_name = boundary.actor_name.clone().unwrap_or_else(|| actor_id.clone());
    Ok(Some(GmActorTurnEnd { package_id, tool_name, actor_id, actor_name }))
}
