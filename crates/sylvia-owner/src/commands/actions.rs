//! `interfaces/commands/actions.py`: the owner's direct action and TURN commands. A command's
//! arguments are read in Python's order, then the application owner runs it
//! (`LocalOwnerSupervisor` only forwards to it).

use crate::commands::params::{required, required_nonnegative_int, store_error};
use crate::dispatch_types::DispatchContext;
use sylvia_app::authority::actions::{ActionError, ActionExecution};
use sylvia_base::{text, CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::authority::{
    ActionCommand, MechanicsExecutionReceipt, ResolveMechanicsChoiceCommand, WriterRole,
};

/// `OwnerProtocolError(message)`.
fn protocol(message: &str) -> CodedError {
    CodedError::rejected(message).with_error_type("OwnerProtocolError")
}

/// `None if params.get(key) is None else _required_text(params, key)`.
fn optional_required(params: &JsonMap, key: &str) -> CodedResult<Option<String>> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(_) => required(params, key).map(Some),
    }
}

/// `WriterRole(text)`: Python's `ValueError` for an unknown role.
fn writer_role(text: &str) -> CodedResult<WriterRole> {
    WriterRole::parse(text).ok_or_else(|| {
        CodedError::rejected(format!("{} is not a valid WriterRole", text::repr(text)))
            .with_error_type("ValueError")
    })
}

/// `_json_value(MechanicsExecutionReceipt)`.
fn execution_value(execution: ActionExecution) -> CodedResult<Json> {
    let receipt = match execution {
        ActionExecution::Receipt(receipt) => MechanicsExecutionReceipt::Action(receipt),
        ActionExecution::AwaitingChoice(receipt) => MechanicsExecutionReceipt::AwaitingChoice(receipt),
    };
    crate::owner_json::receipt_value(&receipt)
}

fn action_error(error: ActionError) -> CodedError {
    error.into_coded()
}

/// `handle_execute_action`: one Action-Execute command (`ActionCommand`, with the owner's own
/// identity) through the application owner.
pub async fn handle_execute_action(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let parameters = match params.get("parameters") {
        None => JsonMap::new(),
        Some(Json::Object(parameters)) => parameters.clone(),
        Some(_) => return Err(protocol("parameters must be an object")),
    };
    let campaign_id = required(params, "campaign_id")?;
    let action_id = required(params, "action_id")?;
    let idempotency_key = required(params, "idempotency_key")?;
    let writer = writer_role(&required(params, "writer")?)?;
    let expected_revision = required_nonnegative_int(params, "expected_revision")?;
    let turn_id = required(params, "turn_id")?;
    let package_id = required(params, "package_id")?;
    let tool_name = required(params, "tool_name")?;
    let initiating_session_id = optional_required(params, "session_id")?;
    let command = ActionCommand {
        campaign_id,
        action_id,
        idempotency_key,
        owner_id: ctx.owner_id.clone(),
        writer,
        expected_revision,
        turn_id,
        package_id,
        tool_name,
        parameters,
        initiating_session_id,
    };
    let execution = sylvia_app::authority::actions::execute_action(&ctx.store, &ctx.owner_id, &command)
        .await
        .map_err(action_error)?;
    execution_value(execution)
}

/// `handle_resolve_mechanics_choice`: one durable rules choice. `choice_sequence` defaults to 0.
pub async fn handle_resolve_mechanics_choice(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let campaign_id = required(params, "campaign_id")?;
    let action_id = required(params, "action_id")?;
    let resolution_id = required(params, "resolution_id")?;
    let expected_revision = required_nonnegative_int(params, "expected_revision")?;
    let choice_id = required(params, "choice_id")?;
    let option_id = required(params, "option_id")?;
    // `_required_nonnegative_int({"choice_sequence": params.get("choice_sequence", 0)}, ...)`.
    let mut sequence = JsonMap::new();
    sequence
        .insert("choice_sequence".into(), params.get("choice_sequence").cloned().unwrap_or_else(|| 0.into()));
    let choice_sequence = required_nonnegative_int(&sequence, "choice_sequence")?;
    let session_id = optional_required(params, "session_id")?;
    let command = ResolveMechanicsChoiceCommand {
        campaign_id,
        action_id,
        resolution_id,
        owner_id: ctx.owner_id.clone(),
        expected_revision,
        choice_id,
        option_id,
        session_id,
        choice_sequence,
    };
    let execution =
        sylvia_app::authority::actions::resolve_mechanics_choice(&ctx.store, &ctx.owner_id, &command)
            .await
            .map_err(action_error)?;
    execution_value(execution)
}

