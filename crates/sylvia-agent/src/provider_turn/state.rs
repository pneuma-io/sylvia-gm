//! The state shared by the GM turn's phases.

use crate::provider_session::tagged::Tagged;
use crate::stateless_mcp::ModelMechanicsTool;
use indexmap::{IndexMap, IndexSet};
use sylvia_app::actor_decisions::ActorDecisionRequest;
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::authority::{CampaignSnapshot, ModelDecisionBoundary, ModelToolBehavior, Participant};
use sylvia_domain::session::SessionMessage;

/// `TurnObligations`: independent obligations kept at their exchange or round boundary.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TurnObligations {
    /// Held narration still needs a Campaign File disposition.
    pub buffered_narration_needs_disposition: bool,
    /// A settled Campaign File still needs its player-facing narration.
    pub campaign_file_narration_pending: bool,
    /// The next model result must settle held Campaign File work.
    pub force_campaign_file_update: bool,
    /// A rejected required call still needs correction in this exchange.
    pub pending_failed_tool_call: bool,
    /// A declared player intention remains unresolved across rounds.
    pub player_intent_pending: bool,
    /// This round must resolve the player's pending intention.
    pub player_intent_resolution_required: bool,
    /// The GM must review the current engine transition before continuing.
    pub engine_transition_review_pending: bool,
    /// Provisional tool prose from this exchange remains unreviewed.
    pub provisional_tool_prose_pending: bool,
}

/// `TurnProgress`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TurnProgress {
    /// The current disposition is settled; new work can invalidate it.
    pub campaign_file_disposition_in_exchange: bool,
    /// This exchange has committed authoritative work.
    pub any_commit_in_exchange: bool,
    /// This exchange has committed a Campaign File update.
    pub campaign_file_commit_in_exchange: bool,
    /// This tool batch has already submitted a state-changing call.
    pub state_changing_call_submitted: bool,
    /// The current tool batch contains a rejected or failed call.
    pub round_failed: bool,
    /// A saved or current action sequence stopped before completing.
    pub sequence_execution_stopped: bool,
}

/// `TurnDecisions`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TurnDecisions {
    /// This round must finish a Ruleset decision owned by the GM.
    pub gm_boundary_decision: bool,
    /// This round narrates at a Ruleset boundary owned by the player.
    pub player_boundary_narration: bool,
}

/// `_ToolCallAssembly`: one streamed tool call as it is assembled.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolCallAssembly {
    pub call_id: String,
    pub name: String,
    pub arguments: String,
}

