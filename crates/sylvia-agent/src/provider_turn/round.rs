//! One provider round's preparation: the round's catalog (`prepare_round_catalog`) and the tools,
//! controls and messages of its request (`prepare_provider_round`).

use super::decisions as d;
use super::state::{ProviderTurnState, ShownRefusal, ToolCallAssembly};
use crate::json_map::truthy;
use crate::provider_session::context::{ProviderSessionAdapter, SessionProviderInput};
use crate::provider_session::control_texts::{
    automatic_step_left_message, automatic_step_refused_message, engine_turn_control_message,
};
use crate::provider_session::tagged::Tagged;
use crate::provider_session::tools::{
    guidance_value, provider_tools, ToolAliases, CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT,
};
use crate::refusals::rejected_with;
use crate::stateless_mcp::listing::OPEN_QUESTION_CATEGORY;
use crate::stateless_mcp::{action_sequence_model_tools, ModelMechanicsTool};
use indexmap::{IndexMap, IndexSet};
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::authority::{ModelDecisionOwner, ModelToolBehavior, WriterRole};
use sylvia_domain::json_read::python_text;

fn cancelled() -> CodedError {
    CodedError::rejected("Agent session provider work was cancelled").with_error_type("CommandRejected")
}

/// The one Ruleset-owned combat projection of an authority snapshot's state, else empty.
pub(crate) fn current_combat_state(state: &JsonMap) -> JsonMap {
    state
        .iter()
        .find_map(|(key, value)| (key.ends_with(".combat")).then(|| value.as_object().cloned()).flatten())
        .unwrap_or_default()
}

/// How the final Campaign File update is offered the argument that carries the GM's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponseArgument {
    /// The update carries the whole response.
    Required,
    /// Sylvia holds a response; the update may replace it.
    Optional,
    /// The closing scene is shown and the rules refused a change it tells: the update may add a
    /// passage after it.
    FollowOn,
    /// The closing scene is shown and the player's out-of-character message has no answer yet: the
    /// update may add one after the scene.
    Answer,
    /// The closing scene is shown: the update can't revise what the player has read.
    Withheld,
}

impl ResponseArgument {
    /// What the update may add after a shown closing scene: what [`d::words_check`] accepts there.
    pub fn after_the_scene(refusal: ShownRefusal, answer_owed: bool) -> Self {
        match refusal {
            ShownRefusal::Untold => Self::FollowOn,
            _ if answer_owed => Self::Answer,
            _ => Self::Withheld,
        }
    }

    pub fn of(state: &ProviderTurnState) -> Self {
        let locals = &state.locals;
        if locals.closing_words_shown {
            return Self::after_the_scene(locals.shown_refusal, d::ooc_answer_is_owed(state));
        }
        if locals.buffered_narration.is_some() || locals.buffered_raw_response_blocks.is_some() {
            return Self::Optional;
        }
        Self::Required
    }
}

/// The GM's one settled response becomes part of its final Campaign File decision, as `response`
/// says.
pub fn require_checked_campaign_file_narration(
    tools: &mut [Json],
    aliases: &ToolAliases,
    response: ResponseArgument,
) {
    for provider_tool in tools.iter_mut() {
        let Some(Json::Object(function)) = provider_tool.get_mut("function") else { continue };
        let catalog_tool = function.get("name").and_then(Json::as_str).and_then(|alias| aliases.get(alias));
        let Some(catalog_tool) = catalog_tool else { continue };
        if catalog_tool.category != "narrative_state"
            || catalog_tool.capability != "narrative_state.update_campaign_file"
        {
            continue;
        }
        let Some(Json::Object(parameters)) = function.get_mut("parameters") else { continue };
        if let Some(Json::Object(properties)) = parameters.get_mut("properties") {
            match response {
                ResponseArgument::Withheld => {
                    properties.shift_remove(CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT);
                }
                ResponseArgument::FollowOn | ResponseArgument::Answer => {
                    let description = match response {
                        ResponseArgument::Answer => "campaign_file_ooc_answer_description",
                        _ => "campaign_file_follow_on_description",
                    };
                    if let Some(argument) = properties.get_mut(CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT) {
                        argument["description"] = guidance_value(description);
                    }
                }
                ResponseArgument::Required | ResponseArgument::Optional => {}
            }
        }
        let required = parameters.entry("required").or_insert_with(|| Json::Array(Vec::new()));
        if let Json::Array(required) = required {
            required.retain(|name| name.as_str() != Some(CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT));
            if response == ResponseArgument::Required {
                required.push(CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT.into());
            }
        }
    }
}

