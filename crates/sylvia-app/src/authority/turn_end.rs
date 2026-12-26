//! A GM-controlled actor's turn the player chose to leave. When the model could not finish such a
//! turn (an enemy's or a companion's), the player's choice to stop there ends it through the
//! Ruleset's first declared turn-end boundary tool, with no model call: the actor does nothing
//! more. This read names that tool; the GM turn runs it as an automatic action, and a refusal
//! leaves the turn as it was, for the GM to play as before.

use super::content_reads::catalog;
use super::turn_reads::model_decision_boundary;
use crate::package_mechanic::runtime_guarantees;
use crate::package_runtime::{parse_runtime, PACKAGE_RUNTIME_BYTE_LIMIT, PACKAGE_RUNTIME_PATH};
use sylvia_base::Json;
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

/// The turn-end boundary tools a runtime in the campaign's lock declares, with its package.
fn turn_end_tools(store: &AuthorityStore, campaign_id: &str) -> StoreResult<Option<(String, Vec<String>)>> {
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
        let tools = runtime_guarantees(&runtime).map(|guarantees| guarantees.boundaries.turn_end.clone());
        if let Some(tools) = tools.filter(|tools| !tools.is_empty()) {
            return Ok(Some((id.to_owned(), tools)));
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
            turn_end_tools(store, &campaign)
        })
        .await?;
    let Some((package_id, tools)) = tool else { return Ok(None) };
    let Some(tool_name) = tools.into_iter().next() else { return Ok(None) };
    let offered = catalog(store, campaign_id, false).await?;
    if !offered.iter().any(|tool| tool.package_id == package_id && tool.name == tool_name) {
        return Ok(None);
    }
    let actor_name = boundary.actor_name.clone().unwrap_or_else(|| actor_id.clone());
    Ok(Some(GmActorTurnEnd { package_id, tool_name, actor_id, actor_name }))
}

/// A turn that is open: whose it is, and whether the player decides it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenTurn {
    pub actor_id: String,
    pub is_the_players: bool,
}

/// The turn that is open now: an actor has the decision, and one of the turn ends the Ruleset
/// declares is offered. `None` for a Ruleset that declares none.
pub async fn open_turn(store: &StoreHandle, campaign_id: &str) -> StoreResult<Option<OpenTurn>> {
    let Some(boundary) = model_decision_boundary(store, campaign_id).await? else { return Ok(None) };
    let Some(actor_id) = boundary.actor_id.filter(|_| boundary.preparation.is_none()) else {
        return Ok(None);
    };
    let campaign = campaign_id.to_owned();
    let Some((package_id, tools)) = store.call(move |store| turn_end_tools(store, &campaign)).await? else {
        return Ok(None);
    };
    let offered = catalog(store, campaign_id, false).await?;
    let open = offered.iter().any(|tool| tool.package_id == package_id && tools.contains(&tool.name));
    let is_the_players = boundary.owner == ModelDecisionOwner::Player;
    Ok(open.then_some(OpenTurn { actor_id, is_the_players }))
}

/// A GM-controlled actor's turn that is up, and the round it is in where the engine keeps the order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnUp {
    pub actor_id: String,
    pub round: Option<i64>,
}

/// The GM-controlled actor whose turn is up in play that goes by turns: the Ruleset declares what
/// ends one, or the engine keeps whose turn it is. A side that acts as one, in the order the GM
/// chooses, is no actor's turn. Neither is acting inside another's, as a creature that is made to
/// flee does: where the engine keeps whose turn it is, nobody else's is up.
pub async fn gm_turn_up(store: &StoreHandle, campaign_id: &str) -> StoreResult<Option<TurnUp>> {
    let Some(boundary) = model_decision_boundary(store, campaign_id).await? else { return Ok(None) };
    if boundary.owner != ModelDecisionOwner::Gm
        || boundary.preparation.is_some()
        || boundary.active_side_id.is_some()
    {
        return Ok(None);
    }
    let Some(actor_id) = boundary.actor_id else { return Ok(None) };
    let campaign = campaign_id.to_owned();
    store
        .call(move |store| {
            let state = store.campaign_head(&campaign)?.state.state;
            let mut kept_by_the_engine = state
                .iter()
                .filter(|(key, _)| key.ends_with(".combat"))
                .filter_map(|(_, combat)| Some((combat.get("current_actor")?.as_str()?, combat)))
                .peekable();
            if kept_by_the_engine.peek().is_none() {
                let by_turns = turn_end_tools(store, &campaign)?.is_some();
                return Ok(by_turns.then_some(TurnUp { actor_id, round: None }));
            }
            let kept = kept_by_the_engine.find(|(current, _)| *current == actor_id);
            let round = kept.map(|(_, combat)| combat.get("round").and_then(Json::as_i64));
            Ok(round.map(|round| TurnUp { actor_id, round }))
        })
        .await
}

/// The turn ends the campaign's Ruleset declares, none when it declares none.
pub async fn turn_ends(store: &StoreHandle, campaign_id: &str) -> StoreResult<Vec<String>> {
    let campaign = campaign_id.to_owned();
    let declared = store.call(move |store| turn_end_tools(store, &campaign)).await?;
    Ok(declared.map(|(_, tools)| tools).unwrap_or_default())
}
