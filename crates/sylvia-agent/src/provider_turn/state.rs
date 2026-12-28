//! The state shared by the GM turn's phases.

use super::mistakes::Mistakes;
use crate::provider_session::tagged::Tagged;
use crate::stateless_mcp::ModelMechanicsTool;
use indexmap::{IndexMap, IndexSet};
use sylvia_app::actor_decisions::ActorDecisionRequest;
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::authority::{
    CampaignHead, ModelDecisionBoundary, ModelToolBehavior, Participant, PendingMechanicsAction,
};
use sylvia_domain::session::SessionMessage;

/// Independent obligations kept at their exchange or round boundary.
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
    /// The next automatic step is the GM's: the player set its question aside, or the rules refused
    /// it ([`RefusedStep`]). The engine does not take it again by itself.
    pub automatic_step_left_to_gm: bool,
    /// The GM must review the current engine transition before continuing.
    pub engine_transition_review_pending: bool,
    /// Provisional tool prose from this exchange remains unreviewed.
    pub provisional_tool_prose_pending: bool,
}

/// A GM-controlled actor's turn that has come up since the player last had a say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotedTurn {
    pub actor: String,
    /// The round it is in, where the engine keeps the order and it was seen live.
    pub round: Option<i64>,
    /// How many results the reply had when it came up: what ends it comes after them.
    pub results: usize,
}

/// Automatic steps the rules refused in this reply. They are the GM's until another operation is
/// carried out, because nothing changed meanwhile and they would be refused again.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RefusedStep {
    pub tools: Vec<String>,
    /// What the GM is told of the refusal.
    pub refusal: JsonMap,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TurnProgress {
    /// The automatic steps left to the GM because the rules refused them.
    pub refused_step: Option<RefusedStep>,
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
    /// A call in the current tool batch failed inside the Ruleset (`tool_execution_failed`).
    pub ruleset_failed: bool,
    /// A saved or current action sequence stopped before completing.
    pub sequence_execution_stopped: bool,
    /// No further turn begins in this reply: the player is owed a say
    /// ([`super::hand_back`]).
    pub story_goes_back: bool,
    /// The GM-controlled actors' turns that have come up since the player last had a say, in order.
    pub turns_up: Vec<NotedTurn>,
    /// The round whose calls were first answered as not run because the story goes back.
    pub story_goes_back_told: Option<i64>,
}

/// A Campaign File change the Ruleset refused after the player had read the closing scene that
/// tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShownRefusal {
    #[default]
    None,
    /// The story still tells it: a passage after the shown scene may say it didn't happen.
    Untold,
    /// The player has read such a passage.
    Told,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TurnDecisions {
    /// This round must finish a Ruleset decision owned by the GM.
    pub gm_boundary_decision: bool,
    /// This round narrates at a Ruleset boundary owned by the player.
    pub player_boundary_narration: bool,
}

/// One streamed tool call as it is assembled.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolCallAssembly {
    pub call_id: String,
    pub name: String,
    pub arguments: String,
}

/// What the player has been shown of the response: the latest canonical sequence and the
/// combat's active actor at that point.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PresentedPoint {
    pub sequence: i64,
    pub actor: Option<String>,
}

