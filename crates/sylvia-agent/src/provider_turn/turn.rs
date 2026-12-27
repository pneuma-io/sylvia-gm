//! One GM turn's provider work.
//!
//! - **Setup**, every turn: `prepare_turn_recovery` (the turn's messages, context fields and
//!   basis; a redirected or post-mechanics continuation's control; the saved queue results and
//!   narration facts), `restore_saved_turn_progress` (committed actions' intent effects and the
//!   resumed suffix of the exchange) and `resume_exchange_results` (a held draft or settled
//!   Campaign File result in that suffix).
//! - **The loop:** each round's catalog and request, the stream, then either the prose phases
//!   or the tool batch, until the narration is spoken. Each mistake is corrected until the
//!   third in a row, which asks the player ([`super::mistakes`]).
//! - **Ending:** any ending but a spoken narration (an error, Stop, the events dropped) asks the
//!   provider once to release what it keeps between requests.
//!
//! The control texts are data in `turn_texts.json`.

use super::actor::{execute_required_transition, leave_gm_actor_turn, run_required_actor_decision};
use super::beats;
use super::decisions::{
    actor_decision_can_be_requested, buffered_narration_is_settled, campaign_file_must_be_settled,
    campaign_file_needs_narration, held_campaign_file_narration_is_needed, is_ooc,
    narration_needs_private_correction, narration_repeats_previous_player_response, ooc_answer_is_owed,
    required_tool_call_is_missing, required_tool_correction_was_abandoned, required_transition_can_run,
    round_closes_the_response, round_needs_gm_decision, round_needs_player_intent_resolution,
    settled_disposition_still_owes_ooc_acknowledgement, shown_closing_completes_the_turn,
    tool_round_can_release_narration, tool_round_needs_correction,
};
use super::hand_back;
use super::mistakes::{ask_player, asked_player_about, AfterMistake, Mistake, ASKS_THE_PLAYER, CORRECTIONS};
use super::narration;
use super::round::{prepare_provider_round, prepare_round_catalog, stream_provider_round};
use super::state::{ProviderTurnState, ShownRefusal, TurnObligations, REFUSED_ACTION};
use super::tool_batch::{execute_tool_batch, prepare_tool_batch, reconcile_tool_batch};
use super::tool_checks::{retry_rejected_tool_call, ANSWER_OWED, REFUSED_AFTER_SHOWN, RULESET_REFUSAL};
use super::{TurnEvents, TurnFailure, TurnResult};
use crate::json_map::object;
use crate::provider_session::campaign_file::{
    campaign_file_arguments_establish_changes, validated_raw_response_blocks,
};
use crate::provider_session::context::{
    canonical_player_narration, saved_action_sequence_results, ProviderSessionAdapter,
};
use crate::provider_session::control_texts::preparation_keeps_intent_pending;
use crate::provider_session::narration_facts::{action_sequence_narration_facts, public_action_result};
use crate::provider_session::request::{contains_serialized_tool_call, release_provider_idle_soon};
use crate::provider_session::tagged::Tagged;
use crate::provider_session::texts::{gm_system_contract_version, player_turn_text};
use crate::provider_session::tools::{CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT, PREPARATION_INTENT_ARGUMENT};
use crate::refusals::rejected_with;
use crate::session_loop::{ProviderEvent, SessionProviderInput};
use serde_json::{json, Value as Json};
use std::sync::{Arc, OnceLock};
use sylvia_base::json::{self, Dump};
use sylvia_base::{CodedError, CodedResult, JsonMap};
use sylvia_domain::authority::{
    validate_response_blocks, CanonicalEventType, ModelDecisionOwner, ModelToolBehavior, WriterRole,
};
use sylvia_domain::json_read::{json_type, python_text};
use sylvia_domain::session::{SessionMessage, SessionMessageKind};
use sylvia_provider::Provider;

fn texts() -> &'static Json {
    static TEXTS: OnceLock<Json> = OnceLock::new();
    TEXTS.get_or_init(|| {
        serde_json::from_str(include_str!("turn_texts.json")).expect("exported texts are JSON")
    })
}

fn text(key: &str) -> &'static str {
    texts()[key].as_str().expect("an exported control")
}

fn system(content: String) -> Tagged {
    Tagged::plain(object(vec![("role", json!("system")), ("content", json!(content))]))
}

/// `message.content.get("kind") == kind` for an evidence message.
fn evidence_of(message: &SessionMessage, kind: &str) -> bool {
    message.kind() == SessionMessageKind::Evidence && message.content().get("kind") == Some(&json!(kind))
}

/// No events.
pub fn retry_empty_completion(state: &mut ProviderTurnState, used: i64) -> CodedResult<()> {
    let required_output =
        text(if state.locals.provider_tool_call_required { "empty_required_tool" } else { "empty_response" });
    let content = text("empty_completion")
        .replace("{state.finish_reason}", &state.locals.finish_reason)
        .replace("{required_output}", required_output)
        .replace("{attempt}", &used.to_string())
        .replace("{corrections}", &CORRECTIONS.to_string());
    state.locals.current_application_controls.push(system(content).message);
    Ok(())
}

/// The exact facts this saved GM input's live rounds committed, kept beside their tool results.
fn saved_round_narration_facts(input: &SessionProviderInput, basis_message_id: Option<&str>) -> Vec<JsonMap> {
    let Some(basis) = basis_message_id.filter(|_| input.session.role() == WriterRole::Dm) else {
        return Vec::new();
    };
    let mut facts = Vec::new();
    for message in &input.history.messages {
        let content = message.content();
        if !evidence_of(message, "provider_tool_results")
            || content.get("basis_message_id") != Some(&json!(basis))
        {
            continue;
        }
        if let Some(Json::Array(saved)) = content.get("narration_facts") {
            facts.extend(saved.iter().filter_map(Json::as_object).cloned());
        }
    }
    facts
}

