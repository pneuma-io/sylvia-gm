//! One round's tool batch: its calls admitted and recorded (`prepare_tool_batch`), then each one
//! checked and run (`execute_tool_batch`): a history or argument read, a reference read or
//! knowledge search, an action-sequence operation (`execute_action_sequence_call`), the Campaign
//! File disposition, or a mechanic, which is handed to the session loop as an action
//! (`submit_mechanics_call`); then the batch's results reconciled (`reconcile_tool_batch`).

use super::loader::{
    loader_mechanic_names, read_loader_mechanic, refuse_unread_mechanic, unwrap_loader_call,
};
use super::state::{chosen, ProviderTurnState, ShownRefusal, ToolCallAssembly};
use super::tool_checks::{
    load_arguments, prepare_campaign_file_revision, read_selected_arguments, record_campaign_file_rejection,
    record_fixed_tool_refusal, record_missing_tool_fields, record_unchanged_campaign_file,
    record_updated_campaign_file, reject_invalid_revision, reject_invalid_tool_json,
    reject_ruleless_mechanics, reject_unavailable_tool, restore_unchanged_narration,
    settle_campaign_file_narration, unwrap_selected_arguments, validate_revision_speakers, RULESET_REFUSAL,
};
use super::{TurnEvents, TurnResult};
use crate::argument_contracts::ARGUMENTS_TOOL_NAME;
use crate::json_map::object;
use crate::native_continuation::attach_chat_metadata;
use crate::owner_port::AuthorityFailure;
use crate::provider_session::arguments::{
    derive_mechanics_parameters, missing_required_arguments, normalize_state_references, DerivationError,
};
use crate::provider_session::campaign_file::{
    campaign_file_arguments_establish_changes, changed_collections, current_referenced_entities,
    project_response_blocks, unsupported_response_speaker_ids, validated_raw_response_blocks,
};
use crate::provider_session::context::{
    is_command_rejected, persisted_selected_party_roles, ProviderSessionAdapter,
};
use crate::provider_session::control_texts::preparation_keeps_intent_pending;
use crate::provider_session::narration_facts::{
    action_sequence_narration_facts, mechanics_narration_facts, PRESENTATION_KEYS,
};
use crate::provider_session::tagged::{Tagged, LEDGER_ENTRY_KEY};
use crate::provider_session::tools::{
    resolve_provider_tool_alias, CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT, NARRATE_BLOCKS_ARGUMENT,
    PREPARATION_INTENT_ARGUMENT,
};
use crate::provider_turn::decisions::{
    committed_tool_resolves_player_boundary, disposition_words_check, is_narrate, ooc_answer_is_owed,
    round_closes_the_response, tool_call_needs_fresh_catalog, WordsCheck,
};
use crate::provider_turn::round::current_combat_state;
use crate::session_loop::{ProviderActionFeedback, ProviderEvent, SessionProviderInput};
use crate::stateless_mcp::listing::OPEN_QUESTION_CATEGORY;
use crate::stateless_mcp::{call_action_sequence_tool, safe_error};
use crate::tool_args::{self, NonBlank};
use serde::Deserialize;
use serde_json::{json, Value as Json};
use std::collections::HashSet;
use std::sync::OnceLock;
use sylvia_app::authority::actions::ActionExecution;
use sylvia_base::{text, CodedError, CodedResult, JsonMap};
use sylvia_domain::authority::{ActionCommand, ActionStatus, CanonicalEventType, ModelToolBehavior};

fn texts() -> &'static Json {
    static TEXTS: OnceLock<Json> = OnceLock::new();
    TEXTS.get_or_init(|| {
        serde_json::from_str(include_str!("tool_batch_texts.json")).expect("exported texts are JSON")
    })
}

/// One exported `execute_tool_batch` instruction, by its result's code.
fn batch_instruction(key: &str) -> &'static str {
    texts()["batch_instructions"][key].as_str().unwrap_or_else(|| panic!("no exported instruction {key}"))
}

/// Whether the Ruleset refused a call for a reason no argument can fix: a precondition that names no
/// field to correct, such as a target out of range, or a rule at fault that is refused whole, whose
/// result has a refusal's details. `code` and `validation` are the call result's.
fn refused_by_the_rules(code: Option<&Json>, validation: Option<&Json>) -> bool {
    let refused = code.and_then(Json::as_str) == Some(RULESET_REFUSAL)
        || (failed_in_the_ruleset(code) && validation.is_some());
    refused
        && validation
            .and_then(|validation| validation.get("field_paths"))
            .and_then(Json::as_array)
            .is_none_or(Vec::is_empty)
}

/// A Ruleset that could not complete the operation, rather than one that refused its inputs.
fn failed_in_the_ruleset(code: Option<&Json>) -> bool {
    code.and_then(Json::as_str) == Some("tool_execution_failed")
}

/// Record the current call's result and, for a refusal, its failure.
fn leave(state: &mut ProviderTurnState, result: JsonMap, failed: bool) -> CodedResult<()> {
    let call_id = state.locals.assembly.call_id.clone();
    state.locals.local_tool_results.insert(call_id.clone(), result);
    if failed {
        state.locals.local_tool_failures.insert(call_id);
    }
    Ok(())
}

/// `{"status": "rejected", "code": code}`, a failure.
fn reject_code(state: &mut ProviderTurnState, code: &str) -> CodedResult<()> {
    leave(state, object(vec![("status", json!("rejected")), ("code", json!(code))]), true)
}

/// `state.assembly = assembly`, with the same assembly kept in `assemblies` (under `key`) and in
/// `ordered` (at `position`), kept as one value.
fn set_assembly(
    state: &mut ProviderTurnState,
    key: i64,
    position: usize,
    assembly: ToolCallAssembly,
) -> CodedResult<()> {
    state.locals.ordered[position] = assembly.clone();
    state.locals.assemblies.insert(key, assembly.clone());
    state.locals.assembly = assembly;
    Ok(())
}

