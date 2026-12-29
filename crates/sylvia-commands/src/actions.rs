//! Direct action and TURN commands: mechanics, rules choices, player and panel actions, action
//! sequences and the campaign's panels.

use crate::params::{params, protocol, store_error, Param};
use crate::CommandHost;
use sylvia_app::authority::actions::{ActionError, ActionExecution};
use sylvia_app::authority::direct_actions::{player_action, PlayerActionAnswer, PlayerActionRequest};
use sylvia_base::{text, CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::authority::{
    ActionCommand, MechanicsExecutionReceipt, ResolveMechanicsChoiceCommand, SetMechanicsChoiceAsideCommand,
    WriterRole,
};

/// `parameters` or `picks`: absent is empty; anything else must be an object.
pub struct ActionParameters(JsonMap);

impl Param for ActionParameters {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        match value {
            None => Ok(Self(JsonMap::new())),
            Some(Json::Object(parameters)) => Ok(Self(parameters.clone())),
            Some(_) => Err(protocol(&format!("{key} must be an object"))),
        }
    }
}

impl Param for WriterRole {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        let text = String::read(value, key)?;
        WriterRole::parse(&text).ok_or_else(|| {
            CodedError::rejected(format!("{} is not a valid WriterRole", text::repr(&text)))
                .with_error_type("ValueError")
        })
    }
}

/// `choice_sequence`: absent is 0.
pub struct ChoiceSequence(i64);

impl Param for ChoiceSequence {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        i64::read(Some(value.unwrap_or(&Json::from(0))), key).map(Self)
    }
}

/// A player control's `source` must be an object, and its `selection` absent, `null` or an
/// object; either failing is the same refusal.
pub struct ControlSource(Json);
pub struct ControlSelection(Json);

const CONTROL_SHAPES: &str = "Player control source and selection must be objects";

impl Param for ControlSource {
    fn read(value: Option<&Json>, _: &str) -> CodedResult<Self> {
        match value {
            Some(source @ Json::Object(_)) => Ok(Self(source.clone())),
            _ => Err(protocol(CONTROL_SHAPES)),
        }
    }
}

impl Param for ControlSelection {
    fn read(value: Option<&Json>, _: &str) -> CodedResult<Self> {
        match value {
            None | Some(Json::Null) => Ok(Self(Json::Null)),
            Some(selection @ Json::Object(_)) => Ok(Self(selection.clone())),
            Some(_) => Err(protocol(CONTROL_SHAPES)),
        }
    }
}

/// Absent or `null` is `None`; anything else must be an object that is owned canonical JSON.
pub struct Payload(Option<JsonMap>);

impl Param for Payload {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        match value {
            None | Some(Json::Null) => Ok(Self(None)),
            Some(value @ Json::Object(_)) => sylvia_domain::authority::owned_payload(value)
                .map(|payload| Self(Some(payload)))
                .map_err(|_| protocol(&format!("{key} must be canonical JSON"))),
            Some(_) => Err(protocol(&format!("{key} must be an object"))),
        }
    }
}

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

params! {
    pub struct ExecuteAction {
        parameters: ActionParameters, campaign_id: String, action_id: String, idempotency_key: String,
        writer: WriterRole, expected_revision: i64, turn_id: String, package_id: String, tool_name: String,
        session_id: Option<String>,
    }
}

/// One mechanic, executed under the owner's own identity.
pub async fn handle_execute_action(ctx: &CommandHost, p: ExecuteAction) -> CodedResult<Json> {
    let command = ActionCommand {
        campaign_id: p.campaign_id,
        action_id: p.action_id,
        idempotency_key: p.idempotency_key,
        owner_id: ctx.owner_id.clone(),
        writer: p.writer,
        expected_revision: p.expected_revision,
        turn_id: p.turn_id,
        package_id: p.package_id,
        tool_name: p.tool_name,
        parameters: p.parameters.0,
        initiating_session_id: p.session_id,
    };
    let execution = sylvia_app::authority::actions::execute_action(&ctx.store, &ctx.owner_id, &command)
        .await
        .map_err(action_error)?;
    execution_value(execution)
}