fn is_campaign_file_update(tool: &ModelMechanicsTool) -> bool {
    tool.category == "narrative_state" && tool.capability == "narrative_state.update_campaign_file"
}

/// The round's identities and current catalog, and whether an engine transition must be reviewed
/// first.
pub async fn prepare_round_catalog(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    _turn_id: &str,
) -> CodedResult<()> {
    if input.control.cancelled() {
        return Err(cancelled());
    }
    let owner = adapter.turn_owner()?;
    state.locals.inference_id = format!("inference-{}", adapter.uuid_hex());
    state.locals.discovery_id = format!("mcp-discovery-{}", adapter.uuid_hex());
    let discovery_id = state.locals.discovery_id.clone();
    state.locals.current_catalog = input.current_catalog(&discovery_id).await?;
    if input.session.role() == WriterRole::Dm {
        let queue_tools = action_sequence_model_tools();
        if !queue_tools.is_empty() {
            let campaign_id = state.locals.campaign_id.clone();
            if !owner.campaign_head(&campaign_id).await?.state.package_lock.entries().is_empty() {
                let mut added = Vec::new();
                for tool in queue_tools {
                    if !state.progress.sequence_execution_stopped || tool.category == "reference" {
                        added.push(tool);
                    }
                }
                state.locals.current_catalog.extend(added);
            }
        }
    }
    let question_open =
        state.locals.current_catalog.iter().any(|tool| tool.category == OPEN_QUESTION_CATEGORY);
    state.locals.open_question = if question_open {
        let campaign_id = state.locals.campaign_id.clone();
        owner.open_question(&campaign_id).await?
    } else {
        None
    };
    if state.locals.participant_ooc_only || question_open {
        state.locals.current_catalog.retain(|tool| {
            matches!(tool.category.as_str(), "reference" | "narrative_state" | OPEN_QUESTION_CATEGORY)
        });
    }
    if input.control.cancelled() {
        return Err(cancelled());
    }
    let required: Vec<ModelMechanicsTool> = state
        .locals
        .current_catalog
        .iter()
        .filter(|tool| tool.model_behavior == ModelToolBehavior::RequiredEngineTransition)
        .cloned()
        .collect();
    state.obligations.automatic_step_left_to_gm = if required.is_empty() {
        false
    } else {
        let due = |name: &str| required.iter().any(|tool| tool.name == name);
        state.progress.refused_step.as_ref().is_some_and(|step| step.tools.iter().any(|name| due(name)))
            || owner.dropped_last(&state.locals.campaign_id).await?.is_some_and(|dropped| due(&dropped))
    };
    state.locals.required_transitions = required;
    if !state.locals.required_transitions.is_empty()
        && state.locals.provider_round == 0
        && state.locals.current_player_message.is_some()
        && state.locals.current_catalog.iter().any(|tool| tool.name == "end_combat_encounter")
    {
        let campaign_id = state.locals.campaign_id.clone();
        let combat = current_combat_state(&owner.campaign_head(&campaign_id).await?.state.state);
        // A new instruction can end the fight at the just-resolved NPC action. Read it before
        // finishing that turn or advancing to a Death Save.
        state.obligations.engine_transition_review_pending = monster_has_acted(
            combat.get("turn_active") == Some(&Json::Bool(true)),
            combat.get("active_actor_kind").and_then(Json::as_str),
            combat.get("action_available").and_then(Json::as_bool),
        );
    }
    Ok(())
}