/// Order the round's calls, give each an identity and its resolved name, record the assistant's
/// tool-call message in the exchange and emit it as evidence.
pub async fn prepare_tool_batch(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let mut keys: Vec<i64> = state.locals.assemblies.keys().copied().collect();
    keys.sort_unstable();
    let ordered: Vec<ToolCallAssembly> =
        keys.iter().map(|key| state.locals.assemblies[key].clone()).collect();
    let has_text = !state.locals.assistant_text.is_empty();
    state.locals.ordered = ordered.clone();
    if !ordered.is_empty() && has_text {
        state.obligations.provisional_tool_prose_pending = true;
    }
    let mut ids = HashSet::new();
    for (position, assembly) in ordered.iter().enumerate() {
        let mut assembly = assembly.clone();
        // A call without an id, or with another's in the same reply, gets its own: each call's result
        // is kept under its id.
        if assembly.call_id.is_empty() || !ids.insert(assembly.call_id.clone()) {
            assembly.call_id = format!("call-{}", adapter.uuid_hex());
        }
        set_assembly(state, keys[position], position, assembly)?;
    }
    // On the loader, the calls as the model sent them: the in-turn exchange carries these with
    // the provider's native output, which a Responses or Gemini route checks against them.
    state.locals.mechanic_narration.clear();
    let mut sent_calls = None;
    // `unwrap_loader_calls(...)`: on the loader, a `call_mechanic` call as the mechanic it names.
    if let Some(names) = loader_mechanic_names(adapter, input) {
        sent_calls = Some(state.locals.ordered.clone());
        for (position, key) in keys.iter().enumerate() {
            let assembly = &state.locals.ordered[position].clone();
            let unwrapped = unwrap_loader_call(&names, state, assembly)?;
            if assembly.name == crate::tool_loader::MECHANIC_TOOL_NAME
                && resolve_provider_tool_alias(&unwrapped.name, &state.locals.aliases)
                    .is_some_and(|(_, tool)| tool.category == "mechanic")
            {
                if let Ok(wrapper) = load_arguments(&assembly.arguments)? {
                    if let Some(words) = wrapper.get("narrate").cloned() {
                        state.locals.mechanic_narration.insert(position, words);
                    }
                }
            }
            set_assembly(state, *key, position, unwrapped)?;
        }
    }
    for (position, key) in keys.iter().enumerate() {
        let mut assembly = state.locals.ordered[position].clone();
        if let Some((name, _)) = resolve_provider_tool_alias(&assembly.name, &state.locals.aliases) {
            assembly.name = name.to_owned();
        }
        set_assembly(state, *key, position, assembly)?;
    }
    let aliases = &state.locals.aliases;
    let ordered = state.locals.ordered.clone();
    let non_narrative = ordered.iter().any(|assembly| {
        resolve_provider_tool_alias(&assembly.name, aliases)
            .is_none_or(|(_, tool)| tool.category != "narrative_state")
    });
    state.locals.round_has_non_narrative_call = non_narrative;
    let call_list = |assemblies: &[ToolCallAssembly]| -> Vec<Json> {
        assemblies
            .iter()
            .map(|assembly| {
                json!({
                    "id": assembly.call_id, "type": "function",
                    "function": {
                        "name": if assembly.name.is_empty() { "unavailable_tool" } else { assembly.name.as_str() },
                        "arguments": if assembly.arguments.is_empty() { "{}" } else { assembly.arguments.as_str() },
                    },
                })
            })
            .collect()
    };
    // A narrated envelope cannot be reconstructed from mechanic inputs alone. Preserve the
    // provider call in the journal so a continued thread sees exactly the words it supplied.
    let mut saved = ordered.clone();
    if let Some(sent) = &sent_calls {
        for &position in state.locals.mechanic_narration.keys() {
            saved[position] = sent[position].clone();
        }
    }
    let raw_calls = call_list(&saved);
    let text: String = state.locals.assistant_text.concat();
    // Sylvia's copy keeps the words the model wrote beside its calls, released or not, so it sees
    // what it wrote (D53); 0.4.1 dropped them beside mechanics.
    let dropped = non_narrative && !crate::context_ledger::keeps_words_beside_calls();
    let content = if dropped || text.is_empty() { Json::Null } else { Json::String(text) };
    let assistant_message = object(vec![
        ("role", json!("assistant")),
        ("content", content),
        ("tool_calls", Json::Array(raw_calls)),
    ]);
    let native_content = state.locals.native_assistant_content.clone();
    let chat_metadata = state.locals.native_chat_metadata.clone();
    let reasoning = state.locals.assistant_reasoning.clone();
    let native_requirement = object(vec![
        ("provider_id", json!(input.session.fields().provider_id)),
        ("model_id", json!(input.session.fields().model_id)),
        ("anthropic_required", json!(native_content.is_some())),
        ("chat_completion_required", json!(chat_metadata.is_some())),
        ("reasoning_required", json!(!reasoning.is_empty())),
    ]);
    // Signed native blocks belong only to this in-memory provider exchange. The separate
    // evidence message below stays player-safe and must never persist private thinking.
    let mut in_turn = assistant_message.clone();
    // On the loader a `call_mechanic` call is saved as the mechanic it names; the provider's
    // own output still holds the `call_mechanic` call, so the in-turn exchange keeps that.
    if let Some(sent) = &sent_calls {
        in_turn.insert("tool_calls".into(), Json::Array(call_list(sent)));
    }
    if let Some(blocks) = &native_content {
        in_turn.insert(
            "anthropic_content".into(),
            Json::Array(blocks.iter().cloned().map(Json::Object).collect()),
        );
    }
    if !reasoning.is_empty() {
        in_turn.insert("reasoning_content".into(), Json::String(reasoning.concat()));
    }
    let metadata = chat_metadata.map(Json::Object);
    let in_turn = attach_chat_metadata(&in_turn, metadata.as_ref(), false)?;
    // The context ledger journals this exchange in its saved form and reattaches the native
    // blocks by reference, exactly as for the canonical evidence after the turn. Host-only tag.
    let inference_id = state.locals.inference_id.clone();
    let mut entry = assistant_message.clone();
    entry.insert(
        "_native_reference".into(),
        json!({"response_id": inference_id, "requirement": native_requirement.clone()}),
    );
    state.locals.messages.push(Tagged::with(in_turn, LEDGER_ENTRY_KEY, Json::Object(entry)));
    let mut payload = object(vec![("kind", json!("provider_tool_calls"))]);
    for (key, value) in &state.locals.context_fields {
        payload.insert(key.clone(), value.clone());
    }
    payload.insert("turn_id".into(), json!(turn_id));
    payload.insert("inference_id".into(), json!(inference_id));
    payload.insert(
        "basis_message_id".into(),
        state.locals.basis_message_id.clone().map_or(Json::Null, Json::String),
    );
    payload.insert("assistant".into(), Json::Object(assistant_message));
    payload.insert("native_continuation".into(), Json::Object(native_requirement));
    events
        .emit(ProviderEvent::Evidence { message_id: format!("{inference_id}-assistant-tools"), payload })
        .await?;
    state.progress.state_changing_call_submitted = false;
    Ok(())
}

/// The session's working context, read for `read_session_history`.
fn read_session_history(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    turn_id: &str,
) -> CodedResult<()> {
    /// What the read comes to.
    enum Read {
        Answered(JsonMap),
        Unavailable,
        Invalid,
    }
    let arguments = state.locals.assembly.arguments.clone();
    let read = match load_arguments(&arguments)? {
        Ok(Json::Object(parameters)) => {
            let working = adapter.working.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match working.get(input.session.session_id()) {
                Some(working) if working.history_retrieval_enabled() && !working.records().is_empty() => {
                    Read::Answered(working.read_history(&parameters))
                }
                // The fixed list offers the reader every round; a legacy route raises.
                Some(_) if adapter.fixed_tool_list() && adapter.ledger_active(input) => Read::Unavailable,
                _ => Read::Invalid,
            }
        }
        _ => Read::Invalid,
    };
    match read {
        Read::Answered(result) => leave(state, result, false),
        Read::Unavailable => reject_unavailable_tool(adapter, state, input, turn_id),
        Read::Invalid => leave(state, object(vec![("error", json!("Invalid history request"))]), true),
    }
}