params! {
    pub struct ResolveMechanicsChoice {
        campaign_id: String, action_id: String, resolution_id: String, expected_revision: i64,
        choice_id: String, option_id: String, choice_sequence: ChoiceSequence, session_id: Option<String>,
    }
}

/// One durable rules choice.
pub async fn handle_resolve_mechanics_choice(
    ctx: &CommandHost,
    p: ResolveMechanicsChoice,
) -> CodedResult<Json> {
    let command = ResolveMechanicsChoiceCommand {
        campaign_id: p.campaign_id,
        action_id: p.action_id,
        resolution_id: p.resolution_id,
        owner_id: ctx.owner_id.clone(),
        expected_revision: p.expected_revision,
        choice_id: p.choice_id,
        option_id: p.option_id,
        session_id: p.session_id,
        choice_sequence: p.choice_sequence.0,
    };
    let execution =
        sylvia_app::authority::actions::resolve_mechanics_choice(&ctx.store, &ctx.owner_id, &command)
            .await
            .map_err(action_error)?;
    execution_value(execution)
}

params! {
    pub struct SetMechanicsChoiceAside {
        campaign_id: String, action_id: String, request_id: String, choice_id: String,
        choice_sequence: ChoiceSequence, session_id: Option<String>,
    }
}

/// The player sets an open question aside instead of answering it.
pub async fn handle_set_mechanics_choice_aside(
    ctx: &CommandHost,
    p: SetMechanicsChoiceAside,
) -> CodedResult<Json> {
    let command = SetMechanicsChoiceAsideCommand {
        campaign_id: p.campaign_id,
        action_id: p.action_id,
        request_id: p.request_id,
        owner_id: ctx.owner_id.clone(),
        choice_id: p.choice_id,
        choice_sequence: p.choice_sequence.0,
        session_id: p.session_id,
    };
    let execution = sylvia_app::authority::actions::set_aside::set_mechanics_choice_aside(
        &ctx.store,
        &ctx.owner_id,
        &command,
    )
    .await
    .map_err(action_error)?;
    execution_value(execution)
}

fn status(value: &str) -> Json {
    let mut reply = JsonMap::new();
    reply.insert("status".into(), value.into());
    Json::Object(reply)
}

params! { pub struct Turn { campaign_id: String, turn_id: String } }

pub async fn handle_open_turn(ctx: &CommandHost, p: Turn) -> CodedResult<Json> {
    sylvia_app::authority::turns::open_turn(&ctx.store, &p.campaign_id, &p.turn_id)
        .await
        .map_err(store_error)?;
    Ok(status("open"))
}

pub async fn handle_complete_turn(ctx: &CommandHost, p: Turn) -> CodedResult<Json> {
    sylvia_app::authority::turns::complete_turn(&ctx.store, &p.campaign_id, &p.turn_id)
        .await
        .map_err(store_error)?;
    Ok(status("completed"))
}

params! { pub struct RetryableInterruption { campaign_id: String, failed_attempt_id: String } }

/// The interruption a Retry would resume, or `null`.
pub async fn handle_retryable_interruption(ctx: &CommandHost, p: RetryableInterruption) -> CodedResult<Json> {
    let interruption = sylvia_app::authority::narration_attempts::retryable_interruption(
        &ctx.store,
        &p.campaign_id,
        &p.failed_attempt_id,
    )
    .await
    .map_err(action_error)?;
    Ok(interruption.as_ref().map_or(Json::Null, crate::owner_json::interruption_value))
}

params! {
    pub struct PlayerAction {
        source: ControlSource, selection: ControlSelection, campaign_id: String, session_id: String,
        operation_id: String, expected_revision: i64, confirmation: Option<String>,
    }
}

/// A player's direct action from a saved result card's control, or its preview.
pub async fn handle_execute_player_action(
    ctx: &CommandHost,
    p: PlayerAction,
    preview_only: bool,
) -> CodedResult<Json> {
    let request = PlayerActionRequest {
        campaign_id: p.campaign_id,
        source: p.source.0,
        operation_id: p.operation_id,
        expected_revision: p.expected_revision,
        selection: p.selection.0,
        session_id: Some(p.session_id),
        confirmation: p.confirmation,
        preview_only,
    };
    answer_value(player_action(&ctx.store, &ctx.owner_id, &request).await.map_err(action_error)?)
}