/// Whether the fight is on a monster's turn with its action spent, given that the engine requires a
/// transition. A ruleset that keeps the turn's action on the fight says so there. One that declares
/// it as a resource has no such field, and requires the transition only once the action is spent.
fn monster_has_acted(turn_open: bool, whose: Option<&str>, action_left: Option<bool>) -> bool {
    turn_open && whose == Some("monster") && action_left != Some(true)
}

/// A required round's whole reply written as one call in JSON text (`{"name": ...,
/// "arguments": {...}}`, optionally in a ```json fence) naming a tool offered this round, as
/// that call. Small local models often write a call this way instead of in their
/// tool-call format. The call is then checked and admitted like any other; a reply that is
/// anything else, or names a tool not offered now, stays prose.
fn offered_text_call(
    state: &ProviderTurnState,
    text: &str,
    call_id: impl FnOnce() -> String,
) -> CodedResult<Option<ToolCallAssembly>> {
    let aliases = &state.locals.aliases;
    let offered: Vec<&str> = aliases.keys().map(String::as_str).collect();
    let Some((name, arguments)) = crate::tool_loader::text_call(text, &offered)? else { return Ok(None) };
    Ok(Some(ToolCallAssembly { call_id: format!("call-{}", call_id()), name, arguments }))
}

/// The provider tools for `catalog`, assigned to the round (`state.tools, state.aliases = ...`).
fn assign_tools(state: &mut ProviderTurnState, catalog: &[ModelMechanicsTool]) -> CodedResult<()> {
    let (tools, aliases) = provider_tools(catalog)?;
    state.locals.tools = tools.into_iter().filter_map(|tool| tool.as_object().cloned()).collect();
    state.locals.aliases = aliases;
    Ok(())
}

