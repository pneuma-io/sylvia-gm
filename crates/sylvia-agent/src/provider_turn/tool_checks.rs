//! The tool batch's checks, refusals and settled results: what a call's arguments, the held
//! response and the Campaign File disposition are checked against, the rejection each check
//! leaves for the model, and the turn state they set.
//!
//! In context-ledger mode the fixed and one-list settings change the refusals: the one-list
//! wording, the fixed list's refusal record ([`record_fixed_tool_refusal`]), and on Sylvia's
//! tool loader its own refusal ([`super::loader::reject_loader_call`]).

use super::decisions::{disposition_words_check, ooc_answer_is_owed, WordsCheck};
use super::state::{chosen, ProviderTurnState, ShownRefusal};
use crate::argument_contracts::{
    argument_contract, read_tool_arguments, selected_schema, unwrap_arguments, ContractTool, CONTRACT_KEY,
};
use crate::json_map::object;
use crate::owner_port::AuthorityRefusal;
use crate::provider_session::campaign_file::{
    campaign_file_arguments_establish_changes, campaign_file_empty_collection_paths,
    unsupported_response_speaker_ids, validated_raw_response_blocks,
};
use crate::provider_session::context::ProviderSessionAdapter;
use crate::provider_session::tools::{model_tool_schema, CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT};
use crate::session_loop::{mechanics_rejection_feedback, SessionProviderInput};
use serde_json::{json, Value as Json};
use std::sync::OnceLock;
use sylvia_app::ruleless_play::{has_no_ruleset, mechanics_in_response, ruleless_mechanics_rejection};
use sylvia_base::json::{loads_hooked, HookFailure, HookPolicy, JsonDecodeError};
use sylvia_base::{text, CodedError, CodedResult, JsonMap};
use sylvia_domain::authority::WriterRole;

/// The code of a refusal by the Ruleset's own conditions.
pub(super) const RULESET_REFUSAL: &str = "ruleset_precondition_failed";
/// The field of a refused Campaign File change's result that says the player had already read the
/// closing scene; a turn picked up again reads it back.
pub(super) const REFUSED_AFTER_SHOWN: &str = "closing_scene_already_shown";

/// The key of a settled disposition's result when the closing scene was shown and the player's
/// out-of-character message still has no answer: a resumed turn asks for that alone.
pub(super) const ANSWER_OWED: &str = "ooc_answer_owed";

fn texts() -> &'static Json {
    static TEXTS: OnceLock<Json> = OnceLock::new();
    TEXTS.get_or_init(|| {
        serde_json::from_str(include_str!("tool_batch_texts.json")).expect("exported texts are JSON")
    })
}

/// One instruction text from `tool_batch_texts.json`.
pub(crate) fn instruction(key: &str) -> &'static str {
    texts()["instructions"][key].as_str().unwrap_or_else(|| panic!("no exported instruction {key}"))
}

/// Count each refused call once; the same category also stays in the saved tool evidence.
pub fn record_fixed_tool_refusal(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    turn_id: &str,
    reason: &str,
) -> CodedResult<()> {
    let assembly = state.locals.assembly.clone();
    if let Some(result) = state.locals.local_tool_results.get_mut(&assembly.call_id) {
        result.insert("fixed_tool_refusal".into(), json!(reason));
    }
    adapter.turn_owner()?.record_admin_full_audit(object(vec![
        ("kind", json!("gm_fixed_tool_refusal")),
        ("reason", json!(reason)),
        ("campaign_id", json!(state.locals.campaign_id.clone())),
        ("session_id", json!(input.session.session_id())),
        ("turn_id", json!(turn_id)),
        ("inference_id", json!(state.locals.inference_id.clone())),
        ("call_id", json!(assembly.call_id)),
        ("tool_name", json!(assembly.name)),
    ]))
}

/// A provider tool's name, from its `function` object when it has one.
pub fn tool_name_of(tool: &JsonMap) -> String {
    let source = match tool.get("function") {
        Some(Json::Object(function)) => function,
        _ => tool,
    };
    match source.get("name") {
        None => String::new(),
        Some(Json::String(name)) => name.clone(),
        Some(other) => text::repr_json(other),
    }
}