/// The turn's shared locals. Its three groups are always assigned.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TurnLocals {
    pub actor_request: Option<ActorDecisionRequest>,
    pub aliases: IndexMap<String, ModelMechanicsTool>,
    pub assemblies: IndexMap<i64, ToolCallAssembly>,
    pub assembly: ToolCallAssembly,
    pub assistant_reasoning: Vec<String>,
    pub assistant_text: Vec<String>,
    pub basis_message_id: Option<String>,
    /// This reply's `narrate` blocks, projected for the player, in call order.
    pub beat_blocks: Vec<JsonMap>,
    /// This reply's calls whose words are in `beat_blocks`: their results say whether they were shown.
    pub narrated_calls: IndexSet<String>,
    /// Explicit narration on a loader mechanic, indexed by position in this reply only.
    pub mechanic_narration: IndexMap<usize, Json>,
    pub behavior: Option<ModelToolBehavior>,
    pub buffered_narration: Option<String>,
    pub buffered_raw_response_blocks: Option<Vec<JsonMap>>,
    pub buffered_response_blocks: Option<Vec<JsonMap>>,
    pub campaign_file_disposition_supported: bool,
    pub campaign_file_mutation_attempted: bool,
    /// The turn's last attempted Campaign File change was refused by the Ruleset's own conditions.
    pub campaign_file_change_refused_by_rules: bool,
    pub shown_refusal: ShownRefusal,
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
    pub entity_display_names: IndexMap<String, String>,
    /// The point the player has been shown, when the response is shown in beats.
    pub presented: Option<PresentedPoint>,
    /// Whether the player's last presentation showed results with no words from the GM since its
    /// last words shown.
    pub shown_without_words: bool,
    /// Whether the closing scene is shown: `narrate` words shown on their own in the response's
    /// closing round, with nothing carried out since. The Campaign File update then records only
    /// the file's changes, and can't revise them; after [`ShownRefusal::Untold`] it can add to them.
    pub closing_words_shown: bool,
    /// The lines the Ruleset chose for the player in calls it carried out, not yet shown: shown as
    /// their results are presented ([`sylvia_app::package_mechanic::PLAYER_FACING_STYLE`]).
    pub outcome_lines: Vec<String>,
    pub facts: Option<JsonMap>,
    pub finish_reason: String,
    /// The campaign's head as a mechanic call is prepared: its parameters are derived and its
    /// expected revision taken from it.
    pub head: Option<CampaignHead>,
    pub inference_id: String,
    pub inference_messages: Vec<Tagged>,
    pub local_tool_failures: IndexSet<String>,
    pub local_tool_results: IndexMap<String, JsonMap>,
    pub mechanics_action_ids: IndexMap<String, String>,
    pub mechanics_parameters: IndexMap<String, JsonMap>,
    pub mechanics_pre_entities: IndexMap<String, JsonMap>,
    pub mechanics_preparation_scopes: IndexMap<String, Json>,
    pub mechanics_tool_behaviors: IndexMap<String, ModelToolBehavior>,
    pub mechanics_tool_names: IndexMap<String, String>,
    pub messages: Vec<Tagged>,
    pub missing: Vec<String>,
    pub mutation_attempted_before_call: bool,
    pub narration: String,
    pub native_assistant_content: Option<Vec<JsonMap>>,
    pub native_chat_metadata: Option<JsonMap>,
    /// The reply is told and only the answer to the player's OOC message is asked for.
    pub answering_ooc: bool,
    pub ooc_ack_missing: bool,
    /// Whether this turn already showed the player an OOC answer.
    pub ooc_answer_shown: bool,
    pub ooc_ack_required: bool,
    /// The question from the rules the player has not answered. While it is open the rules carry
    /// nothing out, so the GM is offered no mechanic and the engine takes no step.
    pub open_question: Option<PendingMechanicsAction>,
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
    pub provider_round: i64,
    pub provider_tool_call_required: bool,
    pub provider_tool_schemas: IndexMap<String, JsonMap>,
    pub required_tool_call_correction_message: Option<JsonMap>,
    pub required_tool_failures: IndexSet<String>,
    pub required_transitions: Vec<ModelMechanicsTool>,
    pub resumed_messages: Vec<Tagged>,
    /// The revised narration argument as the model sent it.
    pub revised_narration: Json,
    pub revised_narration_supplied: bool,
    pub revised_raw_blocks: Option<Vec<JsonMap>>,
    pub round_finish_reason: Option<String>,
    pub round_has_non_narrative_call: bool,
    pub saved_sequence_results: Vec<JsonMap>,
    pub selected_raw_blocks: Option<Vec<JsonMap>>,
    pub sequence_narration_facts: Vec<JsonMap>,
    pub settled_narration: Option<String>,
    pub tools: Vec<JsonMap>,
    /// What the last Campaign File update that changed anything recorded, by its collections, and
    /// [`REFUSED_ACTION`] when a game call was refused after the closing scene: what a reply that
    /// ends with its records refused leaves unsaved.
    pub unsaved: Vec<String>,
    /// The earlier replies whose records are still unsaved, by the identity in their evidence's
    /// message ids: this reply's disposition records them.
    pub unsaved_replies: Vec<String>,
    pub unsupported_speakers: bool,
    pub update: JsonMap,
}

/// [`TurnLocals::unsaved`]'s entry for a refused game call.
pub const REFUSED_ACTION: &str = "action";

/// The three obligation groups (always assigned) and the turn locals.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ProviderTurnState {
    pub obligations: TurnObligations,
    pub progress: TurnProgress,
    pub decisions: TurnDecisions,
    pub locals: TurnLocals,
    pub mistakes: Mistakes,
}

/// A value an earlier step of the tool call chose; its absence is the owner's internal fault.
pub fn chosen<'a, T>(value: &'a Option<T>, what: &str) -> CodedResult<&'a T> {
    value
        .as_ref()
        .ok_or_else(|| CodedError::new("internal_error", format!("the tool call has no {what} yet")))
}