fn status(value: &str) -> Json {
    let mut reply = JsonMap::new();
    reply.insert("status".into(), value.into());
    Json::Object(reply)
}

/// `handle_open_turn`: `{"status": "open"}` once the TURN is open.
pub async fn handle_open_turn(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let campaign_id = required(params, "campaign_id")?;
    let turn_id = required(params, "turn_id")?;
    sylvia_app::authority::turns::open_turn(&ctx.store, &campaign_id, &turn_id).await.map_err(store_error)?;
    Ok(status("open"))
}

/// `handle_complete_turn`: `{"status": "completed"}` once the TURN is complete.
pub async fn handle_complete_turn(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let campaign_id = required(params, "campaign_id")?;
    let turn_id = required(params, "turn_id")?;
    sylvia_app::authority::turns::complete_turn(&ctx.store, &campaign_id, &turn_id)
        .await
        .map_err(store_error)?;
    Ok(status("completed"))
}

/// `handle_retryable_interruption` (`commands/campaigns.py`): one durable retry basis, or `null`.
pub async fn handle_retryable_interruption(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let campaign_id = required(params, "campaign_id")?;
    let failed_attempt_id = required(params, "failed_attempt_id")?;
    let interruption = sylvia_app::authority::narration_attempts::retryable_interruption(
        &ctx.store,
        &campaign_id,
        &failed_attempt_id,
    )
    .await
    .map_err(action_error)?;
    Ok(interruption.as_ref().map_or(Json::Null, crate::owner_json::interruption_value))
}

/// `handle_execute_player_action`, for `execute_player_action` and `preview_player_action`: a
/// player's direct action from a saved result card's control, through lane 3's
/// `direct_actions::player_action` (`preview_only` for the preview).
pub async fn handle_execute_player_action(
    ctx: &DispatchContext,
    method: crate::method::Method,
    params: &JsonMap,
) -> CodedResult<Json> {
    use sylvia_app::authority::direct_actions::{player_action, PlayerActionAnswer, PlayerActionRequest};
    let source = params.get("source").cloned().unwrap_or(Json::Null);
    let selection = params.get("selection").cloned().unwrap_or(Json::Null);
    if !source.is_object() || !(selection.is_null() || selection.is_object()) {
        return Err(protocol("Player control source and selection must be objects"));
    }
    let campaign_id = required(params, "campaign_id")?;
    let session_id = required(params, "session_id")?;
    let operation_id = required(params, "operation_id")?;
    let expected_revision = required_nonnegative_int(params, "expected_revision")?;
    let confirmation = crate::commands::params::optional_text(params, "confirmation")?;
    let request = PlayerActionRequest {
        campaign_id,
        source,
        operation_id,
        expected_revision,
        selection,
        session_id: Some(session_id),
        confirmation,
        preview_only: method == crate::method::Method::PreviewPlayerAction,
    };
    match player_action(&ctx.store, &ctx.owner_id, &request).await.map_err(action_error)? {
        PlayerActionAnswer::Receipt(receipt) => {
            crate::owner_json::receipt_value(&MechanicsExecutionReceipt::Action(receipt))
        }
        PlayerActionAnswer::AwaitingChoice(receipt) => {
            crate::owner_json::receipt_value(&MechanicsExecutionReceipt::AwaitingChoice(receipt))
        }
        PlayerActionAnswer::Preview(preview) => crate::owner_json::json_value(&Json::Object(preview)),
    }
}