/// `search_campaign_knowledge`'s arguments.
#[derive(Deserialize)]
struct KnowledgeSearchArguments {
    query: NonBlank,
    #[serde(default)]
    sources: Option<Vec<String>>,
    #[serde(default = "five")]
    limit: i64,
    #[serde(default)]
    offset: i64,
}

fn five() -> i64 {
    5
}

/// `read_campaign_reference`'s arguments.
#[derive(Deserialize)]
struct ReferenceReadArguments {
    source: String,
    path: String,
}

/// A reference tool: the knowledge search or an exact reference read.
async fn run_reference_tool(state: &mut ProviderTurnState, input: &SessionProviderInput) -> CodedResult<()> {
    let tool = chosen(&state.locals.catalog_tool, "tool")?.clone();
    let parameters = &state.locals.parameters;
    if tool.capability == "context.search" {
        let arguments = tool_args::parse::<KnowledgeSearchArguments>(parameters)
            .ok()
            .filter(|arguments| arguments.offset >= 0);
        let (Some(searcher), Some(arguments)) = (&input.knowledge_searcher, arguments) else {
            return reject_code(state, "campaign_knowledge_search_unavailable");
        };
        let KnowledgeSearchArguments { query, sources, limit, offset } = arguments;
        return match searcher(query.0, sources, limit, offset).await {
            Ok(matches) => leave(
                state,
                object(vec![("status", json!("knowledge_search")), ("result", Json::Object(matches))]),
                false,
            ),
            Err(error) if is_command_rejected(&error) => reject_code(state, &error.code),
            Err(error) => Err(error),
        };
    }
    let arguments = tool_args::parse::<ReferenceReadArguments>(parameters).ok();
    let (Some(reader), Some(ReferenceReadArguments { source, path })) = (&input.reference_reader, arguments)
    else {
        return reject_code(state, "campaign_reference_unavailable");
    };
    match reader(source, path).await {
        Ok(reference) => leave(
            state,
            object(vec![("status", json!("reference_read")), ("result", Json::Object(reference))]),
            false,
        ),
        Err(error) if is_command_rejected(&error) => reject_code(state, &error.code),
        Err(error) => Err(error),
    }
}

/// The rules' open question set aside because the player asked for it in words. An offer that was
/// declined leaves the result of the action that made it, which is read back like any mechanic's.
async fn run_set_question_aside(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
) -> CodedResult<()> {
    let Some(question) = state.locals.open_question.clone() else {
        return reject_code(state, "mechanics_choice_unavailable");
    };
    let owner = adapter.turn_owner()?;
    let before = owner.campaign_head(&question.campaign_id).await?;
    let call_id = state.locals.assembly.call_id.clone();
    let request_id = format!("aside-{}", adapter.uuid_hex());
    let session_id = input.session.session_id();
    let execution = match owner.set_question_aside(session_id, &request_id, &question).await {
        Ok(execution) => execution,
        Err(error) if error.is_command_rejected() => {
            let error = error.into_coded();
            return leave(
                state,
                object(vec![
                    ("status", json!("rejected")),
                    ("code", json!(error.code)),
                    ("reason", json!(error.message)),
                    ("state_changed", json!(false)),
                ]),
                true,
            );
        }
        Err(error) => return Err(error.into_coded()),
    };
    state.progress.state_changing_call_submitted = true;
    let receipt = match execution {
        ActionExecution::Receipt(receipt) => receipt,
        ActionExecution::AwaitingChoice(next) => {
            let options: Vec<&str> = next.choice.options.iter().map(|option| option.label.as_str()).collect();
            let result = object(vec![
                ("status", json!("question_set_aside")),
                ("next_question", json!({"question": next.choice.prompt, "answers": options})),
                ("instruction", json!(batch_instruction("next_question_open"))),
            ]);
            return leave(state, result, false);
        }
    };
    if receipt.status == ActionStatus::Committed {
        let entities = current_referenced_entities(&question.parameters, &before.state.state);
        let locals = &mut state.locals;
        locals.mechanics_action_ids.insert(call_id.clone(), question.action_id);
        locals.mechanics_parameters.insert(call_id.clone(), question.parameters);
        locals.mechanics_pre_entities.insert(call_id.clone(), entities);
        locals.mechanics_tool_names.insert(call_id, question.tool_name);
        return Ok(());
    }
    let reason = receipt.result.get("reason").cloned().unwrap_or(Json::Null);
    let result = object(vec![
        ("status", json!("question_set_aside")),
        ("operation", json!(question.tool_name)),
        ("carried_out", json!(false)),
        ("instruction", reason),
    ]);
    leave(state, result, false)
}

/// The Campaign File disposition: the held response, the disposition's checks, then the
/// narrative writer, and the settled result.
async fn run_campaign_file_tool(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
) -> CodedResult<()> {
    let refuse = |state: &mut ProviderTurnState, code: &str, extra: Vec<(&str, Json)>| {
        let mut result = object(vec![("status", json!("rejected")), ("code", json!(code))]);
        for (key, value) in extra {
            result.insert(key.to_owned(), value);
        }
        result.insert("state_changed".into(), json!(false));
        result.insert("instruction".into(), json!(batch_instruction(code)));
        leave(state, result, true)
    };
    if state.locals.ordered.len() != 1 {
        return refuse(state, "campaign_file_update_must_be_only_tool", Vec::new());
    }
    state.progress.state_changing_call_submitted = true;
    // Words written beside the call are the GM's own notes, never the response: the
    // response is the call's blocks, or narration held from a reply without calls.
    prepare_campaign_file_revision(adapter, state).await?;
    if campaign_file_arguments_establish_changes(&state.locals.parameters) {
        state.locals.unsaved = changed_collections(&state.locals.parameters);
    }
    let shown_refusal = state.locals.shown_refusal;
    if disposition_words_check(state) == WordsCheck::SceneShown {
        // The closing scene is already the player's story: the disposition records it and can't
        // replace it. Only a change in it that the rules refused leaves something to add.
        return refuse(
            state,
            "campaign_file_scene_already_shown",
            vec![("field_paths", json!([CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT]))],
        );
    }
    let preparing =
        state.locals.pending_boundary.as_ref().is_some_and(|boundary| boundary.preparation.is_some());
    if preparing {
        let not_only_ooc = match &state.locals.selected_raw_blocks {
            None => true,
            Some(blocks) => {
                blocks.iter().any(|block| block.get("kind").and_then(Json::as_str) != Some("ooc"))
            }
        };
        if not_only_ooc || campaign_file_arguments_establish_changes(&state.locals.parameters) {
            return refuse(state, "campaign_preparation_pending", Vec::new());
        }
    }
    validate_revision_speakers(adapter, state).await?;
    if state.locals.ooc_ack_missing
        || state.locals.unsupported_speakers
        || (state.locals.revised_narration_supplied && state.locals.revised_raw_blocks.is_none())
    {
        return reject_invalid_revision(state);
    }
    if reject_ruleless_mechanics(adapter, state, input).await? {
        return Ok(());
    }
    settle_campaign_file_narration(state)?;
    let empty = state.locals.empty_collection_paths.clone();
    if !empty.is_empty() {
        return refuse(state, "campaign_file_empty_collections", vec![("field_paths", json!(empty))]);
    }
    let establishes = state.locals.parameters_establish_changes;
    let attempted = state.locals.campaign_file_mutation_attempted;
    // What the rules refused didn't happen, so the turn may end with nothing changed once the player
    // is told so: in a new scene, since the held one says it did, or in a passage after a shown one.
    let refused_by_rules = state.locals.campaign_file_change_refused_by_rules;
    let told = state.locals.revised_narration_supplied || shown_refusal == ShownRefusal::Told;
    if !establishes && attempted && !(refused_by_rules && told) {
        let mut result = object(vec![
            ("status", json!("rejected")),
            ("code", json!("campaign_file_unchanged_after_rejected_update")),
            ("state_changed", json!(false)),
        ]);
        let key = match shown_refusal {
            _ if !refused_by_rules => "campaign_file_unchanged_after_rejected_update",
            ShownRefusal::None => "campaign_file_unchanged_needs_new_scene",
            _ => "campaign_file_unchanged_needs_passage",
        };
        result.insert("instruction".into(), json!(batch_instruction(key)));
        return leave(state, result, true);
    }
    state.locals.mutation_attempted_before_call = attempted;
    if establishes {
        state.locals.campaign_file_mutation_attempted = true;
    }
    let Some(writer) = &input.narrative_writer else {
        return reject_code(state, "campaign_narrative_state_unavailable");
    };
    let update = match writer(state.locals.parameters.clone()).await {
        Ok(update) => update,
        Err(error) => match error.refusal() {
            Some(refusal) if error.is_command_rejected() => {
                return record_campaign_file_rejection(state, refusal)
            }
            _ => return Err(error.into_coded()),
        },
    };
    state.locals.update = update;
    if let Some(raw) = state.locals.buffered_raw_response_blocks.clone() {
        let owner = adapter.turn_owner()?;
        let campaign_id = state.locals.campaign_id.clone();
        let head = owner.campaign_head(&campaign_id).await?;
        let roles = persisted_selected_party_roles(owner, &campaign_id, &head.state.participants).await?;
        let (settled, blocks) =
            project_response_blocks(&raw, &head.state.participants, &head.continuity, roles.as_ref())?;
        state.locals.settled_narration = Some(settled.clone());
        state.locals.buffered_response_blocks = Some(blocks);
        state.locals.buffered_narration = Some(settled);
    }
    let status = match state.locals.update.get("status") {
        None => "campaign_file_updated".to_owned(),
        Some(Json::String(status)) => status.clone(),
        Some(other) => text::repr_json(other),
    };
    if status == "campaign_file_unchanged" {
        if establishes {
            return restore_unchanged_narration(state);
        }
        return record_unchanged_campaign_file(state);
    }
    record_updated_campaign_file(state)
}