fn narrated_action_ids(facts: &[JsonMap]) -> CodedResult<Vec<Json>> {
    let mut narrated = Vec::new();
    for fact in facts {
        let Some(actions) = fact.get("committed_actions") else { continue };
        for action in saved_list(actions)? {
            let Json::Object(action) = action else {
                // `.get` on a value that is not a mapping: the owner's internal fault, in the class
                // it has always had.
                return Err(CodedError::new(
                    "internal_error",
                    format!("JSON {} is not an object", json_type(action)),
                )
                .with_error_type("AttributeError"));
            };
            let id = action.get("action_id").cloned().unwrap_or(Json::Null);
            crate::provider_session::messages::scalar_id(&id)?;
            narrated.push(id);
        }
    }
    Ok(narrated)
}

/// Whether every id in `result.get("committed_action_ids", [])` was narrated (JSON equality).
fn already_narrated(ids: Option<&Json>, narrated: &[Json]) -> CodedResult<bool> {
    let ids = match ids {
        None => &[][..],
        Some(ids) => saved_list(ids)?,
    };
    for id in ids {
        crate::provider_session::messages::scalar_id(id)?;
    }
    Ok(ids.iter().all(|id| narrated.contains(id)))
}

/// A list in a saved record; any other value is a damaged record, the owner's internal fault
/// (`differences.md` VA1).
fn saved_list(value: &Json) -> CodedResult<&[Json]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| damaged(format!("JSON {} is not a list", json_type(value))))
}

/// The owner's internal fault for a damaged saved value.
fn damaged(message: String) -> CodedError {
    CodedError::new("internal_error", message).with_error_type("TypeError")
}

/// The turn's messages, context and basis.
pub async fn prepare_turn_recovery(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let Some(campaign_id) = input.session.campaign_id().map(str::to_owned) else {
        return Err(rejected_with("A DM provider turn requires a campaign", "command_rejected").into());
    };
    state.locals.campaign_id = campaign_id.clone();
    let owner = adapter.turn_owner()?;
    let narration = canonical_player_narration(adapter.reads.as_ref(), &campaign_id).await?;
    state.locals.canonical_player_narration = narration.clone();
    let messages = adapter.messages_with(input, adapter.ranker()?, Some(narration)).await?;
    let contract = messages[0].message.get("content").cloned().unwrap_or(Json::Null);
    state.locals.messages = messages;
    let context_owner = adapter.gm_context_owner(input).await?;
    let mut context_fields = JsonMap::new();
    if let Some(context_owner) = &context_owner {
        context_fields.insert("context_owner".into(), Json::Object(context_owner.clone()));
    }
    state.locals.context_owner = context_owner;
    state.locals.context_fields = context_fields;
    let history = &input.history.messages;
    let mut basis = input.basis_message_id.clone();
    let persisted_system_contract = history.iter().any(|message| evidence_of(message, "gm_system_contract"));
    if basis.is_some() && !persisted_system_contract {
        let payload = object(vec![
            ("kind", json!("gm_system_contract")),
            ("version", json!(gm_system_contract_version())),
            ("contract", contract),
        ]);
        let message_id = format!("gm-system-contract-{}", input.session.session_id());
        events.emit(ProviderEvent::Evidence { message_id, payload }).await?;
    }
    if basis.is_none() {
        basis = history
            .iter()
            .rev()
            .find(|message| {
                message.kind() == SessionMessageKind::User
                    || evidence_of(message, "campaign_start")
                    || evidence_of(message, "player_action_response")
            })
            .map(|message| message.message_id().to_owned());
    }
    state.locals.basis_message_id = basis.clone();
    let direct_response = history.iter().any(|message| {
        basis.as_deref() == Some(message.message_id()) && evidence_of(message, "player_action_response")
    });
    state.locals.direct_response = direct_response;
    let post_mechanics = input.recovery_kind.as_deref() == Some("post_mechanics_narration");
    state.locals.post_mechanics_recovery = post_mechanics;
    let redirected = history.iter().find(|message| basis.as_deref() == Some(message.message_id()));
    if let Some(redirected) = redirected.filter(|message| {
        message.content().get("redirect_interruption_id").is_some_and(sylvia_domain::json_read::is_set)
    }) {
        let turn_id = redirected.content().get("turn_id").and_then(Json::as_str).unwrap_or_default();
        let left = match input.leave_gm_actor_turn && !turn_id.is_empty() {
            true => leave_gm_actor_turn(adapter, input, &campaign_id, turn_id, events).await?,
            false => None,
        };
        let start = redirected.content().get("canonical_start_sequence").cloned().unwrap_or(json!(0));
        // `isinstance(start_sequence, int)`: a boolean is one too.
        let start = match start {
            Json::Bool(flag) => Some(i64::from(flag)),
            Json::Number(number) => number.as_i64(),
            _ => None,
        };
        let saved_events = owner.snapshot(&campaign_id).await?.events;
        let saved_action_ids: Vec<Option<String>> = saved_events
            .iter()
            .filter(|event| {
                start.is_some_and(|start| event.sequence > start)
                    && event.event_type == CanonicalEventType::ActionCommitted
            })
            .map(|event| event.action_id.clone())
            .collect();
        let mut saved_results = Vec::new();
        for event in &saved_events {
            if event.event_type != CanonicalEventType::ToolResult
                || !saved_action_ids.contains(&event.action_id)
            {
                continue;
            }
            let mut tool_result = event.safe_payload.clone();
            let result = event.safe_payload.get("result").cloned().unwrap_or(Json::Null);
            tool_result.insert("result".into(), public_action_result(event.action_id.as_deref(), &result)?);
            saved_results.push(json!({"action_id": event.action_id, "tool_result": tool_result}));
        }
        let facts = json::dumps(&Json::Array(saved_results), Dump::WIRE.ascii(false));
        let went_on = if direct_response { "pressed_action_continuation" } else { "redirected_continuation" };
        state.locals.messages.push(system(format!("{}{facts}", text(went_on))));
        if let Some(name) = left {
            state.locals.messages.push(system(text("left_gm_actor_turn").replace("{actor_name}", &name)));
        }
    }
    if post_mechanics {
        let Some(receipt) = &input.retry_action_receipt else {
            return Err(rejected_with(
                "Post-mechanics recovery requires its committed action receipt",
                "retry_action_receipt_unavailable",
            )
            .into());
        };
        let facts = json!({
            "campaign_id": receipt.campaign_id,
            "action_id": receipt.action_id,
            "status": receipt.status.as_str(),
            "result": public_action_result(Some(&receipt.action_id), &Json::Object(receipt.result.clone()))?,
            "resulting_revision": receipt.resulting_revision,
        });
        let facts = json::dumps(&facts, Dump::CANONICAL);
        state.locals.messages.push(system(format!("{}{facts}", text("post_mechanics_recovery"))));
    }
    let opening_request = !direct_response
        && history.iter().any(|message| evidence_of(message, "campaign_start"))
        && !history
            .iter()
            .any(|message| matches!(message.kind(), SessionMessageKind::User | SessionMessageKind::Talk));
    state.locals.opening_request = opening_request;
    state.locals.participants = owner.campaign_head(&campaign_id).await?.state.participants;
    let footing = if opening_request {
        adapter.opening_footing_payload(input).await?.as_object().cloned()
    } else {
        None
    };
    state.locals.opening_footing = footing;
    let current = if direct_response {
        None
    } else {
        history.iter().rev().find(|message| message.kind() == SessionMessageKind::User).cloned()
    };
    state.locals.current_player_action =
        current.as_ref().map(|message| message.content().get("text").map_or_else(String::new, python_text));
    state.locals.current_user_wire_text = current.as_ref().map(|message| player_turn_text(message.content()));
    state.locals.current_player_message = current;
    let sequence_results = saved_action_sequence_results(input, adapter.reads.as_ref()).await?;
    state.locals.saved_sequence_results = sequence_results.clone();
    // The live rounds' facts are assigned first: a saved queue's facts extend them.
    state.locals.pending_narration_facts = saved_round_narration_facts(input, basis.as_deref());
    let narrated = narrated_action_ids(&state.locals.pending_narration_facts)?;
    for result in &sequence_results {
        if already_narrated(result.get("committed_action_ids"), &narrated)? {
            continue;
        }
        if let Some(facts) = action_sequence_narration_facts(owner, &campaign_id, result).await? {
            state.locals.pending_narration_facts.push(facts);
        }
    }
    state.obligations.provisional_tool_prose_pending = false;
    state.obligations.player_intent_pending = false;
    let committed = owner
        .snapshot(&campaign_id)
        .await?
        .events
        .into_iter()
        .filter(|event| event.event_type == CanonicalEventType::ActionCommitted)
        .filter_map(|event| event.action_id)
        .collect();
    state.locals.committed_action_ids = committed;
    Ok(())
}