/// `handle_campaign_panels`: the campaign's package panels (`AuthorityOwner.campaign_panels`).
/// `after_revision` is read as `_optional_nonnegative_int` first, so a value that is not a
/// nonnegative integer is refused here, before the owner's own revision check.
pub async fn handle_campaign_panels(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let campaign_id = required(params, "campaign_id")?;
    let after_revision =
        crate::commands::params::optional_nonnegative_int(params, "after_revision")?.map(Json::from);
    sylvia_app::authority::campaign_panels::campaign_panels(&ctx.store, &campaign_id, after_revision.as_ref())
        .await
        .map(Json::Object)
        .map_err(action_error)
}

/// `_optional_payload(params, key)`: absent or `null` is `None`; anything else must be an object
/// that is owned canonical JSON.
fn optional_payload(params: &JsonMap, key: &str) -> CodedResult<Option<JsonMap>> {
    match params.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(value @ Json::Object(_)) => sylvia_domain::authority::owned_payload(value)
            .map(Some)
            .map_err(|_| protocol(&format!("{key} must be canonical JSON"))),
        Some(_) => Err(protocol(&format!("{key} must be an object"))),
    }
}

/// `handle_action_sequence`: one session's saved action queue (`AuthorityOwner.action_sequence`),
/// or `null`. The player's own read, through lane 3's `AuthoritySequences`.
pub async fn handle_action_sequence(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    use sylvia_app::action_sequences::action_sequence;
    use sylvia_app::authority::sequence_owner::AuthoritySequences;
    let session_id = required(params, "session_id")?;
    let sequence_id = crate::commands::params::optional_text(params, "sequence_id")?;
    let owner = AuthoritySequences::new(&ctx.store, &ctx.owner_id);
    let queue = action_sequence(&owner, &session_id, sequence_id.as_deref()).await.map_err(action_error)?;
    crate::owner_json::json_value(&queue.map_or(Json::Null, Json::Object))
}

/// `handle_compose_action_sequence`, for `compose_action_sequence` and `execute_action_sequence`:
/// the shared arguments in Python's order, then the player's compose (`expected_revision`,
/// `steps`) or execute (`confirmation`), never as the GM's agent.
pub async fn handle_compose_action_sequence(
    ctx: &DispatchContext,
    method: crate::method::Method,
    params: &JsonMap,
) -> CodedResult<Json> {
    use sylvia_app::action_sequences::{
        compose_action_sequence, execute_action_sequence, ComposeRequest, ExecuteRequest,
    };
    use sylvia_app::authority::sequence_owner::AuthoritySequences;
    let campaign_id = required(params, "campaign_id")?;
    let session_id = required(params, "session_id")?;
    let sequence_id = required(params, "sequence_id")?;
    let expected_version = required_nonnegative_int(params, "expected_version")?;
    let owner = AuthoritySequences::new(&ctx.store, &ctx.owner_id);
    let result = if method == crate::method::Method::ComposeActionSequence {
        let expected_revision = required_nonnegative_int(params, "expected_revision")?;
        let request = ComposeRequest {
            campaign_id,
            session_id,
            sequence_id,
            expected_revision: Json::from(expected_revision),
            steps: params.get("steps").cloned().unwrap_or(Json::Null),
            expected_version: Json::from(expected_version),
        };
        compose_action_sequence(&owner, &request, false).await
    } else {
        let confirmation = crate::commands::params::optional_text(params, "confirmation")?;
        let request = ExecuteRequest {
            campaign_id,
            session_id,
            sequence_id,
            expected_version: Json::from(expected_version),
            confirmation,
        };
        execute_action_sequence(&owner, &request, false).await
    }
    .map_err(action_error)?;
    crate::owner_json::json_value(&Json::Object(result))
}