/// Both forms of explicit narration use the same speaker, visibility and block checks.
/// A refusal records a failed call so neither the words nor an attached action can escape it.
async fn stage_narration(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    checked: CodedResult<Vec<JsonMap>>,
) -> CodedResult<bool> {
    let refuse = |state: &mut ProviderTurnState, code: &str, extra: Vec<(&str, Json)>| {
        let mut result = object(vec![("status", json!("rejected")), ("code", json!(code))]);
        for (key, value) in extra {
            result.insert(key.to_owned(), value);
        }
        result.insert("state_changed".into(), json!(false));
        result.insert("instruction".into(), json!(batch_instruction(code)));
        leave(state, result, true)?;
        Ok(false)
    };
    let raw = match checked {
        Ok(raw) => raw,
        Err(error) => {
            return refuse(state, "narrate_blocks_invalid", vec![("reason", json!(error.message))]);
        }
    };
    let owner = adapter.turn_owner()?;
    let campaign_id = state.locals.campaign_id.clone();
    let head = owner.campaign_head(&campaign_id).await?;
    // Nothing is recorded here, so a speaker is one the campaign knows now.
    let unknown = unsupported_response_speaker_ids(
        &raw,
        &head.state.participants,
        &head.continuity,
        &Default::default(),
    );
    if !unknown.is_empty() {
        return refuse(state, "narrate_speaker_unknown", vec![("speaker_ids", json!(unknown))]);
    }
    let roles = persisted_selected_party_roles(owner, &campaign_id, &head.state.participants).await?;
    let blocks =
        match project_response_blocks(&raw, &head.state.participants, &head.continuity, roles.as_ref()) {
            Ok((_, blocks)) => blocks,
            Err(error) if error.code == "command_rejected" || error.error_type == Some("ValueError") => {
                return refuse(state, "narrate_blocks_invalid", vec![("reason", json!(error.message))]);
            }
            Err(error) => return Err(error),
        };
    if state.locals.presented.is_some() {
        state.locals.beat_blocks.extend(blocks);
        state.locals.narrated_calls.insert(state.locals.assembly.call_id.clone());
    }
    Ok(true)
}

/// `narrate`: check a beat's blocks and speakers now, as the close's are checked, and keep them
/// projected for the player. [`super::beats`] shows them once the reply's calls are all carried
/// out; a loop that shows its response once (a Retry) does not show them on their own. A refused
/// `narrate` shows nothing, and the calls beside it stand.
async fn run_narrate(adapter: &ProviderSessionAdapter, state: &mut ProviderTurnState) -> CodedResult<()> {
    let only_blocks = state.locals.parameters.keys().all(|key| key == NARRATE_BLOCKS_ARGUMENT);
    let checked = match state.locals.parameters.get(NARRATE_BLOCKS_ARGUMENT) {
        Some(blocks) if only_blocks => validated_raw_response_blocks(blocks, false),
        _ => Err(CodedError::new("value_error", "narrate takes only blocks")),
    };
    if !stage_narration(adapter, state, checked).await? {
        return Ok(());
    }
    let key = if state.locals.presented.is_none() {
        "narrate_not_shown_here"
    } else if !state.locals.round_has_non_narrative_call && round_closes_the_response(state) {
        "narrate_shown_closing"
    } else {
        "narrate_shown"
    };
    let mut instruction = batch_instruction(key).to_owned();
    if key == "narrate_shown_closing"
        && ooc_answer_is_owed(state)
        && !state.locals.beat_blocks.iter().any(super::decisions::is_ooc)
    {
        instruction = format!("{instruction} {}", batch_instruction("narrate_closing_owes_answer"));
    }
    if state.locals.presented.is_some() {
        // One form per beat: the blocks are the beat's words, and words beside the calls are not
        // shown.
        if super::shown_words::words_beside_calls(state).is_some() {
            instruction = format!("{instruction} {}", batch_instruction("narrate_words_beside_not_shown"));
        }
    }
    let result = object(vec![
        ("status", json!("accepted")),
        ("state_changed", json!(false)),
        ("instruction", json!(instruction)),
    ]);
    leave(state, result, false)
}