params! { pub struct CampaignPanels { campaign_id: String, after_revision: Option<i64> } }

/// The campaign's package panels, as the player is shown them (during a live GM response, as of
/// the point the response has reached). A malformed `after_revision` is refused here, before the
/// owner's own revision check.
pub async fn handle_campaign_panels(ctx: &CommandHost, p: CampaignPanels) -> CodedResult<Json> {
    let after_revision = p.after_revision.map(Json::from);
    sylvia_app::authority::campaign_panels::presented_campaign_panels(
        &ctx.store,
        &p.campaign_id,
        after_revision.as_ref(),
    )
    .await
    .map_err(action_error)
}

params! { pub struct ActionSequence { session_id: String, sequence_id: Option<String> } }

/// The session's saved action queue, read as the player, or `null`.
pub async fn handle_action_sequence(ctx: &CommandHost, p: ActionSequence) -> CodedResult<Json> {
    use sylvia_app::action_sequences::action_sequence;
    use sylvia_app::authority::sequence_owner::AuthoritySequences;
    let owner = AuthoritySequences::new(&ctx.store, &ctx.owner_id);
    let queue =
        action_sequence(&owner, &p.session_id, p.sequence_id.as_deref()).await.map_err(action_error)?;
    crate::owner_json::json_value(&queue.map_or(Json::Null, Json::Object))
}

params! {
    pub struct ComposeActionSequence {
        campaign_id: String, session_id: String, sequence_id: String, expected_version: i64,
        expected_revision: i64, steps: Json,
    }
}

/// The player composes a queue; never as the GM's agent.
pub async fn handle_compose_action_sequence(
    ctx: &CommandHost,
    p: ComposeActionSequence,
) -> CodedResult<Json> {
    use sylvia_app::action_sequences::{compose_action_sequence, ComposeRequest};
    use sylvia_app::authority::sequence_owner::AuthoritySequences;
    let owner = AuthoritySequences::new(&ctx.store, &ctx.owner_id);
    let request = ComposeRequest {
        campaign_id: p.campaign_id,
        session_id: p.session_id,
        sequence_id: p.sequence_id,
        expected_revision: Json::from(p.expected_revision),
        steps: p.steps,
        expected_version: Json::from(p.expected_version),
    };
    let result = compose_action_sequence(&owner, &request, false).await.map_err(action_error)?;
    crate::owner_json::json_value(&Json::Object(result))
}

params! {
    pub struct ExecuteActionSequence {
        campaign_id: String, session_id: String, sequence_id: String, expected_version: i64,
        confirmation: Option<String>,
    }
}

/// The player executes a queue; never as the GM's agent.
pub async fn handle_execute_action_sequence(
    ctx: &CommandHost,
    p: ExecuteActionSequence,
) -> CodedResult<Json> {
    use sylvia_app::action_sequences::{execute_action_sequence, ExecuteRequest};
    use sylvia_app::authority::sequence_owner::AuthoritySequences;
    let owner = AuthoritySequences::new(&ctx.store, &ctx.owner_id);
    let request = ExecuteRequest {
        campaign_id: p.campaign_id,
        session_id: p.session_id,
        sequence_id: p.sequence_id,
        expected_version: Json::from(p.expected_version),
        confirmation: p.confirmation,
    };
    let result = execute_action_sequence(&owner, &request, false).await.map_err(action_error)?;
    crate::owner_json::json_value(&Json::Object(result))
}

params! {
    pub struct PanelAction {
        campaign_id: String, surface_id: String, panel_action_id: String, operation_id: String,
        expected_revision: i64, selection: Payload, session_id: Option<String>,
    }
}

params! { pub struct Confirmation { confirmation: Option<String> } }

/// The matching panel action's receipt, or `null`.
pub async fn handle_panel_action_receipt(ctx: &CommandHost, p: PanelAction) -> CodedResult<Json> {
    use sylvia_app::authority::direct_actions::{panel_action_receipt, PanelActionReceipt};
    let request = PanelActionReceipt {
        campaign_id: p.campaign_id,
        surface_id: p.surface_id,
        panel_action_id: p.panel_action_id,
        operation_id: p.operation_id,
        expected_revision: p.expected_revision,
        selection: p.selection.0.map_or(Json::Null, Json::Object),
        session_id: p.session_id,
    };
    match panel_action_receipt(&ctx.store, &request).await.map_err(action_error)? {
        None => Ok(Json::Null),
        Some(answer) => answer_value(answer),
    }
}