/// The Campaign File change same-turn evidence last attempted, if any: whether the Ruleset's own
/// conditions refused it.
fn persisted_campaign_file_change(messages: &[Tagged]) -> Option<bool> {
    let call_id = messages
        .iter()
        .filter_map(|message| message.message.get("tool_calls").and_then(Json::as_array))
        .flatten()
        .filter_map(Json::as_object)
        .filter(|call| {
            let Some(Json::Object(function)) = call.get("function") else { return false };
            if !function.get("name").and_then(Json::as_str).is_some_and(is_campaign_file_tool) {
                return false;
            }
            let raw = function.get("arguments").map_or_else(|| "{}".to_owned(), python_text);
            matches!(sylvia_base::json::loads(&raw), Ok(Json::Object(arguments)) if campaign_file_arguments_establish_changes(&arguments))
        })
        .map(|call| call.get("id"))
        .next_back()?;
    let refused = call_id.is_some()
        && messages.iter().any(|message| {
            message.message.get("tool_call_id") == call_id
                && message.message.get("content").and_then(Json::as_str).is_some_and(|content| {
                    sylvia_base::json::loads(content)
                        .is_ok_and(|result| result.get("code") == Some(&json!(RULESET_REFUSAL)))
                })
        });
    Some(refused)
}

/// Whether same-turn evidence holds a change the Ruleset refused after its scene was shown.
fn refused_after_shown_scene(messages: &[Tagged]) -> bool {
    messages.iter().any(|message| {
        message.message.contains_key("tool_call_id")
            && message.message.get("content").and_then(Json::as_str).is_some_and(|content| {
                sylvia_base::json::loads(content)
                    .is_ok_and(|result| result.get(REFUSED_AFTER_SHOWN) == Some(&json!(true)))
            })
    })
}

fn is_campaign_file_tool(name: &str) -> bool {
    name == "update_campaign_file" || name.ends_with("_update_campaign_file")
}