/// Check and run each of the round's calls in order.
pub async fn execute_tool_batch(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let count = state.locals.ordered.len();
    for position in 0..count {
        let assembly = &state.locals.ordered[position].clone();
        state.locals.assembly = assembly.clone();
        input.control.progress.update("tool", Some(&assembly.name))?;
        if assembly.name == "read_session_history" {
            read_session_history(adapter, state, input, turn_id)?;
            continue;
        }
        // The loader's reader and a contract tool's reader are one tool: the loader reads a
        // listed mechanic's definition, and anything else falls through to the contract reader.
        if assembly.name == ARGUMENTS_TOOL_NAME
            && loader_mechanic_names(adapter, input).is_some()
            && read_loader_mechanic(adapter, state, input)?
        {
            continue;
        }
        if assembly.name == ARGUMENTS_TOOL_NAME {
            read_selected_arguments(adapter, state, input, turn_id)?;
            continue;
        }
        let Some((alias, tool)) = resolve_provider_tool_alias(&assembly.name, &state.locals.aliases) else {
            reject_unavailable_tool(adapter, state, input, turn_id)?;
            continue;
        };
        let (alias, mut tool): (String, _) = (alias.to_string(), tool.clone());
        state.locals.catalog_tool = Some(tool.clone());
        if refuse_unread_mechanic(adapter, state, input, &alias, turn_id)? {
            continue;
        }
        if tool_call_needs_fresh_catalog(state, position as i64) {
            match super::later_call::refreshed_later_tool(adapter, state, input, &tool, position).await? {
                Ok(refreshed) => {
                    tool = refreshed;
                    state.locals.catalog_tool = Some(tool.clone());
                }
                Err(not_run) => {
                    let mut result = object(vec![
                        ("status", json!("superseded_by_catalog_refresh")),
                        ("state_changed", json!(false)),
                        ("instruction", json!(batch_instruction(not_run.instruction_key()))),
                    ]);
                    if let Some(reason) = not_run.reason() {
                        result.insert("reason".into(), json!(reason));
                    }
                    leave(state, result, false)?;
                    continue;
                }
            }
        }
        let parameters = match load_arguments(&assembly.arguments)? {
            Ok(Json::Object(parameters)) => parameters,
            Ok(_) => {
                // The parameters stay as they were: nothing reads them for this call.
                let result = object(vec![
                    ("status", json!("rejected")),
                    ("code", json!("provider_tool_arguments_not_object")),
                    ("state_changed", json!(false)),
                    ("instruction", json!(batch_instruction("provider_tool_arguments_not_object"))),
                ]);
                leave(state, result, true)?;
                continue;
            }
            Err(error) => {
                reject_invalid_tool_json(state, &error)?;
                continue;
            }
        };
        state.locals.parameters = parameters;
        if !unwrap_selected_arguments(state)? {
            continue;
        }
        if adapter.fixed_tool_list() && adapter.ledger_active(input) {
            // The fixed list keeps no current choice: a value the current tool does not allow
            // is refused here, with what it allows.
            let fixed_schema = adapter
                .session_ledger(input.session.session_id())
                .and_then(|ledger| {
                    let shared = ledger.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    shared.ledger.fixed_tools.iter().flatten().find_map(|fixed| {
                        let function = fixed.get("function")?;
                        (function.get("name").and_then(Json::as_str) == Some(alias.as_str()))
                            .then(|| function.get("parameters").cloned().unwrap_or(Json::Null))
                    })
                })
                .unwrap_or_else(|| json!({}));
            let issues = crate::fixed_tool_projection::unavailable_values(
                &Json::Object(state.locals.parameters.clone()),
                &Json::Object(tool.input_schema.clone()),
                &fixed_schema,
            )
            .map_err(|error| {
                error.rejection().unwrap_or_else(|| {
                    CodedError::new("internal_error", error.message()).with_error_type(error.python_class())
                })
            })?;
            if !issues.is_empty() {
                let result = object(vec![
                    ("status", json!("rejected")),
                    ("code", json!("fixed_tool_argument_unavailable")),
                    ("state_changed", json!(false)),
                    ("validation", json!({"issues": issues})),
                    (
                        "instruction",
                        json!("Choose from each field's allowed_values and retry the call once."),
                    ),
                ]);
                leave(state, result, true)?;
                record_fixed_tool_refusal(adapter, state, input, turn_id, "argument_value")?;
                continue;
            }
        }
        let scope = state.locals.parameters.shift_remove(PREPARATION_INTENT_ARGUMENT);
        if let Some(scope) = scope {
            let checked = if tool.model_behavior != ModelToolBehavior::LeavesPlayerIntentPending {
                Err(CodedError::new(
                    "provider_player_intent_scope_invalid",
                    "This operation does not declare a preparation scope",
                )
                .with_error_type("CommandRejected"))
            } else {
                preparation_keeps_intent_pending(Some(&scope), state.obligations.player_intent_pending)
                    .map(|_| ())
            };
            match checked {
                Ok(()) => {
                    let call_id = state.locals.assembly.call_id.clone();
                    state.locals.mechanics_preparation_scopes.insert(call_id, scope);
                }
                Err(error) if is_command_rejected(&error) => {
                    let result = object(vec![
                        ("status", json!("rejected")),
                        ("code", json!(error.code)),
                        ("field_paths", json!([PREPARATION_INTENT_ARGUMENT])),
                        ("state_changed", json!(false)),
                        ("instruction", json!(error.message)),
                    ]);
                    leave(state, result, true)?;
                    continue;
                }
                Err(error) => return Err(error.into()),
            }
        }
        let campaign_id = state.locals.campaign_id.clone();
        let head = adapter.turn_owner()?.campaign_head(&campaign_id).await?;
        let derivations = tool.parameter_derivations.clone().unwrap_or_default();
        let derived =
            derive_mechanics_parameters(&state.locals.parameters, &derivations, &head.state.participants);
        state.locals.head = Some(head);
        match derived {
            Ok(derived) => state.locals.parameters = derived,
            Err(DerivationError::Rejected { code, message, field_paths }) => {
                let result = object(vec![
                    ("status", json!("rejected")),
                    ("code", json!(code)),
                    ("reason", json!(message)),
                    ("field_paths", json!(field_paths.unwrap_or_default())),
                    ("state_changed", json!(false)),
                    ("instruction", json!(batch_instruction("derivation_rejected"))),
                ]);
                leave(state, result, true)?;
                continue;
            }
            Err(DerivationError::Fault(error)) => return Err(error.into()),
        }
        let normalized = normalize_state_references(
            &state.locals.parameters,
            &tool.input_schema,
            &chosen(&state.locals.head, "head")?.state.state,
        )?;
        state.locals.parameters = normalized;
        let call_id = state.locals.assembly.call_id.clone();
        state.locals.mechanics_tool_names.insert(call_id.clone(), tool.name.clone());
        state.locals.mechanics_tool_behaviors.insert(call_id, tool.model_behavior);
        let validation_schema = state
            .locals
            .provider_tool_schemas
            .get(&assembly.name)
            .cloned()
            .unwrap_or_else(|| tool.input_schema.clone());
        let missing = missing_required_arguments(&state.locals.parameters, &validation_schema);
        let has_missing = !missing.is_empty();
        state.locals.missing = missing;
        if has_missing {
            record_missing_tool_fields(adapter, state, input, turn_id)?;
            continue;
        }
        if tool.package_id == "sylvia.application" && tool.capability.starts_with("action_sequence.") {
            execute_action_sequence_call(adapter, state, input).await?;
            continue;
        }
        if tool.category == "reference" {
            run_reference_tool(state, input).await?;
            continue;
        }
        if is_narrate(&tool) {
            run_narrate(adapter, state).await?;
            continue;
        }
        if tool.category == OPEN_QUESTION_CATEGORY {
            run_set_question_aside(adapter, state, input).await?;
            continue;
        }
        if tool.category == "narrative_state" {
            run_campaign_file_tool(adapter, state, input).await?;
            continue;
        }
        if let Some(words) = state.locals.mechanic_narration.shift_remove(&position) {
            if state.locals.presented.is_none() || !state.locals.aliases.values().any(is_narrate) {
                let code = "mechanic_narration_unavailable";
                leave(
                    state,
                    object(vec![
                        ("status", json!("rejected")),
                        ("code", json!(code)),
                        ("state_changed", json!(false)),
                        ("instruction", json!(batch_instruction(code))),
                    ]),
                    true,
                )?;
                continue;
            }
            let blocks = json!([{"kind": "narration", "text": words}]);
            let checked = validated_raw_response_blocks(&blocks, false);
            if !stage_narration(adapter, state, checked).await? {
                continue;
            }
        }
        submit_mechanics_call(adapter, state, input, turn_id, events).await?;
    }
    Ok(())
}