/// The round's tool list and decision scope, the refreshed campaign state, the reset round locals
/// and the audit context.
pub async fn prepare_provider_round(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    turn_id: &str,
) -> CodedResult<()> {
    let owner = adapter.turn_owner()?;
    let mut model_catalog: Vec<ModelMechanicsTool> = state.locals.current_catalog.clone();
    if d::story_goes_back(state) {
        // What is left is to tell what happened: the next turn, and any act in it, waits for the player.
        model_catalog.retain(|tool| matches!(tool.category.as_str(), "reference" | "narrative_state"));
    }
    let opening_update_required = d::opening_needs_campaign_file_update(state);
    let supported = state.locals.current_catalog.iter().any(|tool| {
        is_campaign_file_update(tool) && !tool.input_schema.get("minProperties").is_some_and(truthy)
    });
    state.locals.campaign_file_disposition_supported = supported;
    // Keep every valid next operation available, but do not let a committed Ruleset result skip
    // the Campaign File checkpoint by ending in prose.
    let post_commit = d::committed_work_needs_campaign_file_disposition(state);
    state.locals.post_commit_tool_required = post_commit;
    if d::campaign_file_needs_narration(state) {
        model_catalog = Vec::new();
    } else if d::campaign_file_must_be_settled(state) {
        model_catalog = state
            .locals
            .current_catalog
            .iter()
            .filter(|tool| is_campaign_file_update(tool))
            .cloned()
            .collect();
        if model_catalog.is_empty() {
            return Err(rejected_with(
                "Campaign File disposition operation became unavailable",
                "campaign_file_update_unavailable",
            ));
        }
    } else if opening_update_required && !state.locals.campaign_file_disposition_supported {
        return Err(rejected_with(
            "Campaign opening requires the Campaign File update operation",
            "campaign_file_update_unavailable",
        ));
    }
    assign_tools(state, &model_catalog)?;
    state.locals.decision_boundary = None;
    let campaign_id = state.locals.campaign_id.clone();
    // An open question is the player's, whoever's turn it is: the reply is only words until then.
    let question_open = state.locals.open_question.is_some();
    if !state.locals.participant_ooc_only && !question_open {
        let boundary = if d::exchange_has_committed_work(state) {
            owner.model_decision_boundary(&campaign_id).await?
        } else {
            owner.campaign_preparation_boundary(&campaign_id).await?
        };
        state.locals.decision_boundary = boundary;
    }
    if !question_open && d::saved_gm_boundary_should_be_read(state) {
        // An already active private game must resume its GM decision before narration.
        let (_, private_boundary) = owner.model_context_snapshot(&campaign_id).await?;
        if let Some(private_boundary) =
            private_boundary.filter(|boundary| boundary.owner == ModelDecisionOwner::Gm)
        {
            state.locals.decision_boundary = Some(private_boundary);
        }
    }
    state.decisions.player_boundary_narration = false;
    state.obligations.player_intent_resolution_required = false;
    state.decisions.gm_boundary_decision = false;
    if let Some(boundary) = state.locals.decision_boundary.clone() {
        let mut record = JsonMap::new();
        record.insert("kind".into(), "model_decision_boundary".into());
        record.insert("campaign_id".into(), campaign_id.as_str().into());
        record.insert("session_id".into(), input.session.session_id().into());
        record.insert("turn_id".into(), turn_id.into());
        record.insert("mcp_discovery_id".into(), state.locals.discovery_id.clone().into());
        record.insert("owner".into(), boundary.owner.as_str().into());
        let text = |value: &Option<String>| value.as_deref().map_or(Json::Null, Json::from);
        record.insert("actor_id".into(), text(&boundary.actor_id));
        record.insert("actor_name".into(), text(&boundary.actor_name));
        record.insert("active_side_id".into(), text(&boundary.active_side_id));
        record.insert("focused_actor_id".into(), text(&boundary.focused_actor_id));
        record.insert(
            "eligible_actor_ids".into(),
            Json::Array(
                boundary.eligible_actors.iter().map(|actor| actor.actor_id.as_str().into()).collect(),
            ),
        );
        record.insert("campaign_revision".into(), boundary.campaign_revision.into());
        owner.record_admin_full_audit(record)?;
        if let Some(preparation) = &boundary.preparation {
            let key = |name: &str| {
                preparation.get(name).cloned().ok_or_else(|| {
                    CodedError::new("internal_error", format!("'{name}'")).with_error_type("KeyError")
                })
            };
            let mut selected = Vec::new();
            for tool in &state.locals.current_catalog {
                if matches!(tool.category.as_str(), "reference" | "narrative_state")
                    || (key("package_id")? == tool.package_id.as_str()
                        && key("intent")? == tool.name.as_str())
                {
                    selected.push(tool.clone());
                }
            }
            assign_tools(state, &selected)?;
        } else if d::story_goes_back(state) {
            // Whoever the fight is at, the reply closes as it does at the player's own turn. What the
            // player declared can't be carried out in the turn that has passed.
            state.decisions.player_boundary_narration = true;
            state.obligations.player_intent_pending = false;
        } else if boundary.owner == ModelDecisionOwner::Player {
            state.decisions.player_boundary_narration = true;
            if d::player_intent_remains_pending(state) && !d::refused_step_is_due(state) {
                state.obligations.player_intent_resolution_required = true;
                state.obligations.force_campaign_file_update = false;
                let selected: Vec<ModelMechanicsTool> = state
                    .locals
                    .current_catalog
                    .iter()
                    // The Campaign File update stays offered, so the GM can stop for the
                    // player when the Ruleset refuses the action or its next step needs the
                    // player's decision or Reaction.
                    // A decision the Ruleset requires before play goes on stays offered too: the
                    // player's action can open one, and nothing else is accepted until it is
                    // settled. A required engine transition is not here, because the engine runs
                    // it before the GM is asked.
                    .filter(|tool| {
                        tool.category == "reference"
                            || is_campaign_file_update(tool)
                            || d::is_narrate(tool)
                            || matches!(
                                tool.model_behavior,
                                ModelToolBehavior::ResolvesPlayerIntent
                                    | ModelToolBehavior::SupportsPlayerIntent
                                    | ModelToolBehavior::LeavesPlayerIntentPending
                                    | ModelToolBehavior::RequiredRulesetDecision
                            )
                    })
                    .cloned()
                    .collect();
                if !selected.iter().any(|tool| tool.model_behavior == ModelToolBehavior::ResolvesPlayerIntent)
                {
                    return Err(rejected_with(
                        "Ruleset left player intent pending without exposing a resolver",
                        "player_intent_resolution_unavailable",
                    ));
                }
                assign_tools(state, &selected)?;
            }
        } else if !d::refused_step_is_due(state) {
            state.decisions.gm_boundary_decision = true;
            // A Campaign File disposition is terminal for this provider exchange. Keep it
            // unavailable until Ruleset control reaches the player, or prose can strand an
            // active GM-controlled combat turn.
            state.obligations.force_campaign_file_update = false;
            let selected: Vec<ModelMechanicsTool> = state
                .locals
                .current_catalog
                .iter()
                .filter(|tool| tool.category != "narrative_state" || d::is_narrate(tool))
                .cloned()
                .collect();
            assign_tools(state, &selected)?;
        }
    }
    {
        let aliases = state.locals.aliases.clone();
        let response = ResponseArgument::of(state);
        let tools = &mut state.locals.tools;
        let mut as_json: Vec<Json> = tools.drain(..).map(Json::Object).collect();
        require_checked_campaign_file_narration(&mut as_json, &aliases, response);
        tools.extend(as_json.into_iter().filter_map(|tool| match tool {
            Json::Object(map) => Some(map),
            _ => None,
        }));
    }
    let schemas: IndexMap<String, JsonMap> = state
        .locals
        .tools
        .iter()
        .filter_map(|tool| {
            let function = tool.get("function")?.as_object()?;
            let name = function.get("name")?.as_str()?;
            let parameters = function.get("parameters")?.as_object()?;
            Some((name.to_owned(), parameters.clone()))
        })
        .collect();
    state.locals.provider_tool_schemas = schemas;
    let opening_request = state.locals.opening_request;
    let (_, refreshed) = adapter.campaign_context_messages(input, opening_request, adapter.ranker()?).await?;
    replace_fresh_state(&mut state.locals.messages, refreshed);
    state.locals.assemblies = IndexMap::<i64, ToolCallAssembly>::new();
    state.locals.mechanics_action_ids = IndexMap::new();
    state.locals.mechanics_parameters = IndexMap::new();
    state.locals.mechanics_tool_names = IndexMap::new();
    state.locals.mechanics_tool_behaviors = IndexMap::new();
    state.locals.mechanics_preparation_scopes = IndexMap::new();
    state.locals.mechanics_pre_entities = IndexMap::new();
    state.locals.local_tool_results = IndexMap::new();
    state.locals.local_tool_failures = IndexSet::new();
    state.locals.beat_blocks = Vec::new();
    state.locals.narrated_calls = IndexSet::new();
    state.locals.sequence_narration_facts = Vec::new();
    state.locals.assistant_text = Vec::new();
    state.locals.assistant_reasoning = Vec::new();
    state.locals.native_assistant_content = None;
    state.locals.native_chat_metadata = None;
    state.locals.round_finish_reason = None;
    state.locals.provider_round += 1;
    let mut audit = JsonMap::new();
    audit.insert("inference_id".into(), state.locals.inference_id.clone().into());
    audit.insert("mcp_discovery_id".into(), state.locals.discovery_id.clone().into());
    audit.insert("campaign_id".into(), campaign_id.into());
    audit.insert("turn_id".into(), turn_id.into());
    audit.insert("round".into(), (state.locals.provider_round).into());
    audit.insert("context_id".into(), adapter.gm_request_context_id(input).await?.into());
    adapter.provider().set_audit_context(&audit);
    let inference = state.locals.messages.clone();
    state.locals.inference_messages = inference;
    let control = if d::engine_transition_needs_review(state) {
        engine_turn_control_message(&state.locals.aliases)
    } else if state.obligations.automatic_step_left_to_gm {
        match &state.progress.refused_step {
            Some(step) => automatic_step_refused_message(&state.locals.aliases, &step.refusal),
            None => automatic_step_left_message(&state.locals.aliases),
        }
    } else {
        None
    };
    state.locals.inference_messages.extend(control.map(Tagged::plain));
    Ok(())
}