/// Committed actions' intent effects, the correction budgets and the resumed suffix of the
/// exchange.
pub fn restore_saved_turn_progress(
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
) -> CodedResult<()> {
    let invalid = |message: &str| rejected_with(message, "provider_tool_evidence_invalid");
    let basis = state.locals.basis_message_id.clone();
    for message in &input.history.messages {
        if message.kind() != SessionMessageKind::Evidence {
            continue;
        }
        let contract = message.content();
        if contract.get("kind") != Some(&json!("provider_mechanics_action_contract"))
            || contract.get("basis_message_id").cloned().unwrap_or(Json::Null) != json!(basis)
        {
            continue;
        }
        let action_id = contract.get("action_id").and_then(Json::as_str).filter(|id| !id.is_empty());
        let raw_behavior = contract.get("model_behavior").and_then(Json::as_str);
        let decision_owner = contract.get("decision_owner").cloned().unwrap_or(Json::Null);
        let (Some(action_id), Some(raw_behavior)) = (action_id, raw_behavior) else {
            return Err(invalid("Persisted mechanics action contract is invalid"));
        };
        let owner_known = decision_owner.is_null()
            || decision_owner.as_str().is_some_and(|owner| ModelDecisionOwner::parse(owner).is_some());
        if !owner_known {
            return Err(invalid("Persisted mechanics action contract is invalid"));
        }
        if !state.locals.committed_action_ids.contains(action_id) {
            continue;
        }
        let behavior = ModelToolBehavior::parse(raw_behavior)
            .ok_or_else(|| invalid("Persisted mechanics action behavior is invalid"))?;
        state.locals.behavior = Some(behavior);
        if behavior == ModelToolBehavior::LeavesPlayerIntentPending {
            let pending = state.obligations.player_intent_pending;
            let kept = preparation_keeps_intent_pending(contract.get(PREPARATION_INTENT_ARGUMENT), pending)
                .map_err(|_| invalid("Persisted preparation scope is invalid"))?;
            state.obligations.player_intent_pending = kept;
        } else if behavior == ModelToolBehavior::ResolvesPlayerIntent
            && decision_owner.as_str() == Some(ModelDecisionOwner::Player.as_str())
        {
            state.obligations.player_intent_pending = false;
        }
    }
    state.locals.buffered_narration = None;
    state.locals.buffered_response_blocks = None;
    state.locals.buffered_raw_response_blocks = None;
    let ooc_ack_required = state.locals.current_player_message.as_ref().is_some_and(|message| {
        message
            .content()
            .get("ooc_text")
            .and_then(Json::as_str)
            .is_some_and(|ooc| !sylvia_base::text::strip(ooc).is_empty())
    });
    state.locals.ooc_ack_required = ooc_ack_required;
    let action_blank = state
        .locals
        .current_player_action
        .as_deref()
        .is_none_or(|action| sylvia_base::text::strip(action).is_empty());
    let participant_ooc_only = state.locals.context_owner.is_some() && ooc_ack_required && action_blank;
    state.locals.participant_ooc_only = participant_ooc_only;
    state.obligations.buffered_narration_needs_disposition = false;
    let any_commit = state.locals.post_mechanics_recovery || state.locals.direct_response;
    state.progress.any_commit_in_exchange = any_commit;
    state.progress.campaign_file_commit_in_exchange = false;
    state.progress.campaign_file_disposition_in_exchange = false;
    state.obligations.campaign_file_narration_pending = false;
    state.locals.private_deliberation_correction_message = None;
    state.locals.required_tool_call_correction_message = None;
    state.locals.current_application_controls = Vec::new();
    state.obligations.pending_failed_tool_call = false;
    state.obligations.force_campaign_file_update = false;
    // Native history before the current task is completed dialogue; only the persisted
    // same-turn suffix after it may resume an unsettled draft or tool result.
    let messages = &state.locals.messages;
    let wire_text = state.locals.current_user_wire_text.clone();
    let mut task_index = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| {
            message.message.get("role") == Some(&json!("user"))
                && wire_text.as_ref().is_some_and(|text| message.message.get("content") == Some(&json!(text)))
        })
        .map(|(index, _)| index)
        .max()
        // `messages` always starts with the system contract (`prepare_turn_recovery` read it).
        .unwrap_or(messages.len() - 1);
    let starts = |message: &Tagged, prefix: &str| {
        message.message.get("role") == Some(&json!("system"))
            && message.message.get("content").map_or_else(String::new, python_text).starts_with(prefix)
    };
    // No match is an internal fault: the turn cannot go on without it.
    let stop = || {
        CodedError::new("internal_error", "generator raised StopIteration").with_error_type("RuntimeError")
    };
    if state.locals.opening_request {
        task_index = messages
            .iter()
            .position(|message| starts(message, "SYLVIA_GM_OPENING_TASK "))
            .ok_or_else(stop)?;
        if task_index + 1 < messages.len()
            && messages[task_index + 1].message.get("role") == Some(&json!("user"))
        {
            task_index += 1;
        }
    } else if state.locals.direct_response {
        task_index = messages
            .iter()
            .position(|message| starts(message, "SYLVIA_PLAYER_ACTION_RESPONSE_TASK "))
            .ok_or_else(stop)?;
    }
    let suffix: Vec<Tagged> = messages[task_index + 1..].to_vec();
    let prefix: Vec<Tagged> = messages[..task_index].to_vec();
    let attempted = persisted_campaign_file_change(&suffix);
    state.locals.campaign_file_mutation_attempted = attempted.is_some();
    state.locals.campaign_file_change_refused_by_rules = attempted == Some(true);
    if refused_after_shown_scene(&suffix) {
        state.locals.shown_refusal = ShownRefusal::Untold;
    }
    let player_actions: Vec<String> = input
        .history
        .messages
        .iter()
        .filter(|message| message.kind() == SessionMessageKind::User)
        .map(|message| message.content().get("text").map_or_else(String::new, python_text))
        .collect();
    state.locals.previous_player_action =
        (player_actions.len() >= 2).then(|| player_actions[player_actions.len() - 2].clone());
    let mut previous = state.locals.canonical_player_narration.iter().rev().find_map(|record| {
        record.get("text").and_then(Json::as_str).filter(|text| !text.is_empty()).map(str::to_owned)
    });
    if previous.is_none() {
        previous = prefix.iter().rev().find_map(|message| {
            let content =
                message.message.get("content").and_then(Json::as_str).filter(|text| !text.is_empty())?;
            let calls = message.message.get("tool_calls").is_some_and(sylvia_domain::json_read::is_set);
            (message.message.get("role") == Some(&json!("assistant")) && !calls).then(|| content.to_owned())
        });
    }
    state.locals.previous_player_facing_response = previous;
    state.locals.resumed_messages = suffix;
    Ok(())
}