/// `handle_execute_panel_action`, for `execute_panel_action`, `preview_panel_action` and
/// `panel_action_receipt`: the arguments in Python's order, then `AuthorityOwner.panel_action_receipt`
/// (lane 3's `direct_actions::panel_action_receipt`: the matching receipt or `null`), or
/// `execute_panel_action` / `preview_panel_action`, which are `player_action` with a panel source
/// (lane 3's `direct_actions::player_action`). Only execute reads `confirmation`.
pub async fn handle_execute_panel_action(
    ctx: &DispatchContext,
    method: crate::method::Method,
    params: &JsonMap,
) -> CodedResult<Json> {
    use sylvia_app::authority::direct_actions::{player_action, PlayerActionRequest};
    let campaign_id = required(params, "campaign_id")?;
    let surface_id = required(params, "surface_id")?;
    let panel_action_id = required(params, "panel_action_id")?;
    let operation_id = required(params, "operation_id")?;
    let expected_revision = required_nonnegative_int(params, "expected_revision")?;
    let selection = optional_payload(params, "selection")?;
    let session_id = crate::commands::params::optional_text(params, "session_id")?;
    if method == crate::method::Method::PanelActionReceipt {
        use sylvia_app::authority::direct_actions::{panel_action_receipt, PanelActionReceipt};
        let request = PanelActionReceipt {
            campaign_id,
            surface_id,
            panel_action_id,
            operation_id,
            expected_revision,
            selection: selection.map_or(Json::Null, Json::Object),
            session_id,
        };
        return match panel_action_receipt(&ctx.store, &request).await.map_err(action_error)? {
            None => Ok(Json::Null),
            Some(answer) => answer_value(answer),
        };
    }
    let preview_only = method == crate::method::Method::PreviewPanelAction;
    let confirmation =
        if preview_only { None } else { crate::commands::params::optional_text(params, "confirmation")? };
    let mut source = JsonMap::new();
    source.insert("kind".into(), "panel".into());
    source.insert("surface_id".into(), surface_id.into());
    source.insert("action_id".into(), panel_action_id.into());
    let request = PlayerActionRequest {
        campaign_id,
        source: Json::Object(source),
        operation_id,
        expected_revision,
        selection: selection.map_or(Json::Null, Json::Object),
        session_id,
        confirmation,
        preview_only,
    };
    answer_value(player_action(&ctx.store, &ctx.owner_id, &request).await.map_err(action_error)?)
}

/// A panel action's answer as Python's handler returns it: the committed or awaiting receipt, or
/// the preview.
fn answer_value(answer: sylvia_app::authority::direct_actions::PlayerActionAnswer) -> CodedResult<Json> {
    use sylvia_app::authority::direct_actions::PlayerActionAnswer;
    match answer {
        PlayerActionAnswer::Receipt(receipt) => {
            crate::owner_json::receipt_value(&MechanicsExecutionReceipt::Action(receipt))
        }
        PlayerActionAnswer::AwaitingChoice(receipt) => {
            crate::owner_json::receipt_value(&MechanicsExecutionReceipt::AwaitingChoice(receipt))
        }
        PlayerActionAnswer::Preview(preview) => crate::owner_json::json_value(&Json::Object(preview)),
    }
}

/// `handle_player_action_availability`: `campaign_id`, `expected_revision`, then the raw
/// `requests`, on lane 3's `direct_actions::player_action_availability`.
pub async fn handle_player_action_availability(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    use sylvia_app::authority::direct_actions::player_action_availability;
    let campaign_id = required(params, "campaign_id")?;
    let expected_revision = required_nonnegative_int(params, "expected_revision")?;
    let requests = params.get("requests").cloned().unwrap_or(Json::Null);
    let answer = player_action_availability(&ctx.store, &campaign_id, expected_revision, &requests)
        .await
        .map_err(action_error)?;
    crate::owner_json::json_value(&Json::Object(answer))
}