/// Record the current call's result and, for a refusal, its failure.
fn leave_result(state: &mut ProviderTurnState, result: JsonMap, failed: bool) -> CodedResult<()> {
    let call_id = state.locals.assembly.call_id.clone();
    state.locals.local_tool_results.insert(call_id.clone(), result);
    if failed {
        state.locals.local_tool_failures.insert(call_id);
    }
    Ok(())
}

/// Refuse a call to a tool the request does not offer, listing those it does.
pub fn reject_unavailable_tool(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    turn_id: &str,
) -> CodedResult<()> {
    // A GM that goes on acting once the story goes back is told to close, without counting a mistake;
    // one that still goes on in a later round is refused as for any other call.
    let round = state.locals.provider_round;
    if super::decisions::story_goes_back(state)
        && *state.progress.story_goes_back_told.get_or_insert(round) == round
    {
        return leave_result(state, super::later_call::NotRun::StoryGoesBack.result(), false);
    }
    if let Some(names) = super::loader::loader_mechanic_names(adapter, input) {
        super::loader::reject_loader_call(&names, state)?;
        let call_id = state.locals.assembly.call_id.clone();
        state.locals.local_tool_failures.insert(call_id);
        let invalid = state.locals.assembly.name == crate::tool_loader::MECHANIC_TOOL_NAME;
        let reason = if invalid { "mechanic_call_invalid" } else { "not_callable" };
        return record_fixed_tool_refusal(adapter, state, input, turn_id, reason);
    }
    let requested = state.locals.assembly.name.clone();
    let available: Vec<Json> = state
        .locals
        .aliases
        .iter()
        .map(|(alias, tool)| json!({"provider_tool_name": alias, "operation": tool.name}))
        .collect();
    let result = object(vec![
        ("status", json!("rejected")),
        ("code", json!("unavailable_catalog_tool")),
        ("state_changed", json!(false)),
        ("requested_provider_tool_name", Json::String(requested)),
        ("available_operations", Json::Array(available)),
        // The ledger's request lists tools that cannot be called this round.
        (
            "instruction",
            json!(instruction(if adapter.ledger_active(input) {
                "unavailable_tool_one_list"
            } else {
                "unavailable_tool_absent"
            })),
        ),
    ]);
    leave_result(state, result, true)?;
    if adapter.fixed_tool_list() && adapter.ledger_active(input) {
        record_fixed_tool_refusal(adapter, state, input, turn_id, "not_callable")?;
    }
    Ok(())
}

/// This round's tools that keep a selected value's inputs behind an argument contract, in alias
/// order.
pub fn contract_tools(state: &ProviderTurnState) -> CodedResult<Vec<ContractTool>> {
    let mut tools = Vec::new();
    for (alias, tool) in &state.locals.aliases {
        if !tool.input_schema.contains_key(CONTRACT_KEY) {
            continue;
        }
        let schema = model_tool_schema(tool, false)?;
        if let Some(contract) = argument_contract(&schema)? {
            tools.push((alias.clone(), (schema, contract)));
        }
    }
    Ok(tools)
}

/// The value, or the `JSONDecodeError`.
pub fn load_arguments(arguments: &str) -> CodedResult<Result<Json, JsonDecodeError>> {
    let text = if arguments.is_empty() { "{}" } else { arguments };
    match loads_hooked(text, HookPolicy::default()) {
        Ok(hooked) => Ok(Ok(hooked.value)),
        Err(HookFailure::Decode(error)) => Ok(Err(error)),
        Err(HookFailure::Unsupported(error)) => Err(error),
        Err(other) => unreachable!("json.loads uses no hooks: {other:?}"),
    }
}

/// Answer a read of one selected value's inputs locally, without touching game state.
pub fn read_selected_arguments(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    turn_id: &str,
) -> CodedResult<()> {
    let tools = contract_tools(state)?;
    if tools.is_empty() {
        return reject_unavailable_tool(adapter, state, input, turn_id);
    }
    let parameters = match load_arguments(&state.locals.assembly.arguments)? {
        Ok(parameters) => parameters,
        Err(error) => return reject_invalid_tool_json(state, &error),
    };
    let mut result = read_tool_arguments(&parameters, &tools)?;
    let failed = result.get("status").and_then(Json::as_str) != Some("ok");
    result.insert("state_changed".into(), json!(false));
    leave_result(state, result, failed)
}