/// A held draft or a settled Campaign File result in the resumed suffix of the exchange.
pub fn resume_exchange_results(state: &mut ProviderTurnState) -> CodedResult<()> {
    let invalid = |message: &str| rejected_with(message, "provider_tool_evidence_invalid");
    let resumed = state.locals.resumed_messages.clone();
    for message in resumed.iter().map(|tagged| &tagged.message) {
        if message.get("role") == Some(&json!("assistant")) {
            let raw_calls = message.get("tool_calls");
            // A reply without calls is a held draft; words beside calls are the GM's own notes,
            // never the response.
            let draft = message
                .get("content")
                .filter(|content| content != &&json!(""))
                .filter(|_| !raw_calls.is_some_and(sylvia_domain::json_read::is_set));
            if let Some(Json::String(content)) = draft {
                state.locals.buffered_narration = Some(content.clone());
                state.locals.buffered_response_blocks = None;
                state.locals.buffered_raw_response_blocks = None;
                state.obligations.buffered_narration_needs_disposition = true;
            }
            if let Some(Json::Array(calls)) = raw_calls {
                for call in calls {
                    let Some(Json::Object(function)) = call.as_object().and_then(|call| call.get("function"))
                    else {
                        continue;
                    };
                    if !function.get("name").and_then(Json::as_str).is_some_and(is_campaign_file_tool) {
                        continue;
                    }
                    // `except (json.JSONDecodeError, ValueError, AttributeError): pass`.
                    let raw = function.get("arguments").map_or_else(|| "{}".to_owned(), python_text);
                    let Ok(arguments) = sylvia_base::json::loads(&raw) else { continue };
                    let Some(arguments) = arguments.as_object() else { continue };
                    match arguments.get(CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT) {
                        Some(blocks @ Json::Array(_)) => {
                            let Ok(blocks) = validated_raw_response_blocks(blocks, true) else { continue };
                            state.locals.buffered_raw_response_blocks = Some(blocks);
                            state.locals.buffered_narration = None;
                            state.locals.buffered_response_blocks = None;
                            state.obligations.buffered_narration_needs_disposition = true;
                        }
                        Some(Json::String(text))
                            if !sylvia_base::text::strip(text).is_empty()
                                && !contains_serialized_tool_call(text) =>
                        {
                            state.locals.buffered_narration = Some(text.clone());
                            state.locals.buffered_response_blocks = None;
                            state.locals.buffered_raw_response_blocks = None;
                            state.obligations.buffered_narration_needs_disposition = true;
                        }
                        _ => {}
                    }
                }
            }
            if raw_calls.is_some_and(sylvia_domain::json_read::is_set) {
                state.obligations.pending_failed_tool_call = false;
            }
        }
        if message.get("role") != Some(&json!("tool")) {
            continue;
        }
        let raw = message.get("content").map_or_else(|| "{}".to_owned(), python_text);
        let Ok(Json::Object(result)) = sylvia_base::json::loads(&raw) else { continue };
        let status = result.get("status").cloned().unwrap_or(Json::Null);
        let status = status.as_str();
        let optional = result.get("correction_optional").is_some_and(sylvia_domain::json_read::is_set);
        if matches!(status, Some("rejected" | "action_failed")) && !optional {
            state.obligations.pending_failed_tool_call = true;
        }
        if matches!(status, Some("campaign_file_updated" | "action_committed")) {
            state.progress.any_commit_in_exchange = true;
        }
        if let Some(settled @ ("campaign_file_updated" | "campaign_file_unchanged")) = status {
            let blocks = match result.get("response_blocks") {
                None | Some(Json::Null) => None,
                Some(blocks) => Some(
                    validate_response_blocks(blocks)
                        .map_err(|_| invalid("Persisted Campaign File response blocks are invalid"))?,
                ),
            };
            let had_blocks = blocks.is_some();
            state.locals.buffered_response_blocks = blocks;
            match result.get("player_facing_response") {
                None | Some(Json::Null) => {}
                Some(Json::String(text)) if !sylvia_base::text::strip(text).is_empty() => {
                    state.locals.buffered_narration = Some(text.clone());
                    if !had_blocks {
                        state.locals.buffered_raw_response_blocks = None;
                    }
                }
                Some(_) => return Err(invalid("Persisted Campaign File disposition narration is invalid")),
            }
            if settled == "campaign_file_updated" {
                state.progress.campaign_file_commit_in_exchange = true;
            }
            state.progress.campaign_file_disposition_in_exchange = true;
            state.locals.closing_words_shown = result.get(ANSWER_OWED) == Some(&json!(true));
            if state.locals.buffered_narration.is_some() || state.locals.closing_words_shown {
                state.obligations.buffered_narration_needs_disposition = false;
                state.obligations.campaign_file_narration_pending = false;
            } else {
                state.obligations.campaign_file_narration_pending = true;
            }
        }
        if status == Some("action_committed") {
            state.progress.campaign_file_disposition_in_exchange = false;
            state.obligations.campaign_file_narration_pending = false;
        }
        if status == Some("action_committed")
            || !matches!(
                status,
                Some("rejected" | "action_failed" | "campaign_file_updated" | "campaign_file_unchanged")
            )
        {
            state.locals.buffered_narration = None;
            state.locals.buffered_response_blocks = None;
            state.locals.buffered_raw_response_blocks = None;
            state.obligations.buffered_narration_needs_disposition = false;
        }
    }
    if state.locals.buffered_narration.is_some() && settled_disposition_still_owes_ooc_acknowledgement(state)
    {
        return Err(invalid("Persisted OOC turn response omits its acknowledgement"));
    }
    let held =
        state.locals.buffered_narration.is_some() || state.locals.buffered_raw_response_blocks.is_some();
    let force = held && state.obligations.buffered_narration_needs_disposition;
    state.obligations.force_campaign_file_update = force;
    Ok(())
}