/// Hand one mechanic to the session loop as an action, after its contract evidence; a rejection the
/// loop writes back becomes the call's result.
pub async fn submit_mechanics_call(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let action_id = format!("action-{}", adapter.uuid_hex());
    let idempotency_key = format!("provider-{}", adapter.uuid_hex());
    let tool = chosen(&state.locals.catalog_tool, "tool")?.clone();
    let parameters = state.locals.parameters.clone();
    let head = chosen(&state.locals.head, "head")?;
    let command = ActionCommand {
        campaign_id: state.locals.campaign_id.clone(),
        action_id: action_id.clone(),
        idempotency_key,
        owner_id: adapter.owner_id().to_owned(),
        writer: input.session.role(),
        expected_revision: head.state.revision,
        turn_id: turn_id.to_owned(),
        package_id: tool.package_id.clone(),
        tool_name: tool.name.clone(),
        parameters: parameters.clone(),
        initiating_session_id: Some(input.session.session_id().to_owned()),
    };
    let pre_entities = current_referenced_entities(&parameters, &head.state.state);
    let call_id = state.locals.assembly.call_id.clone();
    state.locals.mechanics_action_ids.insert(call_id.clone(), action_id.clone());
    state.locals.mechanics_parameters.insert(call_id.clone(), parameters);
    state.locals.mechanics_pre_entities.insert(call_id.clone(), pre_entities);
    state.progress.state_changing_call_submitted = true;
    let feedback = ProviderActionFeedback::new();
    let inference_id = state.locals.inference_id.clone();
    let mut payload = object(vec![
        ("kind", json!("provider_mechanics_action_contract")),
        ("turn_id", json!(turn_id)),
        ("inference_id", json!(inference_id)),
        ("basis_message_id", state.locals.basis_message_id.clone().map_or(Json::Null, Json::String)),
        ("action_id", json!(action_id)),
        ("operation", json!(tool.name)),
        ("model_behavior", json!(tool.model_behavior.as_str())),
    ]);
    if let Some(scope) = state.locals.mechanics_preparation_scopes.get(&call_id) {
        payload.insert(PREPARATION_INTENT_ARGUMENT.into(), scope.clone());
    }
    let owner = state.locals.decision_boundary.as_ref().map(|boundary| boundary.owner.as_str().to_owned());
    payload.insert("decision_owner".into(), owner.map_or(Json::Null, Json::String));
    events
        .emit(ProviderEvent::Evidence {
            message_id: format!("{inference_id}-{call_id}-mechanics-contract"),
            payload,
        })
        .await?;
    events.emit(ProviderEvent::Action { command, feedback: Some(feedback.clone()) }).await?;
    if let Some(rejection) = feedback.rejection() {
        leave(state, rejection, true)?;
    }
    Ok(())
}

/// An action-sequence operation through the shared queue service, with its saved outcomes as
/// narration facts; when execution's reply fails, the saved queue is recovered by reading, never by
/// executing again.
pub async fn execute_action_sequence_call(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
) -> CodedResult<()> {
    let tool = chosen(&state.locals.catalog_tool, "tool")?.clone();
    let submitted = state.progress.state_changing_call_submitted;
    state.progress.state_changing_call_submitted = submitted || tool.category != "reference";
    let failure = match sequence_call(adapter, state, input, &tool.name).await {
        Ok(()) => return Ok(()),
        Err(failure) => failure,
    };
    let Some(refusal) = failure.refusal() else {
        return Err(failure.into_coded());
    };
    let feedback = safe_error(refusal);
    let code = refusal.code.to_owned();
    let owner = adapter.turn_owner()?;
    if tool.name == "execute_action_sequence" {
        // The service may have persisted a prefix before its reply failed. Recover receipts by
        // reading; never retry execution implicitly.
        state.progress.sequence_execution_stopped = true;
        let sequence_id = state.locals.parameters.get("sequence_id").cloned();
        let saved = owner
            .action_sequence(input.session.session_id(), sequence_id.as_ref())
            .await
            .map_err(AuthorityFailure::into_coded)?
            .map_or(Json::Null, Json::Object);
        let result = object(vec![
            ("kind", json!("action_sequence_result")),
            ("operation", json!(tool.name)),
            ("result", saved.clone()),
            ("execution_stopped", json!(true)),
            ("delivery_error", json!({"code": code, "reason": feedback["reason"]})),
        ]);
        leave(state, result, false)?;
        if let Json::Object(saved) = &saved {
            let campaign_id = state.locals.campaign_id.clone();
            let facts = action_sequence_narration_facts(owner, &campaign_id, saved).await?;
            state.locals.facts = facts.clone();
            if let Some(facts) = facts {
                state.locals.sequence_narration_facts.push(facts);
            }
        }
        push_stop(state, "undelivered")?;
    } else {
        let result = object(vec![
            ("status", json!("rejected")),
            ("code", json!(code)),
            ("reason", feedback["reason"].clone()),
            ("validation", feedback["validation"].clone()),
            ("state_changed", json!(false)),
        ]);
        leave(state, result, true)?;
    }
    Ok(())
}

/// The `try` body of `execute_action_sequence_call`: an `AuthorityError` it raises at any point
/// (the state it changed before stays changed) goes to the caller's `except`.
async fn sequence_call(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    name: &str,
) -> Result<(), AuthorityFailure> {
    let owner = adapter.turn_owner()?;
    let campaign_id = state.locals.campaign_id.clone();
    let parameters = state.locals.parameters.clone();
    let result =
        call_action_sequence_tool(owner, &campaign_id, input.session.session_id(), name, &parameters).await?;
    leave(state, result.clone(), false)?;
    if name == "execute_action_sequence" {
        let Some(Json::Object(saved)) = result.get("result") else {
            return Err(CodedError::rejected("Action sequence result is unavailable")
                .with_error_type("CommandRejected")
                .into());
        };
        let facts = action_sequence_narration_facts(owner, &campaign_id, saved).await?;
        state.locals.facts = facts.clone();
        if let Some(facts) = facts {
            state.locals.sequence_narration_facts.push(facts);
        }
        if matches!(saved.get("status").and_then(Json::as_str), Some("paused" | "failed" | "stale")) {
            state.progress.sequence_execution_stopped = true;
            push_stop(state, "stopped")?;
        }
    }
    Ok(())
}