/// The fresh campaign state record of `messages` replaced by `refreshed`: the first system or
/// fresh-data message whose content starts `SYLVIA_GM_FRESH_CAMPAIGN_STATE `.
fn replace_fresh_state(messages: &mut [Tagged], refreshed: Tagged) {
    let found = messages.iter().position(|message| {
        let message = &message.message;
        let owned = message.get("role").and_then(Json::as_str) == Some("system")
            || message.get("_fresh_application_data").is_some_and(truthy);
        owned
            && message
                .get("content")
                .map_or_else(String::new, python_text)
                .starts_with("SYLVIA_GM_FRESH_CAMPAIGN_STATE ")
    });
    if let Some(index) = found {
        messages[index] = refreshed;
    }
}

/// The round's controls, its request through the session's working context, and what the stream
/// assembled; private reasoning, the native continuation and a normalized forced call are emitted
/// as events.
pub async fn stream_provider_round(
    adapter: &std::sync::Arc<ProviderSessionAdapter>,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    turn_id: &str,
    events: &mut dyn super::TurnEvents,
) -> super::TurnResult<()> {
    use crate::provider_session::control_texts::{
        campaign_file_disposition_message, campaign_file_updated_narration_message,
        campaign_preparation_message, gm_decision_control_message, player_boundary_narration_message,
        story_goes_back_message,
    };
    use crate::provider_session::request::{
        forced_single_tool_call_from_json, native_content_for_text_operation,
    };
    use crate::provider_session::texts::{gm_text, system};
    use crate::session_loop::ProviderEvent;
    use sylvia_base::json::{self, Dump};

    let answering = state.locals.answering_ooc;
    if !state.locals.pending_narration_facts.is_empty() && !answering {
        let facts =
            Json::Array(state.locals.pending_narration_facts.clone().into_iter().map(Json::Object).collect());
        let data = json::dumps(&facts, Dump::CANONICAL);
        let provisional = if d::provisional_tool_prose_needs_review(state) {
            gm_text("narration_facts_provisional")
        } else {
            ""
        };
        // In a fight shown in beats, where narrate is offered: the player has just seen results
        // with no words, or a GM-controlled actor acts now.
        let in_fight = state.locals.presented.as_ref().is_some_and(|point| point.actor.is_some())
            && state.locals.current_catalog.iter().any(d::is_narrate);
        let unworded = if in_fight && state.locals.shown_without_words {
            gm_text("narration_facts_unworded")
        } else {
            ""
        };
        let gm_actor = if in_fight && state.decisions.gm_boundary_decision {
            gm_text("narration_facts_gm_actor")
        } else {
            ""
        };
        let content = format!(
            "{}{data}{}{provisional}{unworded}{gm_actor}{}",
            gm_text("narration_facts_prefix"),
            gm_text("narration_facts_continue"),
            gm_text("narration_facts_suffix")
        );
        state.locals.inference_messages.push(Tagged::plain(system(content)));
    }
    let controls = std::mem::take(&mut state.locals.current_application_controls);
    state.locals.inference_messages.extend(controls.into_iter().map(Tagged::plain));
    if answering {
        // The controls below ask for the scene, and the player has it.
        state.locals.decision_boundary = None;
    } else if d::campaign_file_needs_narration(state) {
        let message = campaign_file_updated_narration_message(
            state.locals.opening_footing.as_ref(),
            state.locals.current_player_action.as_deref(),
        );
        state.locals.inference_messages.push(Tagged::plain(message));
    } else if d::held_disposition_must_be_retried(state) {
        let message = campaign_file_disposition_message(
            state.locals.opening_footing.as_ref(),
            state.locals.current_player_action.as_deref(),
        );
        state.locals.inference_messages.push(Tagged::plain(message));
    }
    // The player's exact message keeps its natural user role.
    if let Some(boundary) = state.locals.decision_boundary.clone() {
        let message = if boundary.preparation.is_some() {
            campaign_preparation_message(&boundary)
        } else if d::story_goes_back(state) {
            story_goes_back_message(&boundary, state.locals.current_player_action.as_deref())
        } else if d::round_is_at_player_boundary(state) {
            let committed: Vec<String> = state
                .locals
                .pending_narration_facts
                .iter()
                .filter_map(|fact| fact.get("tool").and_then(Json::as_str).map(str::to_owned))
                .collect();
            player_boundary_narration_message(
                &boundary,
                state.locals.current_player_action.as_deref(),
                &committed,
                state.obligations.player_intent_pending,
            )
        } else {
            gm_decision_control_message(&boundary)
        };
        state.locals.inference_messages.push(Tagged::plain(message));
    }
    if let Some(message) = state.locals.private_deliberation_correction_message.clone() {
        state.locals.inference_messages.push(Tagged::plain(message));
        state.locals.private_deliberation_correction_message = None;
    }
    if let Some(message) = state.locals.required_tool_call_correction_message.clone() {
        state.locals.inference_messages.push(Tagged::plain(message));
        state.locals.required_tool_call_correction_message = None;
    }
    let atomic = d::campaign_file_requires_atomic_completion(state, input);
    let required = d::round_requires_tool_call(state, atomic);
    state.locals.provider_tool_call_required = required;
    let history_allowed = d::round_allows_history_tool(state);
    // A reply that spends its whole allowance thinking, with nothing said or called, is asked
    // once more with twice the room before it counts as the model's failure.
    let mut more_room = false;
    loop {
        let mut stream = adapter
            .stream_round(
                state.locals.inference_messages.clone(),
                state.locals.tools.clone(),
                input,
                required.then_some("required"),
                history_allowed,
                more_room,
            )
            .await?;
        let streamed = loop {
            let chunk = match stream.next().await {
                Ok(Some(chunk)) => chunk,
                Ok(None) => break Ok(()),
                Err(failure) => break Err(failure),
            };
            if let Some(reason) = &chunk.finish_reason {
                let reason = reason.as_text().map_or_else(|| python_text(&reason.to_json()), str::to_owned);
                state.locals.round_finish_reason = Some(reason);
            }
            if let Some(metadata) = &chunk.chat_completion_metadata {
                state.locals.native_chat_metadata = Some(metadata.clone());
            }
            if let Some(content) = &chunk.anthropic_content {
                state.locals.native_assistant_content = Some(
                    content.iter().map(|block| block.as_object().cloned().unwrap_or_default()).collect(),
                );
            }
            if !chunk.reasoning_content.is_empty() {
                state.locals.assistant_reasoning.push(chunk.reasoning_content.clone());
                // Only provider-classified reasoning enters the private inspection sink.
                events
                    .emit(ProviderEvent::PrivateReasoning {
                        text: chunk.reasoning_content.clone(),
                        response_id: Some(state.locals.inference_id.clone()),
                    })
                    .await?;
            }
            if !chunk.content.is_empty() {
                state.locals.assistant_text.push(chunk.content.clone());
            }
            if let Some(delta) = &chunk.tool_call_delta {
                let fragment = sylvia_provider::tool_delta::parse_tool_call_delta(delta);
                let index = i64::try_from(fragment.index).unwrap_or(i64::MAX);
                let assembly = state.locals.assemblies.entry(index).or_default();
                assembly.call_id.push_str(&fragment.call_id);
                assembly.name.push_str(&fragment.name);
                assembly.arguments.push_str(&fragment.arguments);
                let current = assembly.clone();
                state.locals.assembly = current;
            }
        };
        drop(stream);
        match streamed {
            Ok(()) => break,
            Err(super::TurnFailure::Provider(error))
                if !more_room
                    && adapter.reply_room_can_grow()
                    && error.is(sylvia_provider::error::ErrorKind::OutputLimit)
                    && state.locals.assistant_text.is_empty()
                    && state.locals.assemblies.is_empty()
                    && !state.locals.assistant_reasoning.is_empty() =>
            {
                more_room = true;
                state.locals.assistant_reasoning.clear();
                state.locals.round_finish_reason = None;
                let inference_id = state.locals.inference_id.clone();
                let payload = [
                    ("kind", Json::from("provider_reply_thinking_retry")),
                    ("turn_id", Json::from(turn_id)),
                    ("inference_id", Json::from(inference_id.as_str())),
                ]
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect();
                events
                    .emit(ProviderEvent::Evidence {
                        message_id: format!("{inference_id}-thinking-retry"),
                        payload,
                    })
                    .await?;
            }
            Err(failure) => return Err(failure),
        }
    }
    // The provider's original fields, before any application normalization: private owner
    // storage only, never canonical tool evidence.
    let mut native = JsonMap::new();
    if let Some(metadata) = state.locals.native_chat_metadata.clone() {
        native.insert("chat_completion_metadata".into(), Json::Object(metadata));
    }
    if let Some(content) = state.locals.native_assistant_content.clone() {
        native
            .insert("anthropic_content".into(), Json::Array(content.into_iter().map(Json::Object).collect()));
    }
    if !state.locals.assistant_reasoning.is_empty() {
        native.insert("reasoning_content".into(), state.locals.assistant_reasoning.concat().into());
    }
    if !native.is_empty() {
        for (key, value) in state.locals.context_fields.clone() {
            native.insert(key, value);
        }
        let event = ProviderEvent::private_continuation(&native, &state.locals.inference_id)?;
        events.emit(event).await?;
    }
    if state.locals.assemblies.is_empty() && state.locals.provider_tool_call_required {
        let encoded = state.locals.assistant_text.concat();
        // A call that names its tool first, so a one-tool round does not read the whole
        // `{"name": ..., "arguments": ...}` object as that tool's arguments.
        let mut normalized = None;
        if state.locals.native_assistant_content.is_none() {
            normalized = offered_text_call(state, &encoded, || adapter.uuid_hex())?;
        }
        if normalized.is_none() {
            normalized =
                forced_single_tool_call_from_json(&encoded, &state.locals.aliases, || adapter.uuid_hex());
        }
        if normalized.is_none() && state.locals.native_assistant_content.is_none() {
            normalized = super::loader::loader_text_call(adapter, state, input, &encoded)?;
        }
        if let Some(normalized) = normalized {
            let native_content = state.locals.native_assistant_content.clone();
            let normalized_native =
                native_content_for_text_operation(native_content.as_ref(), &encoded, &normalized)?;
            if native_content.is_none() || normalized_native.is_some() {
                state.locals.native_assistant_content = normalized_native;
                state.locals.assemblies.insert(0, normalized.clone());
                state.locals.assistant_text.clear();
                let inference_id = state.locals.inference_id.clone();
                let mut payload = JsonMap::new();
                payload.insert("kind".into(), "provider_forced_tool_json_normalized".into());
                payload.insert("turn_id".into(), turn_id.into());
                payload.insert("inference_id".into(), inference_id.as_str().into());
                payload.insert(
                    "basis_message_id".into(),
                    state.locals.basis_message_id.clone().map_or(Json::Null, Json::from),
                );
                payload.insert("tool_name".into(), normalized.name.as_str().into());
                events
                    .emit(ProviderEvent::Evidence {
                        message_id: format!("{inference_id}-forced-tool-json-normalized"),
                        payload,
                    })
                    .await?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::monster_has_acted;

    #[test]
    fn a_monsters_finished_turn_is_reviewed_wherever_its_action_is_kept() {
        assert!(monster_has_acted(true, Some("monster"), Some(false)));
        assert!(!monster_has_acted(true, Some("monster"), Some(true)));
        assert!(monster_has_acted(true, Some("monster"), None));
        assert!(!monster_has_acted(true, Some("character"), None));
        assert!(!monster_has_acted(false, Some("monster"), None));
    }
}