/// Flatten a contract tool's call after checking it against the selected value's inputs. `false`
/// when the call is refused; the refusal carries the selected contract, so the model can correct it
/// in one round without a separate read.
pub fn unwrap_selected_arguments(state: &mut ProviderTurnState) -> CodedResult<bool> {
    let tool = chosen(&state.locals.catalog_tool, "tool")?;
    if !tool.input_schema.contains_key(CONTRACT_KEY) {
        return Ok(true);
    }
    let schema = model_tool_schema(tool, false)?;
    let Some(contract) = argument_contract(&schema)? else {
        return Ok(true);
    };
    let (parameters, issues) = unwrap_arguments(&state.locals.parameters, &schema, &contract)?;
    let value = parameters.get(&contract.selector).cloned().unwrap_or(Json::Null);
    state.locals.parameters = parameters;
    if issues.is_empty() {
        return Ok(true);
    }
    let selected = selected_schema(&schema, &contract, &value)?.map_or(Json::Null, Json::Object);
    let text = instruction("selected_arguments_invalid")
        .replace("{contract.selector}", &contract.selector)
        .replace("{contract.field}", &contract.field);
    let result = object(vec![
        ("status", json!("rejected")),
        ("code", json!("selected_arguments_invalid")),
        ("state_changed", json!(false)),
        ("validation", json!({"issues": issues})),
        ("selected_arguments", selected),
        ("instruction", Json::String(text)),
    ]);
    leave_result(state, result, true)?;
    Ok(false)
}

/// Refuse streamed arguments that were not one JSON object.
pub fn reject_invalid_tool_json(state: &mut ProviderTurnState, error: &JsonDecodeError) -> CodedResult<()> {
    let finish = state
        .locals
        .round_finish_reason
        .clone()
        .filter(|reason| !reason.is_empty())
        .unwrap_or_else(|| "stream_ended_without_finish_reason".to_owned());
    let characters = text::len(&state.locals.assembly.arguments);
    let result = object(vec![
        ("status", json!("rejected")),
        ("code", json!("provider_tool_arguments_invalid_json")),
        ("state_changed", json!(false)),
        ("provider_response_finish_reason", Json::String(finish)),
        ("received_argument_characters", json!(characters)),
        (
            "json_error",
            json!({"message": error.msg, "line": error.lineno, "column": error.colno, "position": error.pos}),
        ),
        ("instruction", json!(instruction("tool_arguments_invalid_json"))),
    ]);
    leave_result(state, result, true)
}

/// Refuse a call missing required arguments, recording a metadata-only diagnostic for a
/// narrative-state tool.
pub fn record_missing_tool_fields(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
    turn_id: &str,
) -> CodedResult<()> {
    let missing = state.locals.missing.clone();
    let tool = chosen(&state.locals.catalog_tool, "tool")?;
    if tool.category == "narrative_state" {
        let diagnostic = object(vec![
            ("kind", json!("mechanics_rejection")),
            ("privacy", json!("safe_metadata_only")),
            ("session_id", Json::String(input.session.session_id().to_owned())),
            ("turn_id", json!(turn_id)),
            ("action_id", Json::String(state.locals.assembly.call_id.clone())),
            ("tool_name", Json::String(tool.name.clone())),
            ("rejection_code", json!("missing_required_arguments")),
            ("validation_field_paths", json!(missing)),
            ("state_changed", json!(false)),
        ]);
        adapter.turn_owner()?.record_mechanics_diagnostic(diagnostic)?;
    }
    let result = object(vec![
        ("status", json!("rejected")),
        ("code", json!("missing_required_arguments")),
        ("missing", json!(missing)),
        ("instruction", json!(instruction("missing_required_arguments"))),
    ]);
    leave_result(state, result, true)
}

/// Refuse a revised response that is not one complete block list.
pub fn reject_invalid_revision(state: &mut ProviderTurnState) -> CodedResult<()> {
    let result = object(vec![
        ("status", json!("rejected")),
        ("code", json!("campaign_file_revised_narration_invalid")),
        ("field_paths", json!([CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT])),
        ("state_changed", json!(false)),
        ("instruction", json!(instruction("revised_narration_invalid"))),
    ]);
    leave_result(state, result, true)
}