/// Count one mistake: the correction attempt it gets, or the question for the player at the limit.
fn count_mistake(state: &mut ProviderTurnState, mistake: Mistake) -> TurnResult<i64> {
    match state.mistakes.record() {
        AfterMistake::Correct { attempt } => Ok(attempt),
        AfterMistake::AskPlayer => Err(ask_player(mistake).into()),
    }
}

/// Whether every refused call in the batch was refused only to give the model the definition of a
/// mechanic it had not read.
fn only_definitions_delivered(state: &ProviderTurnState) -> bool {
    let results = &state.locals.local_tool_results;
    !state.locals.local_tool_failures.is_empty()
        && state.locals.local_tool_failures.iter().all(|call_id| {
            results.get(call_id).and_then(|result| result.get("code")).and_then(Json::as_str)
                == Some(crate::tool_loader::UNREAD_CODE)
        })
}

/// A game call refused after the closing scene may be something the scene told. The Campaign File
/// update names its own collections.
fn note_refused_action(state: &mut ProviderTurnState) {
    let locals = &mut state.locals;
    let refused = locals
        .required_tool_failures
        .iter()
        .filter_map(|id| locals.mechanics_tool_names.get(id))
        .any(|name| !is_campaign_file_tool(name));
    if locals.closing_words_shown && refused && !locals.unsaved.iter().any(|name| name == REFUSED_ACTION) {
        locals.unsaved.push(REFUSED_ACTION.into());
    }
}

/// Asks the provider to release its between-request state unless the turn ended narrated.
struct ReleaseUnlessNarrated(Option<Arc<dyn Provider>>);

impl Drop for ReleaseUnlessNarrated {
    fn drop(&mut self) {
        if let Some(provider) = self.0.take() {
            release_provider_idle_soon(provider);
        }
    }
}

/// One turn's provider work; any ending but a returned turn (an error, Stop, the events dropped)
/// releases the provider once.
pub async fn turn_events(
    adapter: &Arc<ProviderSessionAdapter>,
    input: &SessionProviderInput,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let mut release = ReleaseUnlessNarrated(Some(Arc::clone(&adapter.provider)));
    let outcome = provider_events(adapter, input, turn_id, events).await;
    if outcome.is_ok() {
        release.0 = None;
    }
    outcome
}

/// Whether a status is `paused`, `failed` or `stale`; any other value is not.
fn stopped_status(status: Option<&Json>) -> CodedResult<bool> {
    Ok(matches!(status.and_then(Json::as_str), Some("paused" | "failed" | "stale")))
}

async fn provider_events(
    adapter: &Arc<ProviderSessionAdapter>,
    input: &SessionProviderInput,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let mut state = ProviderTurnState::default();
    match play_rounds(adapter, input, turn_id, &mut state, events).await {
        // The player has the whole reply: records the GM couldn't put right don't undo it.
        Err(TurnFailure::Coded(error))
            if state.locals.closing_words_shown && error.code == ASKS_THE_PLAYER =>
        {
            let mistake = asked_player_about(&error);
            narration::end_told_reply(&mut state, mistake, turn_id, events).await?;
        }
        outcome => outcome?,
    }
    if state.locals.closing_words_shown && ooc_answer_is_owed(&state) {
        return answer_after_the_scene(adapter, input, turn_id, &mut state, events).await;
    }
    Ok(())
}

/// The player has the whole reply, and nothing in it answers what they wrote out of character: get
/// that answer and show it after the scene. The reply is told either way, so a provider that fails
/// here, or gives no answer within the limit of mistakes, only leaves the answer out.
async fn answer_after_the_scene(
    adapter: &Arc<ProviderSessionAdapter>,
    input: &SessionProviderInput,
    turn_id: &str,
    state: &mut ProviderTurnState,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    // The answer may have come with a disposition that was refused.
    let held = state
        .locals
        .buffered_raw_response_blocks
        .take()
        .filter(|blocks| !blocks.is_empty() && blocks.iter().all(is_ooc));
    if let Some(blocks) = held {
        return narration::show_ooc_answer(blocks, events).await;
    }
    match ask_for_the_answer(adapter, input, turn_id, state, events).await {
        Ok(true) => narration::record_final_narration(state, input, events).await,
        Err(error) if input.control.cancelled() => Err(error),
        Ok(false) | Err(_) => {
            sylvia_provider::log::warning_code(sylvia_provider::log::ANSWER_NOT_GIVEN);
            Ok(())
        }
    }
}