pub enum PanelMode {
    Preview,
    Execute(Confirmation),
}

/// A panel action is a player action whose source is the panel.
pub async fn handle_panel_action(ctx: &CommandHost, p: PanelAction, mode: PanelMode) -> CodedResult<Json> {
    let mut source = JsonMap::new();
    source.insert("kind".into(), "panel".into());
    source.insert("surface_id".into(), p.surface_id.into());
    source.insert("action_id".into(), p.panel_action_id.into());
    let (preview_only, confirmation) = match mode {
        PanelMode::Preview => (true, None),
        PanelMode::Execute(confirmation) => (false, confirmation.confirmation),
    };
    let request = PlayerActionRequest {
        campaign_id: p.campaign_id,
        source: Json::Object(source),
        operation_id: p.operation_id,
        expected_revision: p.expected_revision,
        selection: p.selection.0.map_or(Json::Null, Json::Object),
        session_id: p.session_id,
        confirmation,
        preview_only,
    };
    answer_value(player_action(&ctx.store, &ctx.owner_id, &request).await.map_err(action_error)?)
}

fn answer_value(answer: PlayerActionAnswer) -> CodedResult<Json> {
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

/// The steps queued ahead of what is asked about; none when absent. The app checks their shape.
pub struct QueuedSteps(pub Json);

impl Param for QueuedSteps {
    fn read(value: Option<&Json>, _: &str) -> CodedResult<Self> {
        Ok(Self(value.cloned().unwrap_or_else(|| Json::Array(Vec::new()))))
    }
}

params! {
    pub struct CharacterOffer {
        campaign_id: String, character: String, picks: ActionParameters, recommended: bool,
        between_levels: bool,
    }
}

/// A level-up card with the answers so far or, when `recommended`, every level waiting for the
/// character with the choices the Ruleset recommends, where `picks` holds the player's own answers by
/// level. `between_levels` asks for the card of the choices open outside a level. A read, which
/// changes nothing.
pub async fn handle_character_offer(ctx: &CommandHost, p: CharacterOffer) -> CodedResult<Json> {
    use sylvia_app::authority::advancement::{character_offer, recommended_levels};
    use sylvia_app::character_building::Stage;
    let stage = if p.between_levels { Stage::BetweenLevels } else { Stage::Advancement };
    let picks = Json::Object(p.picks.0);
    let offer = if p.recommended {
        recommended_levels(&ctx.store, &p.campaign_id, &p.character, picks).await
    } else {
        character_offer(&ctx.store, &p.campaign_id, &p.character, stage, picks).await
    };
    crate::owner_json::json_value(&Json::Object(offer.map_err(action_error)?))
}

params! {
    pub struct PlayerOptions { campaign_id: String, queued: QueuedSteps }
}

/// Every control the panels offer the player at the campaign's current revision, decided.
pub async fn handle_player_options(ctx: &CommandHost, p: PlayerOptions) -> CodedResult<Json> {
    use sylvia_app::authority::options::player_options;
    let options =
        player_options(&ctx.store, &ctx.bundled, &p.campaign_id, &p.queued.0).await.map_err(action_error)?;
    crate::owner_json::json_value(&serde_json::json!(options))
}

params! {
    pub struct PlayerActionAvailability {
        campaign_id: String,
        expected_revision: i64,
        requests: Json,
        queued: QueuedSteps,
    }
}

pub async fn handle_player_action_availability(
    ctx: &CommandHost,
    p: PlayerActionAvailability,
) -> CodedResult<Json> {
    use sylvia_app::authority::direct_actions::player_action_availability;
    let answer =
        player_action_availability(&ctx.store, &p.campaign_id, p.expected_revision, &p.requests, &p.queued.0)
            .await
            .map_err(action_error)?;
    crate::owner_json::json_value(&Json::Object(answer))
}