/// Append one `SYLVIA_ACTION_SEQUENCE_STOP` control.
fn push_stop(state: &mut ProviderTurnState, key: &str) -> CodedResult<()> {
    let content = texts()["sequence_stops"][key].as_str().expect("an exported stop");
    state
        .locals
        .current_application_controls
        .push(object(vec![("role", json!("system")), ("content", json!(content))]));
    Ok(())
}

/// A turn value without `key`: an internal fault.
fn entry<'a, T>(map: &'a indexmap::IndexMap<String, T>, key: &str) -> CodedResult<&'a T> {
    map.get(key).ok_or_else(|| {
        CodedError::new("internal_error", text::repr_json(&Json::from(key))).with_error_type("KeyError")
    })
}

fn canonical_text(value: &Json) -> String {
    sylvia_base::json::dumps(value, sylvia_base::json::Dump::CANONICAL)
}

/// A mechanic result as the GM is given it: without `spatial_evidence`, the canonical query and
/// replay evidence (hashes, snapshot ids, query echoes). Positions and distances reach the GM in
/// the result card and the campaign state; the evidence stays in Full Audit and the saved action.
pub(crate) fn without_replay_evidence(mut result: Json) -> Json {
    if let (true, Some(fields)) = (crate::context_ledger::sends_once(), result.as_object_mut()) {
        fields.shift_remove("spatial_evidence");
    }
    result
}

/// One `{"role": "tool", ...}` result message of the round.
fn tool_message(assembly: &ToolCallAssembly, content: &Json) -> Tagged {
    Tagged::plain(object(vec![
        ("role", json!("tool")),
        ("tool_call_id", json!(assembly.call_id)),
        ("name", json!(assembly.name)),
        ("content", json!(canonical_text(content))),
    ]))
}

/// What the results of a reply's narrated calls say of their words, now that it is known whether every call
/// was carried out: they were shown to the player, or they were not and are to be sent again.
fn tell_what_was_shown(state: &mut ProviderTurnState, results: usize) -> CodedResult<()> {
    let shown = !state.progress.round_failed;
    let narrated = state.locals.narrated_calls.clone();
    for message in &mut state.locals.messages[results..] {
        let call = message.message.get("tool_call_id").and_then(Json::as_str);
        if !call.is_some_and(|call| narrated.contains(call)) {
            continue;
        }
        let content = message.message.get("content").and_then(Json::as_str).unwrap_or_default();
        let Ok(Json::Object(mut result)) = serde_json::from_str::<Json>(content) else { continue };
        // Words sent with a mechanic share its result; `narrate` has one of its own.
        if result.get("status") != Some(&json!("accepted")) {
            result.insert("narrate".into(), json!(if shown { "shown to the player" } else { "not shown" }));
        } else if !shown {
            result.insert("status".into(), json!("not_shown"));
            result.insert("instruction".into(), json!(batch_instruction("narrate_not_shown")));
        }
        message.message.insert("content".into(), json!(canonical_text(&Json::Object(result))));
    }
    Ok(())
}