/// Ask for the out-of-character answer alone, as the turn's narration. `false` when none came
/// within the limit.
async fn ask_for_the_answer(
    adapter: &Arc<ProviderSessionAdapter>,
    input: &SessionProviderInput,
    turn_id: &str,
    state: &mut ProviderTurnState,
    events: &mut dyn TurnEvents,
) -> TurnResult<bool> {
    state.obligations = TurnObligations { campaign_file_narration_pending: true, ..Default::default() };
    state.locals.buffered_narration = None;
    state.locals.buffered_response_blocks = None;
    state.locals.answering_ooc = true;
    state.mistakes.clear();
    loop {
        prepare_round_catalog(adapter, state, input, turn_id).await?;
        prepare_provider_round(adapter, state, input, turn_id).await?;
        input.control.progress.set_closing(true);
        state.locals.current_application_controls.push(system(text("owed_answer").to_owned()).message);
        stream_provider_round(adapter, state, input, turn_id, events).await?;
        let answer = adapter.filter_private_deliberation(&state.locals.assistant_text.concat());
        if state.locals.assemblies.is_empty()
            && !sylvia_base::text::strip(&answer).is_empty()
            && !contains_serialized_tool_call(&answer)
        {
            state.locals.narration = answer;
            return Ok(true);
        }
        if let AfterMistake::AskPlayer = state.mistakes.record() {
            return Ok(false);
        }
    }
}

