//! A later state-changing call in one reply. A model may ask for several operations at once, such
//! as a monster's move, its attack and the end of its turn. The first runs from the round's
//! catalog. Each later one runs only as the next request's first call would: while the GM still
//! decides for the same actor, every earlier call of the reply was carried out, no engine
//! transition waits, and a freshly listed catalog still offers the operation. Otherwise it is not
//! run, nothing changes, and the model is told why and chooses again from the next request's tools.

use super::state::ProviderTurnState;
use crate::json_map::object;
use crate::provider_session::context::ProviderSessionAdapter;
use crate::session_loop::SessionProviderInput;
use crate::stateless_mcp::listing::OPEN_QUESTION_CATEGORY;
use crate::stateless_mcp::ModelMechanicsTool;
use serde_json::json;
use sylvia_base::{CodedResult, JsonMap};
use sylvia_domain::authority::{CanonicalEventType, ModelDecisionOwner, ModelToolBehavior};

/// Why a later call of a reply was not run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotRun {
    /// Only a GM's mechanic for one actor may follow another call of its reply.
    OneOperationPerSnapshot,
    /// An earlier call of the reply was refused, failed or was not run.
    EarlierCallNotCarriedOut,
    /// The decision moved to another actor, side or owner.
    DecisionMoved,
    /// The fresh catalog does not offer the operation, or an engine transition must run first.
    NoLongerOffered,
    /// The reply has handed the story back to the player ([`super::hand_back`]).
    StoryGoesBack,
}

impl NotRun {
    /// The result's `reason`; the original rule keeps none.
    pub fn reason(self) -> Option<&'static str> {
        match self {
            Self::OneOperationPerSnapshot => None,
            Self::EarlierCallNotCarriedOut => Some("earlier_call_not_carried_out"),
            Self::DecisionMoved => Some("decision_moved"),
            Self::NoLongerOffered => Some("no_longer_offered"),
            Self::StoryGoesBack => Some("story_goes_back"),
        }
    }

    /// The key of the result's instruction among the batch instructions.
    pub fn instruction_key(self) -> &'static str {
        match self {
            Self::OneOperationPerSnapshot => "superseded_by_catalog_refresh",
            Self::EarlierCallNotCarriedOut => "superseded_after_earlier_call",
            Self::DecisionMoved => "superseded_after_decision_moved",
            Self::NoLongerOffered => "superseded_no_longer_offered",
            Self::StoryGoesBack => "superseded_story_goes_back",
        }
    }

    /// The call's result.
    pub fn result(self) -> JsonMap {
        let mut result = object(vec![
            ("status", json!("superseded_by_catalog_refresh")),
            ("state_changed", json!(false)),
            ("instruction", json!(super::batch_texts::batch_instruction(self.instruction_key()))),
        ]);
        if let Some(reason) = self.reason() {
            result.insert("reason".into(), json!(reason));
        }
        result
    }
}

/// A mechanic the engine runs as an action: not a reference read, the narrative state or an
/// action-sequence operation, which keep one state-changing call per catalog snapshot.
fn is_mechanic(tool: &ModelMechanicsTool) -> bool {
    !matches!(tool.category.as_str(), "reference" | "narrative_state" | OPEN_QUESTION_CATEGORY)
        && !(tool.package_id == "sylvia.application" && tool.capability.starts_with("action_sequence."))
        && tool.model_behavior != ModelToolBehavior::RequiredEngineTransition
}

/// The freshly listed tool for the later call at `position` of the round's calls, whose round
/// tool is `tool`, or why it must not run.
pub async fn refreshed_later_tool(
    adapter: &ProviderSessionAdapter,
    state: &ProviderTurnState,
    input: &SessionProviderInput,
    tool: &ModelMechanicsTool,
    position: usize,
) -> CodedResult<Result<ModelMechanicsTool, NotRun>> {
    let Some(boundary) = state.locals.decision_boundary.as_ref() else {
        return Ok(Err(NotRun::OneOperationPerSnapshot));
    };
    let gm_actor_turn = state.decisions.gm_boundary_decision
        && boundary.owner == ModelDecisionOwner::Gm
        && boundary.preparation.is_none()
        && boundary.actor_id.is_some();
    if !gm_actor_turn || !is_mechanic(tool) || input.control.cancelled() {
        return Ok(Err(NotRun::OneOperationPerSnapshot));
    }
    let earlier = &state.locals.ordered[..position];
    let not_carried_out = earlier.iter().any(|assembly| {
        state.locals.local_tool_failures.contains(&assembly.call_id)
            || state.locals.local_tool_results.get(&assembly.call_id).is_some_and(|result| {
                result.get("status").and_then(|status| status.as_str())
                    == Some("superseded_by_catalog_refresh")
            })
    });
    if not_carried_out {
        return Ok(Err(NotRun::EarlierCallNotCarriedOut));
    }
    let owner = adapter.turn_owner()?;
    let campaign_id = state.locals.campaign_id.as_str();
    for assembly in earlier {
        let Some(action_id) = state.locals.mechanics_action_ids.get(&assembly.call_id) else { continue };
        let (_, events) = owner.campaign_action_events(campaign_id, action_id).await?;
        let terminal = events.iter().rev().find(|event| {
            event.action_id.as_deref() == Some(action_id.as_str())
                && matches!(
                    event.event_type,
                    CanonicalEventType::ActionCommitted | CanonicalEventType::ActionFailed
                )
        });
        if terminal.is_none_or(|event| event.event_type != CanonicalEventType::ActionCommitted) {
            return Ok(Err(NotRun::EarlierCallNotCarriedOut));
        }
    }
    if state.obligations.engine_transition_review_pending {
        return Ok(Err(NotRun::NoLongerOffered));
    }
    let after = owner.model_decision_boundary(campaign_id).await?;
    let same_decision = after.as_ref().is_some_and(|after| {
        after.owner == ModelDecisionOwner::Gm
            && after.preparation.is_none()
            && after.actor_id == boundary.actor_id
            && after.active_side_id == boundary.active_side_id
    });
    if !same_decision {
        return Ok(Err(NotRun::DecisionMoved));
    }
    let discovery_id = format!("mcp-discovery-{}", adapter.uuid_hex());
    let catalog = input.current_catalog(&discovery_id).await?;
    if catalog.iter().any(|listed| listed.model_behavior == ModelToolBehavior::RequiredEngineTransition) {
        return Ok(Err(NotRun::NoLongerOffered));
    }
    let ended = owner.turn_ends(campaign_id).await?;
    let named =
        |assembly: &super::state::ToolCallAssembly| state.locals.mechanics_tool_names.get(&assembly.call_id);
    if earlier.iter().filter_map(named).any(|name| ended.contains(name)) {
        // The turn the call was written for is over, even when the same actor is up again.
        return Ok(Err(NotRun::DecisionMoved));
    }
    let offered = catalog.into_iter().find(|listed| {
        listed.package_id == tool.package_id && listed.name == tool.name && is_mechanic(listed)
    });
    Ok(offered.ok_or(NotRun::NoLongerOffered))
}