/// Hold back a No Ruleset response that resolves or requests game mechanics. `true` when it
/// refused.
pub async fn reject_ruleless_mechanics(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
    input: &SessionProviderInput,
) -> CodedResult<bool> {
    if input.session.role() != WriterRole::Dm {
        return Ok(false);
    }
    let campaign_id = state.locals.campaign_id.clone();
    if !has_no_ruleset(&adapter.turn_owner()?.campaign_head(&campaign_id).await?.state) {
        return Ok(false);
    }
    let held_text = if !state.locals.revised_narration_supplied && state.locals.selected_raw_blocks.is_none()
    {
        state.locals.buffered_narration.clone()
    } else {
        None
    };
    let findings = mechanics_in_response(state.locals.selected_raw_blocks.as_deref(), held_text.as_deref());
    if findings.is_empty() {
        return Ok(false);
    }
    leave_result(state, ruleless_mechanics_rejection(&findings), true)?;
    Ok(true)
}

/// The Campaign File authority's refusal, with a mechanics refusal's field paths and issues. A
/// change the Ruleset itself refused is answered as a refused action is, with the rules' reason.
pub fn record_campaign_file_rejection(
    state: &mut ProviderTurnState,
    error: AuthorityRefusal<'_>,
) -> CodedResult<()> {
    let by_rules = error.code == RULESET_REFUSAL;
    state.locals.campaign_file_change_refused_by_rules = by_rules;
    if by_rules && (state.locals.closing_words_shown || state.locals.shown_refusal != ShownRefusal::None) {
        state.locals.shown_refusal = ShownRefusal::Untold;
    }
    let mut rejection = object(vec![("status", json!("rejected")), ("code", json!(error.code))]);
    if matches!(error.error_type, "MechanicsRejected" | "RulesetPreconditionRejected") {
        let empty = Default::default();
        let details = error.mechanics.unwrap_or(&empty);
        if by_rules {
            let mut refused = mechanics_rejection_feedback(error.code, error.message, details);
            refused.insert("field_paths".into(), json!(details.field_paths));
            // A closing scene the player has read can't be told again, only continued.
            let shown = state.locals.shown_refusal == ShownRefusal::Untold;
            if shown {
                refused.insert(REFUSED_AFTER_SHOWN.into(), json!(true));
            }
            let key =
                if shown { "campaign_file_refused_by_rules_shown" } else { "campaign_file_refused_by_rules" };
            refused.insert("instruction".into(), json!(instruction(key)));
            return leave_result(state, refused, true);
        }
        rejection.insert("field_paths".into(), json!(details.field_paths));
        rejection.insert(
            "validation".into(),
            json!({
                "field_paths": details.field_paths,
                "issues": details.validation_issues.iter().map(|issue| Json::Object(issue.as_payload())).collect::<Vec<_>>(),
            }),
        );
        rejection.insert("state_changed".into(), json!(details.state_changed));
    }
    if matches!(error.code, "campaign_file_update_invalid" | "campaign_file_disposition_inconsistent") {
        let held =
            state.locals.buffered_narration.is_some() || state.locals.buffered_raw_response_blocks.is_some();
        let mut text = instruction("campaign_file_rejection").to_owned();
        if held {
            text.push_str(instruction("campaign_file_rejection_held"));
        }
        rejection.insert("instruction".into(), Json::String(text));
    }
    leave_result(state, rejection, true)
}

/// Every supplied collection was already current; the call's attempt is undone and it is refused.
pub fn restore_unchanged_narration(state: &mut ProviderTurnState) -> CodedResult<()> {
    let attempted = state.locals.mutation_attempted_before_call;
    state.locals.campaign_file_mutation_attempted = attempted;
    let result = object(vec![
        ("status", json!("rejected")),
        ("code", json!("campaign_file_duplicate_collections")),
        ("state_changed", json!(false)),
        ("instruction", json!(instruction("duplicate_collections"))),
    ]);
    leave_result(state, result, true)
}