async fn play_rounds(
    adapter: &Arc<ProviderSessionAdapter>,
    input: &SessionProviderInput,
    turn_id: &str,
    state: &mut ProviderTurnState,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    prepare_turn_recovery(adapter, state, input, events).await?;
    restore_saved_turn_progress(state, input)?;
    resume_exchange_results(state)?;
    if buffered_narration_is_settled(state) {
        let text = state.locals.buffered_narration.clone().unwrap_or_default();
        let response_blocks = state.locals.buffered_response_blocks.clone();
        return events.emit(ProviderEvent::Talk { text, response_blocks, response_id: None }).await;
    }
    let names = state
        .locals
        .participants
        .iter()
        .filter_map(|participant| {
            let name = participant.data().get("name").filter(|name| !name.is_null())?;
            Some((participant.participant_id().to_owned(), python_text(name)))
        })
        .collect();
    state.locals.entity_display_names = names;
    // Useful tool work continues until completion or cancellation; engine bookkeeping does not
    // consume a model request, and there is no arbitrary total-round cutoff.
    state.locals.provider_round = 0;
    state.obligations.engine_transition_review_pending = false;
    let mut stopped = false;
    for result in &state.locals.saved_sequence_results {
        if stopped_status(result.get("status"))?
            || result.get("provider_execution_stopped") == Some(&Json::Bool(true))
        {
            stopped = true;
            break;
        }
    }
    state.progress.sequence_execution_stopped = stopped;
    beats::begin(adapter, state, input, events).await?;
    hand_back::restore(adapter, state, input, turn_id, events).await?;
    if shown_closing_completes_the_turn(state) {
        // The stopped reply had told its story and recorded it.
        return Ok(());
    }
    loop {
        prepare_round_catalog(adapter, state, input, turn_id).await?;
        hand_back::check_second_turn(adapter, state, turn_id, events).await?;
        if required_transition_can_run(state) {
            input.control.progress.set_closing(false);
            execute_required_transition(adapter, state, input, turn_id, events).await?;
            beats::show_transition(adapter, state, events).await?;
            continue;
        }
        if actor_decision_can_be_requested(state) {
            // Read only after required bookkeeping has drained and refreshed.
            let campaign_id = state.locals.campaign_id.clone();
            let request = adapter.turn_owner()?.actor_decision_request(&campaign_id, turn_id).await?;
            let requested = request.is_some();
            state.locals.actor_request = request;
            if requested {
                input.control.progress.set_closing(false);
                input.control.progress.set_actor(beats::actor_label(state).as_deref());
                let decided = run_required_actor_decision(adapter, state, input, turn_id, events).await;
                input.control.progress.set_actor(None);
                decided?;
                beats::show_carried_out(adapter, state, events).await?;
                continue;
            }
        }
        prepare_provider_round(adapter, state, input, turn_id).await?;
        input.control.progress.set_closing(round_closes_the_response(state));
        stream_provider_round(adapter, state, input, turn_id, events).await?;
        if state.locals.assemblies.is_empty() {
            state.locals.narration = state.locals.assistant_text.concat();
            if held_campaign_file_narration_is_needed(state) {
                // The decision has just seen a held narration.
                state.locals.narration = state.locals.buffered_narration.clone().unwrap_or_default();
            }
            let narration = state.locals.narration.clone();
            if contains_serialized_tool_call(&narration) {
                let attempt = count_mistake(state, Mistake::ToolSyntaxAsText)?;
                let control = text("tool_syntax_as_text")
                    .replace("{attempt}", &attempt.to_string())
                    .replace("{corrections}", &CORRECTIONS.to_string());
                state.locals.current_application_controls.push(system(control).message);
                continue;
            }
            if narration.is_empty() {
                narration::record_empty_completion(state, turn_id, events).await?;
                let attempt = count_mistake(state, Mistake::EmptyReply)?;
                retry_empty_completion(state, attempt)?;
                continue;
            }
            if narration_repeats_previous_player_response(state) {
                let attempt = count_mistake(state, Mistake::RepeatedResponse)?;
                narration::retry_repeated_response(state, attempt, turn_id, events).await?;
                continue;
            }
            if required_tool_call_is_missing(state) {
                let attempt = count_mistake(state, Mistake::ProseInsteadOfToolCall)?;
                narration::retry_missing_tool_call(state, attempt, turn_id, events).await?;
                continue;
            }
            if narration_needs_private_correction(state) {
                // At the limit the planning is filtered out rather than asked about: what is left
                // is the scene.
                if let AfterMistake::Correct { attempt } = state.mistakes.record() {
                    narration::retry_private_deliberation(state, attempt)?;
                    continue;
                }
                let filtered = adapter.filter_private_deliberation(&state.locals.narration);
                state.locals.narration = filtered.clone();
                if filtered.is_empty() {
                    return Err(ask_player(Mistake::PrivatePlanning).into());
                }
            }
            if campaign_file_needs_narration(state) {
                return narration::record_held_narration(state, input, events).await;
            }
            if campaign_file_must_be_settled(state) {
                let attempt = count_mistake(state, Mistake::CampaignFileUnsettled)?;
                narration::retry_missing_campaign_file_update(state, attempt, turn_id, events).await?;
                continue;
            }
            if required_tool_correction_was_abandoned(state) {
                let attempt = count_mistake(state, Mistake::AbandonedCorrection)?;
                retry_rejected_tool_call(state, Some(attempt))?;
                continue;
            }
            state.mistakes.clear();
            if round_needs_gm_decision(state) {
                narration::preserve_boundary_narration(state, turn_id, events).await?;
                continue;
            }
            if round_needs_player_intent_resolution(state) {
                narration::preserve_player_intent_narration(state, turn_id, events).await?;
                continue;
            }
            if state.locals.campaign_file_disposition_supported {
                narration::retain_campaign_file_narration(state, turn_id, events).await?;
                continue;
            }
            return narration::record_final_narration(state, input, events).await;
        }
        prepare_tool_batch(adapter, state, input, turn_id, events).await?;
        execute_tool_batch(adapter, state, input, turn_id, events).await?;
        reconcile_tool_batch(adapter, state, input, turn_id, events).await?;
        if tool_round_needs_correction(state) {
            // The refused reply's words stay a draft; what its other calls committed is shown
            // without them.
            beats::show_carried_out(adapter, state, events).await?;
            input.control.progress.expect_correction();
            if state.locals.round_has_non_narrative_call {
                state.locals.buffered_narration = None;
                state.locals.buffered_response_blocks = None;
                state.locals.buffered_raw_response_blocks = None;
                state.obligations.buffered_narration_needs_disposition = false;
            } else if state.locals.buffered_narration.is_some()
                || state.locals.buffered_raw_response_blocks.is_some()
            {
                state.obligations.force_campaign_file_update = true;
            }
            // A loader refusal that hands the model an unread mechanic's definition is how the
            // definition loads, as a deferred tool's schema does, so it is not a mistake.
            let attempt = if only_definitions_delivered(state) {
                None
            } else {
                note_refused_action(state);
                let mistake = if state.progress.ruleset_failed {
                    Mistake::RulesetFailure
                } else {
                    Mistake::RejectedCall
                };
                Some(count_mistake(state, mistake)?)
            };
            if state.locals.required_tool_failures.is_empty() {
                state.obligations.pending_failed_tool_call = false;
                let mut recovery = text("optional_reference_recovery").to_owned();
                if let Some(note) = super::shown_words::unshown_words_note(state) {
                    recovery = format!("{} {}", recovery.trim_end(), note.trim_end());
                }
                let control = system(recovery).message;
                state.locals.current_application_controls.push(control);
                continue;
            }
            state.obligations.pending_failed_tool_call = true;
            retry_rejected_tool_call(state, attempt)?;
            continue;
        }
        state.mistakes.clear();
        // Every call of this batch was carried out, so a correction an earlier round owed is made.
        state.obligations.pending_failed_tool_call = false;
        beats::after_carried_out_batch(adapter, state, events).await?;
        if state.progress.campaign_file_disposition_in_exchange {
            narration::record_unsaved_replies(state, turn_id, events).await?;
        }
        if tool_round_can_release_narration(state) {
            let text = state.locals.buffered_narration.clone().unwrap_or_default();
            let response_blocks = state.locals.buffered_response_blocks.clone();
            if response_blocks.iter().flatten().any(is_ooc) {
                state.locals.ooc_answer_shown = true;
            }
            return events.emit(ProviderEvent::Talk { text, response_blocks, response_id: None }).await;
        }
        if shown_closing_completes_the_turn(state) {
            // The player has read the closing scene since it was shown; the disposition only
            // recorded the file's changes.
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{object, persisted_campaign_file_change, refused_after_shown_scene, Json, Tagged};
    use serde_json::json;

    fn change(call_id: &str, code: &str) -> [Tagged; 2] {
        let arguments = json!({"state_change": "changed", "memories": [{"text": "A debt."}]}).to_string();
        let call = json!({"id": call_id, "type": "function",
                          "function": {"name": "update_campaign_file", "arguments": arguments}});
        let result = json!({"status": "rejected", "code": code}).to_string();
        [
            Tagged::plain(object(vec![
                ("role", json!("assistant")),
                ("tool_calls", Json::Array(vec![call])),
            ])),
            Tagged::plain(object(vec![
                ("role", json!("tool")),
                ("tool_call_id", json!(call_id)),
                ("content", json!(result)),
            ])),
        ]
    }

    /// A turn picked up again knows what its last attempted change was refused for.
    #[test]
    fn a_resumed_turn_reads_its_last_attempted_change() {
        let rules = change("call-1", "ruleset_precondition_failed");
        let shape = change("call-2", "campaign_file_update_invalid");
        assert_eq!(persisted_campaign_file_change(&[]), None);
        assert_eq!(persisted_campaign_file_change(&rules), Some(true));
        let corrected: Vec<Tagged> = rules.iter().chain(&shape).cloned().collect();
        assert_eq!(persisted_campaign_file_change(&corrected), Some(false));
    }

    /// It also knows whether the player had read the scene that told the refused change.
    #[test]
    fn a_resumed_turn_reads_that_the_refused_scene_was_shown() {
        let unshown = change("call-1", "ruleset_precondition_failed");
        assert!(!refused_after_shown_scene(&unshown));
        let mut shown = unshown;
        let result = json!({"status": "rejected", "code": "ruleset_precondition_failed",
                            "closing_scene_already_shown": true});
        shown[1].message.insert("content".into(), json!(result.to_string()));
        assert!(refused_after_shown_scene(&shown));
    }
}