/// `ProviderTurnState`: the turn's shared locals. Its three groups are always assigned.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TurnLocals {
    pub actor_request: Option<ActorDecisionRequest>,
    pub aliases: IndexMap<String, ModelMechanicsTool>,
    pub assemblies: IndexMap<i64, ToolCallAssembly>,
    pub assembly: ToolCallAssembly,
    pub assistant_reasoning: Vec<String>,
    pub assistant_text: Vec<String>,
    pub basis_message_id: Option<String>,
    pub behavior: Option<ModelToolBehavior>,
    pub buffered_narration: Option<String>,
    pub buffered_raw_response_blocks: Option<Vec<JsonMap>>,
    pub buffered_response_blocks: Option<Vec<JsonMap>>,
    pub campaign_file_disposition_supported: bool,
    pub campaign_file_mutation_attempted: bool,
    pub campaign_id: String,
    pub canonical_player_narration: Vec<JsonMap>,
    pub catalog_tool: Option<ModelMechanicsTool>,
    pub committed_action_ids: IndexSet<String>,
    pub context_fields: JsonMap,
    pub context_owner: Option<JsonMap>,
    pub current_application_controls: Vec<JsonMap>,
    pub current_catalog: Vec<ModelMechanicsTool>,
    pub current_player_action: Option<String>,
    pub current_player_message: Option<SessionMessage>,
    pub current_user_wire_text: Option<String>,
    pub decision_boundary: Option<ModelDecisionBoundary>,
    pub direct_response: bool,
    pub discovery_id: String,
    pub empty_collection_paths: Vec<String>,
    pub empty_completion_corrections_used: i64,
    pub entity_display_names: IndexMap<String, String>,
    pub facts: Option<JsonMap>,
    pub finish_reason: String,
    pub inference_id: String,
    pub inference_messages: Vec<Tagged>,
    pub local_tool_failures: IndexSet<String>,
    pub local_tool_results: IndexMap<String, JsonMap>,
    pub max_empty_completion_corrections: i64,
    pub max_missing_required_tool_corrections: i64,
    pub max_private_deliberation_corrections: i64,
    pub max_rejected_tool_corrections: i64,
    pub max_repeated_response_corrections: i64,
    pub mechanics_action_ids: IndexMap<String, String>,
    pub mechanics_parameters: IndexMap<String, JsonMap>,
    pub mechanics_pre_entities: IndexMap<String, JsonMap>,
    pub mechanics_preparation_scopes: IndexMap<String, Json>,
    pub mechanics_tool_behaviors: IndexMap<String, ModelToolBehavior>,
    pub mechanics_tool_names: IndexMap<String, String>,
    pub messages: Vec<Tagged>,
    pub missing: Vec<String>,
    pub missing_required_tool_corrections_used: i64,
    pub mutation_attempted_before_call: bool,
    pub narration: String,
    pub native_assistant_content: Option<Vec<JsonMap>>,
    pub native_chat_metadata: Option<JsonMap>,
    pub ooc_ack_missing: bool,
    pub ooc_ack_required: bool,
    pub opening_footing: Option<JsonMap>,
    pub opening_request: bool,
    pub ordered: Vec<ToolCallAssembly>,
    pub parameters: JsonMap,
    pub parameters_establish_changes: bool,
    pub participant_ooc_only: bool,
    pub participants: Vec<Participant>,
    pub pending_boundary: Option<ModelDecisionBoundary>,
    pub pending_narration_facts: Vec<JsonMap>,
    pub post_commit_tool_required: bool,
    pub post_mechanics_recovery: bool,
    pub previous_player_action: Option<String>,
    pub previous_player_facing_response: Option<String>,
    pub private_deliberation_correction_message: Option<JsonMap>,
    pub private_deliberation_corrections_used: i64,
    pub provider_round: i64,
    pub provider_tool_call_required: bool,
    pub provider_tool_schemas: IndexMap<String, JsonMap>,
    pub rejected_tool_corrections_used: i64,
    pub repeated_response_corrections_used: i64,
    pub required_tool_call_correction_message: Option<JsonMap>,
    pub required_tool_failures: IndexSet<String>,
    pub required_transitions: Vec<ModelMechanicsTool>,
    pub resumed_messages: Vec<Tagged>,
    /// `object`: the revised narration argument as the model sent it.
    pub revised_narration: Json,
    pub revised_narration_supplied: bool,
    pub revised_raw_blocks: Option<Vec<JsonMap>>,
    pub round_finish_reason: Option<String>,
    pub round_has_non_narrative_call: bool,
    pub saved_sequence_results: Vec<JsonMap>,
    pub selected_raw_blocks: Option<Vec<JsonMap>>,
    pub sequence_narration_facts: Vec<JsonMap>,
    pub settled_narration: Option<String>,
    pub snapshot: Option<CampaignSnapshot>,
    pub tools: Vec<JsonMap>,
    pub unsupported_speakers: bool,
    pub update: JsonMap,
}

/// `ProviderTurnState`: the three obligation groups (always assigned) and the turn locals.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProviderTurnState {
    pub obligations: TurnObligations,
    pub progress: TurnProgress,
    pub decisions: TurnDecisions,
    pub locals: TurnLocals,
}

/// A value an earlier step of the tool call chose; its absence is the owner's internal fault.
pub fn chosen<'a, T>(value: &'a Option<T>, what: &str) -> CodedResult<&'a T> {
    value
        .as_ref()
        .ok_or_else(|| CodedError::new("internal_error", format!("the tool call has no {what} yet")))
}