/// The settled Campaign File result: `status`, the update, the settled response and, when
/// there are blocks, the blocks.
fn settled_result(state: &ProviderTurnState, status: &str, prefix: &str) -> CodedResult<JsonMap> {
    let update = state.locals.update.clone();
    let settled = state.locals.settled_narration.clone();
    let mut result = object(vec![
        ("status", json!(status)),
        ("result", Json::Object(update)),
        ("player_facing_response", settled.clone().map_or(Json::Null, Json::String)),
    ]);
    if let Some(blocks) = &state.locals.buffered_response_blocks {
        // The Game Master reads its settled lines by their labels; the speaker identities
        // the saved lines keep for the player's story are not part of its result.
        let mut blocks: Vec<Json> = blocks.iter().cloned().map(Json::Object).collect();
        for block in blocks.iter_mut().filter_map(Json::as_object_mut) {
            block.shift_remove("speaker_id");
        }
        result.insert("response_blocks".into(), Json::Array(blocks));
    }
    let owes_answer = state.locals.closing_words_shown && ooc_answer_is_owed(state);
    if owes_answer && settled.is_none() {
        result.insert(ANSWER_OWED.into(), json!(true));
    }
    let key = if settled.is_some() {
        format!("{prefix}_settled")
    } else if owes_answer {
        format!("{prefix}_owes_answer")
    } else if state.locals.closing_words_shown {
        format!("{prefix}_shown")
    } else {
        format!("{prefix}_unsettled")
    };
    result.insert("instruction".into(), json!(instruction(&key)));
    Ok(result)
}

/// The obligations a settled disposition leaves: with a settled response it is delivered;
/// without one the narration is still owed.
fn settle_obligations(state: &mut ProviderTurnState) -> CodedResult<()> {
    match state.locals.settled_narration.clone() {
        Some(settled) => {
            state.locals.buffered_narration = Some(settled);
            state.obligations.buffered_narration_needs_disposition = false;
            state.obligations.campaign_file_narration_pending = false;
        }
        // The closing scene was already shown, so nothing more is owed.
        None if state.locals.closing_words_shown => state.obligations.campaign_file_narration_pending = false,
        None => state.obligations.campaign_file_narration_pending = true,
    }
    state.obligations.force_campaign_file_update = false;
    Ok(())
}

/// The review is settled without a database write.
pub fn record_unchanged_campaign_file(state: &mut ProviderTurnState) -> CodedResult<()> {
    let result = settled_result(state, "campaign_file_unchanged", "unchanged")?;
    leave_result(state, result, false)?;
    state.progress.campaign_file_disposition_in_exchange = true;
    settle_obligations(state)
}

/// The update is settled at its admitted revision.
pub fn record_updated_campaign_file(state: &mut ProviderTurnState) -> CodedResult<()> {
    let result = settled_result(state, "campaign_file_updated", "updated")?;
    leave_result(state, result, false)?;
    state.progress.any_commit_in_exchange = true;
    state.progress.campaign_file_commit_in_exchange = true;
    state.progress.campaign_file_disposition_in_exchange = true;
    settle_obligations(state)
}

/// Take the revised response out of the call's arguments, filter private deliberation from it, and
/// read the pending preparation boundary.
pub async fn prepare_campaign_file_revision(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
) -> CodedResult<()> {
    let parameters = &mut state.locals.parameters;
    let supplied = parameters.contains_key(CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT);
    let revised = parameters.shift_remove(CAMPAIGN_FILE_REVISED_NARRATION_ARGUMENT).unwrap_or(Json::Null);
    state.locals.revised_narration_supplied = supplied;
    state.locals.revised_narration = revised.clone();
    state.locals.revised_raw_blocks = None;
    match &revised {
        Json::String(text) => {
            state.locals.revised_narration = Json::String(adapter.filter_private_deliberation(text))
        }
        Json::Array(_) => match retained_blocks(adapter, &revised) {
            Ok(retained) => {
                state.locals.revised_raw_blocks = Some(retained);
                state.locals.revised_narration = json!("");
            }
            Err(error) if error.error_type == Some("ValueError") => {
                state.locals.revised_raw_blocks = None;
                state.locals.revised_narration = Json::Null;
            }
            Err(error) => return Err(error),
        },
        _ => {}
    }
    let selected = if supplied {
        state.locals.revised_raw_blocks.clone()
    } else {
        state.locals.buffered_raw_response_blocks.clone()
    };
    state.locals.selected_raw_blocks = selected;
    let campaign_id = state.locals.campaign_id.clone();
    let boundary = adapter.turn_owner()?.campaign_preparation_boundary(&campaign_id).await?;
    state.locals.pending_boundary = boundary;
    Ok(())
}