/// The round's results back into the exchange, in call order. A failed optional reference read is
/// marked correctable; each mechanic's canonical result is read back from the owner (its terminal
/// event and tool result), with its narration facts and what it settles about the player's intent;
/// the results are emitted as one evidence message.
pub async fn reconcile_tool_batch(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    turn_id: &str,
    events: &mut dyn TurnEvents,
) -> TurnResult<()> {
    let reference_failure_instruction =
        texts()["reference_failure_instruction"].as_str().expect("the exported reference instruction");
    let ordered = state.locals.ordered.clone();
    let mut optional_reference_failures: indexmap::IndexSet<String> = indexmap::IndexSet::new();
    for assembly in &ordered {
        state.locals.assembly = assembly.clone();
        if !state.locals.local_tool_failures.contains(&assembly.call_id) {
            continue;
        }
        let reference = resolve_provider_tool_alias(&assembly.name, &state.locals.aliases)
            .is_some_and(|(_, tool)| tool.category == "reference");
        if !reference {
            continue;
        }
        optional_reference_failures.insert(assembly.call_id.clone());
        let results = &mut state.locals.local_tool_results;
        entry(results, &assembly.call_id)?;
        let result = results.get_mut(&assembly.call_id).expect("checked above");
        result.insert("correction_optional".into(), Json::Bool(true));
        result.insert("instruction".into(), json!(reference_failure_instruction));
    }
    let failures = state.locals.local_tool_failures.clone();
    state.locals.required_tool_failures =
        failures.iter().filter(|call_id| !optional_reference_failures.contains(*call_id)).cloned().collect();
    state.progress.round_failed = !failures.is_empty();
    state.progress.ruleset_failed = failures.iter().any(|call_id| {
        state
            .locals
            .local_tool_results
            .get(call_id)
            .is_some_and(|result| failed_in_the_ruleset(result.get("code")))
    });
    let sequence_facts = state.locals.sequence_narration_facts.clone();
    let mut round_has_any_commit = !sequence_facts.is_empty();
    let mut round_leaves_player_intent_pending = false;
    let mut round_resolves_player_intent = false;
    let mut round_refuses_player_intent = false;
    let mut round_narration_facts: Vec<JsonMap> = sequence_facts;
    let tool_messages_start = state.locals.messages.len();
    for assembly in &ordered {
        state.locals.assembly = assembly.clone();
        let local_result = state.locals.local_tool_results.get(&assembly.call_id).cloned();
        if let Some(local_result) = local_result {
            if state.locals.local_tool_failures.contains(&assembly.call_id) {
                state.progress.round_failed = true;
                let behavior = state.locals.mechanics_tool_behaviors.get(&assembly.call_id);
                if behavior == Some(&ModelToolBehavior::ResolvesPlayerIntent)
                    && refused_by_the_rules(local_result.get("code"), local_result.get("validation"))
                {
                    round_refuses_player_intent = true;
                }
            }
            state.locals.messages.push(tool_message(assembly, &Json::Object(local_result)));
            continue;
        }
        let campaign_id = state.locals.campaign_id.clone();
        let action_id = entry(&state.locals.mechanics_action_ids, &assembly.call_id)?.clone();
        let (head, action_events) =
            adapter.turn_owner()?.campaign_action_events(&campaign_id, &action_id).await?;
        let latest = |kinds: &[CanonicalEventType]| {
            action_events
                .iter()
                .rev()
                .find(|event| {
                    event.action_id.as_deref() == Some(action_id.as_str())
                        && kinds.contains(&event.event_type)
                })
                .cloned()
        };
        let terminal_event = latest(&[CanonicalEventType::ActionCommitted, CanonicalEventType::ActionFailed]);
        let tool_result_event = latest(&[CanonicalEventType::ToolResult]);
        let (Some(terminal_event), Some(tool_result_event)) = (terminal_event, tool_result_event) else {
            return Err(CodedError::new(
                "canonical_mechanic_result_unavailable",
                "Canonical mechanic result is unavailable",
            )
            .with_error_type("CommandRejected")
            .into());
        };
        let revision = head.state.revision;
        let snapshot_state = head.state.state.clone();
        let committed = terminal_event.event_type == CanonicalEventType::ActionCommitted;
        if committed {
            round_has_any_commit = true;
            let behavior = *entry(&state.locals.mechanics_tool_behaviors, &assembly.call_id)?;
            state.locals.behavior = Some(behavior);
            if behavior == ModelToolBehavior::LeavesPlayerIntentPending {
                let scope = state.locals.mechanics_preparation_scopes.get(&assembly.call_id).cloned();
                round_leaves_player_intent_pending = preparation_keeps_intent_pending(
                    scope.as_ref(),
                    state.obligations.player_intent_pending,
                )?;
            } else if committed_tool_resolves_player_boundary(state) {
                round_resolves_player_intent = true;
            }
        }
        let result_payload =
            tool_result_event.safe_payload.get("result").cloned().unwrap_or_else(|| json!({}));
        if !committed {
            state.progress.round_failed = true;
            state.progress.ruleset_failed |= failed_in_the_ruleset(result_payload.get("code"));
            state.locals.required_tool_failures.insert(assembly.call_id.clone());
        }
        // Narration facts use the full receipt; model history needs the outcome and card.
        let model_result = match (&result_payload, committed) {
            (Json::Object(result), true) => Json::Object(
                result
                    .iter()
                    .filter(|(key, _)| {
                        key.as_str() != "context" && !PRESENTATION_KEYS.contains(&key.as_str())
                    })
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            ),
            _ => result_payload.clone(),
        };
        let mut model_result = without_replay_evidence(model_result);
        // In a response shown in beats, the lines the Ruleset chose for the player are shown with
        // this result; the model is told they were shown in place of receiving them as guidance.
        let outcome_lines = if committed && state.locals.presented.is_some() {
            sylvia_app::package_mechanic::take_player_facing_lines(&mut model_result)
        } else {
            Vec::new()
        };
        adapter.turn_owner()?.record_admin_full_audit(object(vec![
            ("kind", json!("gm_mechanic_receipt")),
            ("action_id", json!(tool_result_event.action_id)),
            ("campaign_id", json!(campaign_id)),
            ("session_id", json!(input.session.session_id())),
            ("turn_id", json!(turn_id)),
            ("result", result_payload.clone()),
        ]))?;
        let parameters = entry(&state.locals.mechanics_parameters, &assembly.call_id)?.clone();
        let current_entities = current_referenced_entities(&parameters, &snapshot_state);
        let mut round_result = object(vec![
            ("status", json!(terminal_event.event_type.as_str())),
            ("action_id", json!(tool_result_event.action_id)),
            ("campaign_revision", json!(revision)),
            ("safe_payload", Json::Object(terminal_event.safe_payload.clone())),
            ("result", model_result),
            ("current_entities", Json::Object(current_entities.clone())),
        ]);
        if !outcome_lines.is_empty() {
            round_result.insert("shown_to_player".into(), json!(outcome_lines));
            round_result.insert("instruction".into(), json!(batch_instruction("outcome_lines_shown")));
            state.locals.outcome_lines.extend(outcome_lines);
        }
        if committed {
            let tool_name = entry(&state.locals.mechanics_tool_names, &assembly.call_id)?.clone();
            let transition = tool_name == "end_combat_encounter"
                || state.locals.required_transitions.iter().any(|tool| tool.name == tool_name);
            if transition {
                state.obligations.engine_transition_review_pending = false;
            }
            let previous = entry(&state.locals.mechanics_pre_entities, &assembly.call_id)?.clone();
            let combat = current_combat_state(&snapshot_state);
            round_narration_facts.push(mechanics_narration_facts(
                &tool_name,
                &result_payload,
                &current_entities,
                &previous,
                Some(&parameters),
                Some(&combat),
                Some(&state.locals.entity_display_names),
            )?);
        }
        state.locals.messages.push(tool_message(assembly, &Json::Object(round_result)));
    }
    tell_what_was_shown(state, tool_messages_start)?;
    let tool_messages: Vec<Json> = state.locals.messages[tool_messages_start..]
        .iter()
        .map(|message| Json::Object(message.message.clone()))
        .collect();
    if !tool_messages.is_empty() {
        let inference_id = state.locals.inference_id.clone();
        let mut payload = object(vec![("kind", json!("provider_tool_results"))]);
        for (key, value) in &state.locals.context_fields {
            payload.insert(key.clone(), value.clone());
        }
        payload.insert("turn_id".into(), json!(turn_id));
        payload.insert("inference_id".into(), json!(inference_id));
        payload.insert(
            "basis_message_id".into(),
            state.locals.basis_message_id.clone().map_or(Json::Null, Json::String),
        );
        payload.insert("results".into(), Json::Array(tool_messages));
        // Model results omit engine context; a resumed turn restores these exact facts. This
        // field is evidence only and never sent as history.
        if !round_narration_facts.is_empty() {
            payload.insert(
                "narration_facts".into(),
                Json::Array(round_narration_facts.iter().cloned().map(Json::Object).collect()),
            );
        }
        events
            .emit(ProviderEvent::Evidence { message_id: format!("{inference_id}-tool-results"), payload })
            .await?;
    }
    input.control.progress.update("working", None)?;
    // The rules refused the player's action itself: the declared intent cannot resolve as
    // stated, so it stops holding the turn open, and the GM can narrate why and settle it.
    if round_refuses_player_intent && !round_resolves_player_intent {
        state.obligations.player_intent_pending = false;
    }
    if round_has_any_commit {
        state.progress.any_commit_in_exchange = true;
        if round_leaves_player_intent_pending {
            state.obligations.player_intent_pending = true;
        }
        if round_resolves_player_intent {
            state.obligations.player_intent_pending = false;
        }
        if input.session.role() == sylvia_domain::authority::WriterRole::Dm {
            state.progress.campaign_file_disposition_in_exchange = false;
        }
        state.locals.buffered_narration = None;
        state.locals.buffered_response_blocks = None;
        state.locals.buffered_raw_response_blocks = None;
        state.obligations.buffered_narration_needs_disposition = false;
        state.locals.pending_narration_facts.extend(round_narration_facts);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::refused_by_the_rules;
    use serde_json::json;

    /// The player's action stops holding the turn open after either: nothing the Game Master can
    /// correct would make it go ahead.
    #[test]
    fn a_rule_at_fault_that_is_refused_whole_is_a_refusal_like_any_other() {
        let refused =
            |result: serde_json::Value| refused_by_the_rules(result.get("code"), result.get("validation"));
        for code in ["ruleset_precondition_failed", "tool_execution_failed"] {
            assert!(refused(json!({"code": code, "validation": {"field_paths": []}})), "{code}");
            assert!(!refused(json!({"code": code, "validation": {"field_paths": ["target"]}})), "{code}");
        }
        // One that ran and failed has no such details.
        assert!(!refused(json!({"code": "tool_execution_failed"})));
    }
}