/// The admitted revised blocks with private deliberation filtered from their text; a block left
/// empty is dropped, and none left is a `ValueError`.
fn retained_blocks(adapter: &ProviderSessionAdapter, revised: &Json) -> CodedResult<Vec<JsonMap>> {
    let mut retained = Vec::new();
    for block in validated_raw_response_blocks(revised, false)? {
        if block.get("kind").and_then(Json::as_str) == Some("npc_dialogue") {
            retained.push(block);
            continue;
        }
        let text = match block.get("text") {
            Some(Json::String(text)) => text.clone(),
            Some(other) => text::repr_json(other),
            None => {
                return Err(CodedError::new("internal_error", "'text'").with_error_type("KeyError"));
            }
        };
        let text = adapter.filter_private_deliberation(&text);
        if !text::strip(&text).is_empty() {
            let mut kept = block;
            kept.insert("text".into(), Json::String(text));
            retained.push(kept);
        }
    }
    if retained.is_empty() {
        return Err(CodedError::rejected("Provider returned no player-facing response blocks")
            .with_error_type("ValueError"));
    }
    Ok(retained)
}

/// Whether a required OOC acknowledgement is missing, and whether the selected blocks name a
/// speaker the disposition cannot establish.
pub async fn validate_revision_speakers(
    adapter: &ProviderSessionAdapter,
    state: &mut ProviderTurnState,
) -> CodedResult<()> {
    let missing = disposition_words_check(state) == WordsCheck::AnswerMissing;
    state.locals.ooc_ack_missing = missing;
    if missing {
        state.locals.revised_narration = Json::Null;
    }
    let unsupported = match state.locals.selected_raw_blocks.clone() {
        None => false,
        Some(blocks) => {
            let campaign_id = state.locals.campaign_id.clone();
            let head = adapter.turn_owner()?.campaign_head(&campaign_id).await?;
            !unsupported_response_speaker_ids(
                &blocks,
                &head.state.participants,
                &head.continuity,
                &state.locals.parameters,
            )
            .is_empty()
        }
    };
    state.locals.unsupported_speakers = unsupported;
    Ok(())
}

/// Select the response this disposition settles, and keep it held while a malformed state payload
/// is corrected; then classify the arguments.
pub fn settle_campaign_file_narration(state: &mut ProviderTurnState) -> CodedResult<()> {
    let mut settled = state.locals.buffered_narration.clone();
    let revised_blocks = state.locals.revised_raw_blocks.clone();
    if revised_blocks.is_none() {
        if let Json::String(revised) = &state.locals.revised_narration {
            settled = Some(revised.clone());
        }
    }
    state.locals.settled_narration = settled.clone();
    if let Some(settled) = settled {
        // Omission in a later tool call means these exact bytes remain selected.
        state.locals.buffered_narration = Some(settled);
        if state.locals.revised_narration_supplied {
            state.locals.buffered_response_blocks = None;
            state.locals.buffered_raw_response_blocks = revised_blocks;
        }
        state.obligations.buffered_narration_needs_disposition = true;
    } else if revised_blocks.is_some() {
        state.locals.buffered_raw_response_blocks = revised_blocks;
        state.locals.buffered_response_blocks = None;
        state.obligations.buffered_narration_needs_disposition = true;
    }
    let parameters = &state.locals.parameters;
    let establish = campaign_file_arguments_establish_changes(parameters);
    let empty = campaign_file_empty_collection_paths(parameters);
    state.locals.parameters_establish_changes = establish;
    state.locals.empty_collection_paths = empty;
    Ok(())
}

/// Count one correction and tell the model what to correct. `attempt` is the correction's place in
/// the run of mistakes, or none when the refusals only delivered mechanic definitions.
pub fn retry_rejected_tool_call(state: &mut ProviderTurnState, attempt: Option<i64>) -> CodedResult<()> {
    let held =
        state.locals.buffered_narration.is_some() || state.locals.buffered_raw_response_blocks.is_some();
    let maximum = super::mistakes::CORRECTIONS;
    let mut content = instruction("tool_correction").to_owned();
    if let Some(note) = super::shown_words::unshown_words_note(state) {
        content.push_str(note);
    }
    if held {
        content.push_str(instruction("tool_correction_held"));
    }
    match attempt {
        Some(used) => content.push_str(
            &instruction("tool_correction_count")
                .replace("{attempt}", &used.to_string())
                .replace("{corrections}", &maximum.to_string()),
        ),
        None => content.truncate(content.trim_end().len()),
    }
    state
        .locals
        .current_application_controls
        .push(object(vec![("role", json!("system")), ("content", Json::String(content))]));
    Ok(())
}
