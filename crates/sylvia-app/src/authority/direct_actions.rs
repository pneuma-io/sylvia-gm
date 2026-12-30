//! A player's direct action from a declared control, and the two reads over the same controls:
//! [`panel_action_receipt`] and [`player_action_availability`].
//!
//! The action runs under the direct-action work (refused while GM work runs), is identified by
//! its control (`player_control_origin`), previews or confirms the same visible intent, and
//! executes as a GM action does, with its origin. A control is a saved result card's button, the
//! level-up card ([`super::advancement`]) or a
//! panel's action: an inventory, piece table, party or unit list, tactical grid, coordinate map or
//! network graph surface. A panel's preview carries its segment preview, and a confirmation is
//! checked again against the player-known map.

use super::actions::{execute_action_in_work, ActionError, ActionExecution, ExecuteOptions};
use super::failure::Failure;
use super::level_trial::{action_for, action_parameters};
use super::picks;
use super::queued_steps::{self, Queued, NOT_NOW};
use crate::character_building::Stage;
use crate::common::{rejected, rejected_with};
use crate::package_mechanic::{PlayerActionChecker, Seen};
use crate::player_actions::{Confirmation, ResponsePolicy};
use serde_json::json;
use std::collections::BTreeSet;
use sylvia_base::hash::sha256_hex;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{
    owned_payload, validate_authority_identity, ActionCommand, ActionReceipt, CampaignContinuityView,
    CampaignSnapshot, CampaignState, WriterRole,
};
use sylvia_domain::json_read::same_value;
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::package_library::Renderer;
use sylvia_domain::player_actions::{control_kind, ControlKind, PLAYER_ACTION_ORIGIN};
use sylvia_domain::DomainError;
use sylvia_engine::exec::spending::{Cost, TurnCount};
use sylvia_engine::ruleset::character_building::ACTION_PARAMETERS;
use sylvia_engine::spatial::player_known;
use sylvia_store::mechanics_choices::awaiting_receipt;
use sylvia_store::{AuthorityStore, StoreError, StoreHandle, StoreResult};

/// A player action's arguments and answer, and a resolved control, are shared with
/// `action_sequences`, whose owner calls use them too.
pub use crate::action_sequences::{PlayerActionAnswer, PlayerActionRequest, ResolvedControl};

/// What the control resolvers read of a campaign: its state and, for a saved result card's button,
/// the action whose card it is. The rest of the history is left empty.
pub(super) fn control_snapshot(
    store: &AuthorityStore,
    state: CampaignState,
    source: &Json,
) -> StoreResult<CampaignSnapshot> {
    let card = match control_kind(source) {
        Some(ControlKind::Panel | ControlKind::LevelUp) => None,
        _ => source.get("action_id").and_then(Json::as_str),
    };
    let card = card.map(|action_id| store.campaign_action(&state.campaign_id, action_id)).transpose()?;
    Ok(CampaignSnapshot {
        state,
        actions: card.flatten().into_iter().collect(),
        events: Vec::new(),
        mutations: Vec::new(),
        consequences: Vec::new(),
        turns: Vec::new(),
        continuity: CampaignContinuityView::default(),
    })
}

/// The origin a player action was saved with.
pub(super) fn saved_origin(
    store: &AuthorityStore,
    campaign_id: &str,
    action_id: &str,
) -> StoreResult<Option<JsonMap>> {
    let markers = store.player_action_markers(campaign_id, &[action_id], PLAYER_ACTION_ORIGIN)?;
    Ok(markers.first().and_then(|marker| marker.get("origin")).and_then(Json::as_object).cloned())
}

/// The direct-action work, then the action.
pub async fn player_action(
    store: &StoreHandle,
    owner_id: &str,
    request: &PlayerActionRequest,
) -> Result<PlayerActionAnswer, ActionError> {
    let _operation = store.operation()?;
    let owned = request.campaign_id.clone();
    let _work = store
        .lanes()
        .work
        .begin_direct_action(&request.campaign_id, || {
            let campaign_id = owned.clone();
            async move { store.call(move |store| store.campaign_lifecycle(&campaign_id)).await }
        })
        .await?;
    player_action_in_owned_work(store, owner_id, request).await
}

/// Preview or execute a declared player control through the shared action transaction.
pub(crate) async fn player_action_in_owned_work(
    store: &StoreHandle,
    owner_id: &str,
    request: &PlayerActionRequest,
) -> Result<PlayerActionAnswer, ActionError> {
    validate_authority_identity(&request.campaign_id, "Campaign identity", false)?;
    validate_authority_identity(&request.operation_id, "Panel action operation identity", false)?;
    let origin = sylvia_domain::player_actions::player_control_origin(
        &request.source,
        request.expected_revision,
        &request.selection,
        request.session_id.as_deref(),
    )?;
    let owned = request.clone();
    let origin_for_store = origin.clone();
    let prepared = store
        .call(move |store| Ok(prepare(store, &owned, &origin_for_store)))
        .await?
        .map_err(ActionError::from)?;
    let (control, token, confirmation, response, turn_id, writer) = match prepared {
        Prepared::Answer(answer) => {
            if let PlayerActionAnswer::Receipt(receipt) = &answer {
                append_references(store, request.session_id.as_deref(), receipt).await?;
            }
            return Ok(answer);
        }
        Prepared::Control { control, token, confirmation, response, turn_id, writer } => {
            (control, token, confirmation, response, turn_id, writer)
        }
    };
    if confirmation == Confirmation::Required && request.confirmation.as_deref() != Some(token.as_str()) {
        return Err(rejected_with(
            "Preview and confirm the current action first",
            "action_confirmation_required",
        ));
    }
    let mut origin = origin;
    origin.insert("policy".into(), control_policy(confirmation, response));
    let command = ActionCommand {
        campaign_id: request.campaign_id.clone(),
        action_id: request.operation_id.clone(),
        idempotency_key: request.operation_id.clone(),
        owner_id: owner_id.to_owned(),
        writer,
        expected_revision: request.expected_revision,
        turn_id,
        package_id: control.tool.package_id.clone(),
        tool_name: control.tool.name.clone(),
        parameters: owned_payload(&Json::Object(control.parameters.clone()))?,
        initiating_session_id: request.session_id.clone(),
    };
    let options = ExecuteOptions { player_action_origin: Some(origin), ..ExecuteOptions::default() };
    match execute_action_in_work(store, owner_id, &command, &options).await? {
        ActionExecution::Receipt(receipt) => {
            append_references(store, request.session_id.as_deref(), &receipt).await?;
            Ok(PlayerActionAnswer::Receipt(receipt))
        }
        ActionExecution::AwaitingChoice(receipt) => Ok(PlayerActionAnswer::AwaitingChoice(receipt)),
    }
}

/// The saved and confirmed policy values.
fn control_policy(confirmation: Confirmation, response: ResponsePolicy) -> Json {
    json!({"confirmation": confirmation.as_str(), "response": response.as_str()})
}

/// What the store-thread half decided.
enum Prepared {
    /// A replay, an awaiting choice, or the preview.
    Answer(PlayerActionAnswer),
    /// The control to execute, its confirmation token, its policy values, the open TURN and the
    /// campaign's writer.
    Control {
        control: Box<ResolvedControl>,
        token: String,
        confirmation: Confirmation,
        response: ResponsePolicy,
        turn_id: String,
        writer: WriterRole,
    },
}

impl From<Failure> for ActionError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Domain(error) => error.into(),
            Failure::Store(error) => error.into(),
        }
    }
}

/// The reads and checks before the execution, on the store thread.
#[expect(clippy::too_many_lines, reason = "one sequence of steps, not yet split into smaller functions")]
fn prepare(
    store: &AuthorityStore,
    request: &PlayerActionRequest,
    origin: &JsonMap,
) -> Result<Prepared, Failure> {
    let campaign_id = request.campaign_id.as_str();
    let state = store.campaign_now(campaign_id)?.state;
    if state.writer != WriterRole::Dm {
        return Err(rejected("Player actions require GM campaign authority"));
    }
    if let Some(session_id) = &request.session_id {
        let session = super::content_reads::active_dm_session(store, session_id)?;
        if session.campaign_id() != Some(campaign_id) {
            return Err(rejected("Player action belongs to another campaign"));
        }
    }
    if let Some(existing) = store.action_hit(campaign_id, &request.operation_id)? {
        let stored = saved_origin(store, campaign_id, &request.operation_id)?;
        if !crate::player_actions::player_action_request_matches(stored.as_ref(), origin) {
            return Err(DomainError::authority(
                "IdempotencyConflict",
                "Player action identity payload does not match",
            )
            .into());
        }
        if request.preview_only {
            return Err(rejected("This player action has already resolved"));
        }
        return Ok(Prepared::Answer(PlayerActionAnswer::Receipt(existing.receipt)));
    }
    let pending = store.pending_mechanics_action(campaign_id)?;
    if let Some(pending) = pending.as_ref().filter(|pending| pending.action_id == request.operation_id) {
        if !crate::player_actions::player_action_request_matches(
            pending.player_action_origin.as_ref(),
            origin,
        ) {
            return Err(DomainError::authority(
                "IdempotencyConflict",
                "Player action identity payload does not match",
            )
            .into());
        }
        if request.preview_only {
            return Err(rejected("This player action is awaiting a choice"));
        }
        return Ok(Prepared::Answer(PlayerActionAnswer::AwaitingChoice(awaiting_receipt(pending))));
    }
    if state.revision != request.expected_revision {
        return Err(DomainError::authority(
            "StaleRevision",
            "Panel action expected an obsolete campaign revision",
        )
        .into());
    }
    if pending.is_some() {
        return Err(rejected("Resolve the pending mechanics choice first"));
    }
    let snapshot = control_snapshot(store, state, &request.source)?;
    let kind = control_kind(&request.source);
    let panel = kind == Some(ControlKind::Panel);
    let level_up = kind == Some(ControlKind::LevelUp);
    let control = if panel {
        resolve_panel_control(store, &snapshot, &request.source, &request.selection, request.preview_only)?
    } else if level_up {
        resolve_level_up(store, &snapshot.state, &request.selection)?
    } else {
        resolve_card_control(store, &snapshot, &request.source, &request.selection)?
    };
    // What the player's own selection gives: a preview shows this, never a value measured from the
    // full scene (cover from an undiscovered wall, sight of an unseen creature).
    let shown_parameters = control.parameters.clone();
    let control = with_measured_facts(control, &snapshot.state)?;
    let Some(turn_id) = store.current_open_turn(campaign_id)? else {
        return Err(rejected_with("Panel action requires an open turn", "turn_unavailable"));
    };
    let controls = &control.tool.player_controls;
    if !controls.available {
        return Err(rejected_with(
            "This Ruleset's player controls are unavailable",
            "panel_action_unavailable",
        ));
    }
    sylvia_domain::schema_admission::validate_parameters(&control.parameters, &control.tool.input_schema)?;
    let basis = store.action_basis(campaign_id, &turn_id)?;
    let participant_ids: Vec<&str> =
        basis.participants.iter().map(|participant| participant.fields().participant_id.as_str()).collect();
    sylvia_domain::schema_admission::validate_references(
        &control.parameters,
        &control.tool.input_schema,
        &participant_ids,
    )?;
    let control_scope = player_control_scope(store, &snapshot.state)?;
    // A level is the player's to take outside their turns too, and before the adventure starts, when
    // no other control is open. Its own rules say when it isn't.
    if !level_up {
        crate::player_actions::validate_player_control(
            control_scope.as_ref(),
            &control.parameters,
            control.actor_parameter.as_deref(),
        )?;
    }
    check_player_action(&control.tool, &control.parameters, &snapshot.state, request.preview_only)?;
    // Confirm the same visible intent; execution keeps the independently bound full-scene route.
    // The confirmed identity is the player's own selection, never the measured facts: the preview
    // and the execution must bind the same parameters, and a measured fact is filled on each.
    let confirmation_parameters =
        if !request.preview_only && controls.confirmation == Confirmation::Required && panel {
            resolve_panel_control(store, &snapshot, &request.source, &request.selection, true)?.parameters
        } else {
            shown_parameters.clone()
        };
    let mut identity = JsonMap::new();
    identity.insert("operation_id".into(), request.operation_id.as_str().into());
    identity.insert("origin".into(), Json::Object(origin.clone()));
    identity.insert("parameters".into(), Json::Object(confirmation_parameters));
    identity.insert("package_sha256".into(), control.tool.package_sha256.as_str().into());
    identity.insert("tool".into(), control.tool.name.as_str().into());
    identity.insert("policy".into(), control_policy(controls.confirmation, controls.response));
    let token = sha256_hex(canonical_json_bytes(&Json::Object(identity)));
    if request.preview_only {
        let presentation = player_action_preview(
            store,
            &control.tool,
            &shown_parameters,
            &snapshot,
            &request.source,
            &request.selection,
        )?;
        // Confirm the resolved actor even when a saved card has no live selection.
        let actor = control.actor_parameter.as_deref().and_then(|parameter| {
            let wanted = control.parameters.get(parameter)?;
            let actors = control_scope.as_ref()?.get("actors")?.as_array()?;
            actors.iter().find(|item| same_value(item.get("id").unwrap_or(&Json::Null), wanted)).cloned()
        });
        let mut answer = JsonMap::new();
        answer.insert("campaign_id".into(), campaign_id.into());
        answer.insert("revision".into(), request.expected_revision.into());
        answer.insert("label".into(), control.label.as_str().into());
        // No selection is an empty one.
        let selection = if sylvia_domain::json_read::is_set(&request.selection) {
            request.selection.clone()
        } else {
            json!({})
        };
        answer.insert("selection".into(), selection);
        answer.insert("actor".into(), actor.unwrap_or(Json::Null));
        answer
            .insert("confirmation_required".into(), (controls.confirmation == Confirmation::Required).into());
        answer.insert("confirmation".into(), token.as_str().into());
        answer.insert("response".into(), controls.response.as_str().into());
        let preview = crate::result_cards::project_result_card(
            controls.preview.clone().map(Json::Object).as_ref(),
            &shown_parameters,
            &JsonMap::new(),
        );
        answer.insert("preview".into(), preview.map_or(Json::Null, Json::Object));
        // A key already present keeps its place.
        for (key, value) in presentation.unwrap_or_default() {
            answer.insert(key, value);
        }
        return Ok(Prepared::Answer(PlayerActionAnswer::Preview(owned_payload(&Json::Object(answer))?)));
    }
    let (confirmation, response) = (controls.confirmation, controls.response);
    Ok(Prepared::Control {
        control: Box::new(control),
        token,
        confirmation,
        response,
        turn_id,
        writer: snapshot.state.writer,
    })
}

/// The card's button: the Ruleset's action, for the character and the picks in `selection`, which says
/// `between_levels` for a choice outside a level. The action checks the picks itself.
fn resolve_level_up(
    store: &AuthorityStore,
    state: &CampaignState,
    selection: &Json,
) -> Result<ResolvedControl, Failure> {
    let stage = match selection.get("between_levels") {
        None => Stage::Advancement,
        Some(_) => Stage::BetweenLevels,
    };
    let keys = if stage == Stage::BetweenLevels { 3 } else { 2 };
    let named = selection.get("between_levels").is_none_or(|named| *named == json!(true));
    let (Some(character), Some(picks @ Json::Object(_)), true) = (
        selection.get("character").and_then(Json::as_str),
        selection.get("picks"),
        named && selection.as_object().is_some_and(|selection| selection.len() == keys),
    ) else {
        return Err(rejected("The level-up card sent something other than a character and picks"));
    };
    let Some(tool) = action_for(store, &state.campaign_id, stage)? else {
        return Err(rejected("This card is unavailable"));
    };
    let label = if stage == Stage::BetweenLevels { "Choose" } else { "Level up" };
    let parameters = action_parameters(character, picks);
    let actor_parameter = Some(ACTION_PARAMETERS[0].into());
    Ok(ResolvedControl { tool, parameters, label: label.into(), actor_parameter })
}

/// An immutable saved button, validated against the current package.
pub(super) fn resolve_card_control(
    store: &AuthorityStore,
    snapshot: &CampaignSnapshot,
    source: &Json,
    selection: &Json,
) -> Result<ResolvedControl, Failure> {
    if sylvia_domain::json_read::is_set(selection) {
        return Err(rejected("Result-card actions do not accept replacement parameters"));
    }
    let unavailable = || rejected("The saved card action is unavailable");
    if control_kind(source) == Some(ControlKind::LevelUp) {
        return Err(unavailable());
    }
    let source_action = source.get("action_id").cloned().unwrap_or(Json::Null);
    let original = snapshot
        .actions
        .iter()
        .find(|action| same_value(&Json::from(action.action_id.as_str()), &source_action));
    let card = original.and_then(|action| action.result.get("result_card"));
    // A mechanics-choice source reaches here without a button index, an unchecked failure before
    // the card's checks.
    let Some(index) = source.get("button_index") else {
        return Err(DomainError::uncaught("KeyError", "'button_index'").into());
    };
    let index = index.as_i64().unwrap_or(-1);
    let Some(Json::Object(card)) = card else { return Err(unavailable()) };
    let version_ok =
        matches!(card.get("version"), Some(Json::Number(n)) if n.is_i64() && n.as_i64() == Some(1));
    let Some(Json::Array(actions)) = card.get("actions") else { return Err(unavailable()) };
    let Ok(index) = usize::try_from(index) else { return Err(unavailable()) };
    if !version_ok || actions.len() > 8 || index >= actions.len() {
        return Err(unavailable());
    }
    let Some(Json::Object(action)) = actions.get(index) else { return Err(unavailable()) };
    let Some(Json::Object(parameters)) = action.get("parameters") else { return Err(unavailable()) };
    let original = original.expect("a card came from a saved action");
    let tools: Vec<super::content_reads::CatalogTool> =
        super::content_reads::catalog_on(store, &snapshot.state.campaign_id, false, false)?
            .into_iter()
            .filter(|tool| {
                same_value(&Json::from(tool.name.as_str()), action.get("tool").unwrap_or(&Json::Null))
                    && tool.package_id == original.package_id
            })
            .collect();
    let [tool] = <[_; 1]>::try_from(tools)
        .map_err(|_| rejected::<DomainError>("The saved card mechanic is currently unavailable"))?;
    let label = match action.get("label") {
        None => "Action".to_owned(),
        Some(label) => sylvia_domain::json_read::python_text(label),
    };
    let actor_parameter = tool.player_controls.actor_parameter.clone();
    Ok(ResolvedControl {
        tool,
        parameters: owned_payload(&Json::Object(parameters.clone()))?,
        label,
        actor_parameter,
    })
}

/// The player's actor identities, through the same Ruleset scope as the GM's context.
pub(super) fn player_control_scope(
    store: &AuthorityStore,
    state: &sylvia_domain::authority::CampaignState,
) -> Result<Option<JsonMap>, Failure> {
    let Some(declared) = super::content_reads::decision_scope_declaration(store, state)? else {
        return Ok(None);
    };
    let state = super::level_trial::in_play(store, state, &declared)?;
    crate::decision_scope::project_player_control_scope(&state, &declared)
        .map(Some)
        .map_err(|error| Failure::Store(super::common::projection_rejected(error)))
}

/// The participants' context payloads, as the package checks read them.
fn participants(state: &sylvia_domain::authority::CampaignState) -> JsonMap {
    state
        .participants
        .iter()
        .map(|participant| {
            (participant.fields().participant_id.clone(), super::common::participant_context(participant))
        })
        .collect()
}

/// The facts the Ruleset measures, filled into a player control's inputs before they are checked,
/// as execution fills them. A panel action can then leave a measured input out, such as the
/// Combat map attacks' distance and sight, and the player's checks and preview see the value the
/// action will use. A required fact Sylvia can't measure is refused in the player's words; any
/// other failed measuring run leaves the inputs as they are, and execution measures again.
pub(super) fn with_measured_facts(
    mut control: crate::action_sequences::ResolvedControl,
    campaign: &sylvia_domain::authority::CampaignState,
) -> Result<crate::action_sequences::ResolvedControl, Failure> {
    control.parameters = measured_parameters(&control.tool, &control.parameters, campaign)?;
    Ok(control)
}

/// [`with_measured_facts`] for a tool's parameters alone.
pub(super) fn measured_parameters(
    tool: &super::content_reads::CatalogTool,
    parameters: &JsonMap,
    campaign: &sylvia_domain::authority::CampaignState,
) -> Result<JsonMap, Failure> {
    let participants: JsonMap = campaign
        .participants
        .iter()
        .map(|participant| {
            (participant.fields().participant_id.clone(), super::common::participant_context(participant))
        })
        .collect();
    let context = sylvia_domain::authority::MechanicContext {
        campaign_id: campaign.campaign_id.clone(),
        campaign_revision: campaign.revision,
        turn_id: String::new(),
        action_id: String::new(),
        state: campaign.state.clone(),
        parameters: parameters.clone(),
        participants,
        choice_resolution: None,
        by_player: true,
    };
    match crate::action_guarantees::measure_facts(&tool.execute, &tool.input_schema, &context) {
        Ok((measured, _)) => Ok(measured),
        // The measuring tool's words ask the Game Master to give the value, which a player can't. The
        // Ruleset's own reason comes first, when its rules refuse without that fact.
        Err(crate::package_mechanic::MechanicFailure::Rejected(_)) => {
            let open = fact_inputs(tool).filter(|name| !parameters.contains_key(name)).collect();
            decide_player_action(tool, parameters, &seen_of(campaign, true)?, &open)?;
            Err(rejected_with("Sylvia can't measure this on the map", "panel_action_unavailable"))
        }
        Err(_) => Ok(parameters.clone()),
    }
}

/// The package's own checks, at projection and right before execution; a player's view sees only
/// known geometry.
pub(super) fn check_player_action(
    tool: &super::content_reads::CatalogTool,
    parameters: &JsonMap,
    campaign: &sylvia_domain::authority::CampaignState,
    player_view: bool,
) -> Result<(), Failure> {
    if tool.check_player_action.is_none() {
        return Ok(());
    }
    decide_player_action(tool, parameters, &seen_of(campaign, player_view)?, &BTreeSet::new()).map(drop)
}

/// The campaign's state and participants as a package check reads them: whole, or as the
/// player's view, which sees only known geometry. Made once for every check of one read.
pub(super) fn seen_of(
    campaign: &sylvia_domain::authority::CampaignState,
    player_view: bool,
) -> Result<Seen, Failure> {
    let mut seen = Seen { state: campaign.state.clone(), participants: participants(campaign) };
    if player_view {
        let known = |value: JsonMap| -> Result<JsonMap, Failure> {
            match sylvia_engine::spatial::player_known::player_known_spatial_value(&Json::Object(value)) {
                Ok(Json::Object(map)) => Ok(owned_payload(&Json::Object(map))?),
                Ok(_) => Err(DomainError::type_error("Safe payload must be a JSON object").into()),
                Err(error) => {
                    let class = match &error {
                        sylvia_engine::spatial::SpatialError::Validation(_) => "SpatialValidationError",
                        sylvia_engine::spatial::SpatialError::Uncaught { error_type, .. } => error_type,
                    };
                    Err(DomainError::uncaught(class, error.to_string()).into())
                }
            }
        };
        seen.state = known(seen.state)?;
        seen.participants = known(seen.participants)?;
    }
    Ok(seen)
}

/// [`check_player_action`] on state already seen, with the inputs the player hasn't picked yet
/// (`open`, an option's check), giving the tool's declared cost as the player is told it.
pub(super) fn decide_player_action(
    tool: &super::content_reads::CatalogTool,
    parameters: &JsonMap,
    seen: &Seen,
    open: &BTreeSet<String>,
) -> Result<Vec<Cost>, Failure> {
    let Some(checker) = &tool.check_player_action else { return Ok(Vec::new()) };
    let decision = checker.decide(parameters, seen, open);
    match decision.reason {
        None => Ok(decision.cost),
        Some(reason) if decision.opens.as_deref() == Some(OPENS) => {
            Err(rejected_with(&reason, CHOICES_MISSING))
        }
        Some(reason) => Err(rejected_with(&reason, "player_action_unavailable")),
    }
}

/// The one card a precondition's `opens` can name: the character's choices outside a level.
const OPENS: &str = "between_levels";
/// The code of a refusal that card answers.
const CHOICES_MISSING: &str = "choices_missing";

/// Whether the character's card of choices outside a level answers this refusal.
fn answered_by_choices(failure: &Failure) -> bool {
    matches!(failure, Failure::Domain(DomainError::Rejected { code, .. }) if code == CHOICES_MISSING)
}

/// The current lock's player UI surfaces, projected with the lock's capabilities, with a control
/// for each feature a character can use.
pub(super) fn player_surfaces(store: &AuthorityStore, campaign_id: &str) -> Result<Vec<JsonMap>, Failure> {
    let lock = store.current_package_lock(campaign_id)?.package_lock;
    let capabilities: Vec<String> =
        lock.entries().iter().flat_map(|entry| entry.capabilities().iter().cloned()).collect();
    let (prompts, ui) = store.package_surfaces_for_current_lock(campaign_id)?;
    let surfaces = crate::package_library::project_surfaces(&prompts, &ui, &capabilities)?.ui_surfaces;
    let surfaces = crate::launch_compatibility::player_ui_surfaces(&surfaces, &lock)?;
    super::feature_controls::expanded(store, campaign_id, surfaces)
}

/// The first mapping in a list whose `id` is `wanted`.
/// The panel a control's source names.
pub(super) fn panel_of(source: &Json) -> &Json {
    source.get("surface_id").unwrap_or(&Json::Null)
}

fn find_by_id<'a>(items: Option<&'a Json>, wanted: &Json) -> Option<&'a JsonMap> {
    let Some(Json::Array(items)) = items else { return None };
    items
        .iter()
        .filter_map(Json::as_object)
        .find(|item| same_value(item.get("id").unwrap_or(&Json::Null), wanted))
}

fn key_error(key: &str) -> DomainError {
    DomainError::uncaught("KeyError", format!("'{key}'"))
}

fn spatial_failure(error: sylvia_engine::spatial::SpatialError) -> Failure {
    let class = match &error {
        sylvia_engine::spatial::SpatialError::Validation(_) => "SpatialValidationError",
        sylvia_engine::spatial::SpatialError::Uncaught { error_type, .. } => error_type,
    };
    DomainError::uncaught(class, error.to_string()).into()
}

/// A tactical grid error: the invalid selection refusal, or an unchecked spatial failure passing
/// through.
fn tactical_failure(error: crate::tactical_grid::TacticalGridError) -> Failure {
    match error {
        crate::tactical_grid::TacticalGridError::Invalid(_) => {
            rejected_with("Panel action selection is invalid", "panel_action_invalid")
        }
        crate::tactical_grid::TacticalGridError::Uncaught(error) => spatial_failure(error),
    }
}

/// A segment preview's errors: every one passes through unchecked.
fn segment_failure(error: crate::tactical_grid::TacticalGridError) -> Failure {
    match error {
        crate::tactical_grid::TacticalGridError::Invalid(message) => {
            DomainError::uncaught("TacticalGridError", message).into()
        }
        crate::tactical_grid::TacticalGridError::Uncaught(error) => spatial_failure(error),
    }
}

/// [`bind_panel_control`], refusing a control whose rule the game can't use right now.
pub(super) fn resolve_panel_control(
    store: &AuthorityStore,
    snapshot: &CampaignSnapshot,
    source: &Json,
    selection: &Json,
    known_map: bool,
) -> Result<ResolvedControl, Failure> {
    let (control, callable) = bind_panel_control(store, snapshot, source, selection, known_map)?;
    if callable {
        return Ok(control);
    }
    Err(not_callable_reason(store, &snapshot.state, &control, &BTreeSet::new())?)
}

/// A current panel declaration, binding only its advertised selection fields.
#[expect(clippy::too_many_lines, reason = "one sequence of steps, not yet split into smaller functions")]
pub(super) fn bind_panel_control(
    store: &AuthorityStore,
    snapshot: &CampaignSnapshot,
    source: &Json,
    selection: &Json,
    known_map: bool,
) -> Result<(ResolvedControl, bool), Failure> {
    let campaign_id = snapshot.state.campaign_id.as_str();
    let panel = panel_of(source);
    let panel_action_id = source.get("action_id").cloned().unwrap_or(Json::Null);
    let unavailable = || rejected_with("Panel action is unavailable", "panel_action_unavailable");
    let invalid = || rejected_with("Panel action is invalid", "panel_action_invalid");
    let selection_invalid = || rejected_with("Panel action selection is invalid", "panel_action_invalid");
    let surfaces = player_surfaces(store, campaign_id)?;
    let Some(surface) = surfaces.iter().find(|item| same_value(item.get("id").unwrap_or(&Json::Null), panel))
    else {
        return Err(unavailable());
    };
    let Some(action) = find_by_id(surface.get("actions"), &panel_action_id) else {
        return Err(unavailable());
    };
    let Some(Json::String(intent)) = action.get("intent") else { return Err(invalid()) };
    let named = |include_unexposed: bool| -> Result<Vec<super::content_reads::CatalogTool>, Failure> {
        Ok(super::content_reads::catalog_on(store, campaign_id, false, include_unexposed)?
            .into_iter()
            .filter(|tool| tool.name == *intent)
            .collect())
    };
    // A rule the game can't use right now still binds the selection, so the refusal can name why.
    let (tool, callable_now) = match <[_; 1]>::try_from(named(false)?) {
        Ok([tool]) => (tool, true),
        Err(admitted) if admitted.is_empty() => {
            let [tool] = <[_; 1]>::try_from(named(true)?).map_err(|_| no_rule())?;
            (tool, false)
        }
        Err(_) => return Err(no_rule()),
    };
    let Some(Json::Object(fixed)) = action.get("params") else { return Err(invalid()) };
    let (selection, picked) = picks::taken(selection)?;
    let selection = &selection;
    let renderer = Renderer::named(surface.get("renderer"));
    let surface_source = surface.get("source").unwrap_or(&Json::Null);
    let (state, participants) = (&snapshot.state.state, &snapshot.state.participants);
    let source_data = || -> Result<Json, Failure> {
        Ok(crate::tactical_grid::resolve_surface_source(surface_source, state, participants)?)
    };
    let bindings = action.get("bindings").filter(|bindings| !bindings.is_null());
    let mut parameters = match (bindings, renderer) {
        (None, _) => {
            if sylvia_domain::json_read::is_set(selection) {
                return Err(invalid());
            }
            owned_payload(&Json::Object(fixed.clone()))?
        }
        (Some(_), Some(Renderer::Inventory)) => {
            crate::player_actions::resolve_inventory_action_parameters(action, selection, &source_data()?)?
        }
        (Some(_), Some(Renderer::PieceTable)) => {
            let data = source_data()?;
            let declared = super::content_reads::decision_scope_declaration(store, &snapshot.state)?;
            let viewers = crate::decision_scope::player_viewer_ids(&snapshot.state, declared.as_ref());
            // The surface's action identities.
            let mut action_ids = BTreeSet::new();
            if let Some(Json::Array(actions)) = surface.get("actions") {
                for item in actions {
                    action_ids.insert(sylvia_domain::json_read::python_text(
                        item.get("id").ok_or_else(|| key_error("id"))?,
                    ));
                }
            }
            crate::piece_table::project_piece_table(&data, &viewers, &action_ids)
                .and_then(|table| {
                    crate::piece_table::resolve_piece_action_parameters(action, selection, &table)
                })
                .map_err(|_| selection_invalid())?
        }
        (Some(_), Some(kind @ (Renderer::Party | Renderer::UnitList))) => {
            crate::player_actions::resolve_party_action_parameters(
                action,
                selection,
                &source_data()?,
                kind == Renderer::UnitList,
            )?
        }
        (Some(_), Some(kind @ (Renderer::TacticalGrid | Renderer::CoordinateMap))) => {
            let (data, state_paths) = crate::tactical_grid::resolve_surface_source_with_state_paths(
                surface_source,
                state,
                participants,
            )?;
            let projection = if kind == Renderer::CoordinateMap {
                let actions = surface.get("actions").unwrap_or(&Json::Null);
                let actor =
                    crate::tactical_grid::coordinate_actor_reference(actions).map_err(tactical_failure)?;
                crate::tactical_grid::project_coordinate_map(&data, actor.as_deref(), &state_paths)
            } else {
                crate::tactical_grid::project_tactical_grid(&data)
            }
            .map_err(tactical_failure)?;
            let scene = data.get("scene").cloned();
            let authoritative = if known_map {
                let known = crate::tactical_grid::player_known_spatial_scene(
                    scene.as_ref().unwrap_or(&Json::Null),
                    false,
                )
                .map_err(spatial_failure)?;
                Some(Json::Object(known))
            } else {
                scene
            };
            crate::tactical_grid::resolve_tactical_action_parameters(
                action,
                selection,
                &projection,
                authoritative.as_ref(),
            )
            .map_err(tactical_failure)?
        }
        (Some(_), Some(Renderer::NetworkGraph)) => {
            let data = source_data()?;
            let graph = |error: DomainError| -> Failure {
                if error.python_class() == "NetworkGraphError" {
                    selection_invalid()
                } else {
                    error.into()
                }
            };
            let projection =
                crate::network_graph::project_network_graph(&data, &BTreeSet::new()).map_err(graph)?;
            let scope = player_control_scope(store, &snapshot.state)?;
            let controlled: BTreeSet<String> = match &scope {
                Some(scope) if scope.get("available") == Some(&Json::Bool(true)) => scope
                    .get("actors")
                    .ok_or_else(|| key_error("actors"))?
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|actor| {
                        actor.get("id").map(sylvia_domain::json_read::python_text).unwrap_or_default()
                    })
                    .collect(),
                _ => BTreeSet::new(),
            };
            crate::network_graph::resolve_network_action_parameters(
                &Json::Object(action.clone()),
                selection,
                &projection,
                &controlled,
            )
            .map_err(graph)?
        }
        (Some(_), _) => return Err(invalid()),
    };
    let binding_actor = match bindings {
        Some(Json::Object(bindings)) => {
            bindings.iter().find(|(_, value)| value.as_str() == Some("actor")).map(|(key, _)| key.clone())
        }
        _ => None,
    };
    let mut label = sylvia_domain::json_read::python_text(action.get("label").unwrap_or(&panel_action_id));
    if action.contains_key("choices") || !picked.is_empty() {
        let character = binding_actor.as_ref().and_then(|input| parameters.get(input)).and_then(Json::as_str);
        let names = super::actions::character_names(&snapshot.state, &tool.package_id, character);
        let called =
            picks::filled(action, tool.check_player_action.as_ref(), &names, picked, &mut parameters)?;
        // Two presses that differ only in a pick read differently in the queue.
        if !called.is_empty() {
            label = format!("{label}: {}", called.join(", "));
        }
    }
    let actor_parameter = tool.player_controls.actor_parameter.clone().or(binding_actor);
    let mut control = ResolvedControl { tool, parameters, label, actor_parameter };
    fill_copied_inputs(&mut control);
    Ok((control, callable_now))
}

/// The inputs a tool declares as a copy of another one (`x-sylvia-gm-derived`), each with the
/// input it copies.
pub(super) fn copied_inputs(tool: &super::content_reads::CatalogTool) -> Vec<(String, String)> {
    let properties = tool.input_schema.get("properties").and_then(Json::as_object);
    let copy = |(input, schema): (&String, &Json)| {
        let derived = schema.get("x-sylvia-gm-derived")?;
        (derived.get("kind")?.as_str()? == "copy")
            .then(|| Some((input.clone(), derived.get("source")?.as_str()?.to_owned())))
            .flatten()
    };
    properties.into_iter().flatten().filter_map(copy).collect()
}

/// Fill in the control's copied inputs, as they are for the Game Master's call, so a control binds
/// only what the player chooses. An input the control gives itself stays.
pub(super) fn fill_copied_inputs(control: &mut ResolvedControl) {
    for (input, source) in copied_inputs(&control.tool) {
        if !control.parameters.contains_key(&input) {
            if let Some(value) = control.parameters.get(&source).cloned() {
                control.parameters.insert(input, value);
            }
        }
    }
}

/// A panel action whose package has no tool for its intent.
pub(super) fn no_rule() -> Failure {
    rejected_with("This Ruleset has no rule for this action", "panel_action_unavailable")
}

/// Why a panel action's rule can't be used now, in the player's words: the game isn't in play,
/// the Ruleset's feature is off, or the Ruleset's own check of the action names what is missing.
pub(super) fn not_callable_reason(
    store: &AuthorityStore,
    campaign: &sylvia_domain::authority::CampaignState,
    control: &ResolvedControl,
    open: &BTreeSet<String>,
) -> Result<Failure, Failure> {
    let (tool, parameters) = (&control.tool, &control.parameters);
    let refuse = |reason: &str| -> Failure { rejected_with(reason, "panel_action_unavailable") };
    let basis = store.package_catalog_basis(&campaign.campaign_id)?;
    let Some(declaration) =
        basis.declarations.iter().map(|(_, declaration)| declaration).find(|item| item.name == tool.name)
    else {
        return Ok(no_rule());
    };
    if basis.lifecycle != "active"
        || !declaration.writers.contains(&basis.writer)
        || !declaration.turn_statuses.contains(&basis.turn_status)
    {
        return Ok(refuse("Gameplay is unavailable in this session"));
    }
    let feature_on = basis
        .lock
        .package_lock
        .entries()
        .iter()
        .any(|entry| entry.capabilities().contains(&declaration.capability));
    if !feature_on {
        return Ok(refuse("This Ruleset feature is off in this campaign"));
    }
    // Measured as a callable action's check is, so the check meets the inputs execution would use;
    // while a pick is open, what can't be measured yet is open too.
    let mut open = open.clone();
    let measured = if open.is_empty() {
        match measured_parameters(tool, parameters, campaign) {
            Ok(measured) => measured,
            Err(reason) => return Ok(reason),
        }
    } else {
        open.extend(open_facts(control));
        parameters.clone()
    };
    match decide_player_action(tool, &measured, &seen_of(campaign, true)?, &open) {
        Err(reason) => Ok(reason),
        Ok(_) => Ok(refuse(NOT_NOW)),
    }
}

/// The bodies the player's map shows with the circles their rules declare. None where the map can't be
/// drawn: the preview that asks says why.
fn circles_on(actions: &Json, data: &Json, state_paths: &crate::tactical_grid::StatePaths) -> Vec<Json> {
    crate::tactical_grid::coordinate_actor_reference(actions)
        .and_then(|actor| crate::tactical_grid::project_coordinate_map(data, actor.as_deref(), state_paths))
        .map_or_else(|_| Vec::new(), |map| crate::map_segment_preview::bodies_with_circles(&map["entities"]))
}

/// Display-only paths bound to the known geometry (a panel's segment preview), then the package's
/// own preview; commitment keeps the full-scene parameters.
pub(super) fn player_action_preview(
    store: &AuthorityStore,
    tool: &super::content_reads::CatalogTool,
    parameters: &JsonMap,
    snapshot: &CampaignSnapshot,
    source: &Json,
    selection: &Json,
) -> Result<Option<JsonMap>, Failure> {
    let panel = control_kind(source) == Some(ControlKind::Panel);
    let mut segment: Option<JsonMap> = None;
    if panel && sylvia_domain::json_read::is_set(selection) {
        let surfaces = player_surfaces(store, &snapshot.state.campaign_id)?;
        let wanted = panel_of(source);
        let surface = surfaces.iter().find(|row| same_value(row.get("id").unwrap_or(&Json::Null), wanted));
        let action_id = source.get("action_id").unwrap_or(&Json::Null);
        let action = surface.and_then(|surface| find_by_id(surface.get("actions"), action_id));
        if let (Some(surface), Some(action)) = (surface, action) {
            if action.get("spatial_preview").is_some_and(sylvia_domain::json_read::is_set) {
                let (data, state_paths) = crate::tactical_grid::resolve_surface_source_with_state_paths(
                    surface.get("source").unwrap_or(&Json::Null),
                    &snapshot.state.state,
                    &snapshot.state.participants,
                )?;
                let coordinates = Renderer::named(surface.get("renderer")) == Some(Renderer::CoordinateMap);
                let actions = surface.get("actions").filter(|_| coordinates);
                let circles =
                    actions.map_or_else(Vec::new, |actions| circles_on(actions, &data, &state_paths));
                let Json::Object(mut data) = data else {
                    return Err(DomainError::type_error("'NoneType' object is not subscriptable").into());
                };
                let scene = data.get("scene").cloned().ok_or_else(|| key_error("scene"))?;
                let known = crate::tactical_grid::player_known_spatial_scene(&scene, false)
                    .map_err(spatial_failure)?;
                data.insert("scene".into(), Json::Object(known));
                let mut with_action = surface.clone();
                with_action.insert("action".into(), Json::Object(action.clone()));
                segment = crate::map_segment_preview::segment_preview(
                    &with_action,
                    &Json::Object(data),
                    selection,
                    &circles,
                )
                .map_err(segment_failure)?;
                if tool.player_controls.preflight.is_empty() || !tool.player_controls.has_own_preview() {
                    return Ok(segment);
                }
            }
        }
    }
    let Some(previewer) = &tool.preview_player_action else { return Ok(None) };
    // A refusal, type, value or key error gives no preview.
    let parameters = if panel {
        match bind_panel_control(store, snapshot, source, selection, true) {
            Ok((control, _)) => control.parameters,
            Err(Failure::Domain(error))
                if matches!(
                    error.python_class(),
                    "CommandRejected"
                        | "MechanicsRejected"
                        | "RulesetPreconditionRejected"
                        | "TypeError"
                        | "ValueError"
                        | "KeyError"
                ) =>
            {
                return Ok(None)
            }
            Err(failure) => return Err(failure),
        }
    } else {
        parameters.clone()
    };
    let presentation = previewer.preview(&parameters, &snapshot.state.state, &participants(&snapshot.state));
    match (presentation, segment) {
        (Some(presentation), Some(segment)) => {
            // The segment, then the presentation, with the presentation's map preview, else the segment's.
            let map_preview = presentation
                .get("map_preview")
                .filter(|value| sylvia_domain::json_read::is_set(value))
                .cloned()
                .or_else(|| segment.get("map_preview").cloned())
                .unwrap_or(Json::Null);
            let mut merged = segment;
            for (key, value) in presentation {
                merged.insert(key, value);
            }
            merged.insert("map_preview".into(), map_preview);
            Ok(Some(owned_payload(&Json::Object(merged))?))
        }
        (presentation, _) => Ok(presentation),
    }
}

/// The direct action's public call and result placed in its initiating session.
pub(super) async fn append_references(
    store: &StoreHandle,
    session_id: Option<&str>,
    receipt: &ActionReceipt,
) -> Result<(), ActionError> {
    let Some(session_id) = session_id else { return Ok(()) };
    let _session = store.lanes().sessions.acquire(session_id).await;
    let (session_id, campaign_id, action_id) =
        (session_id.to_owned(), receipt.campaign_id.clone(), receipt.action_id.clone());
    store
        .call(move |store| {
            let events = store.action_call_events(&campaign_id, &action_id)?;
            store.append_canonical_references(&session_id, &events).map(drop)
        })
        .await?;
    Ok(())
}

/// A panel control's identity, as `execute_panel_action` takes it.
#[derive(Debug, Clone)]
pub struct PanelActionReceipt {
    pub campaign_id: String,
    pub surface_id: String,
    pub panel_action_id: String,
    pub operation_id: String,
    pub expected_revision: i64,
    /// No selection is `Json::Null`.
    pub selection: Json,
    pub session_id: Option<String>,
}

/// A matching direct receipt recovered without preview, execution, dice or narration. The committed
/// action's receipt, the awaiting choice's receipt, or `None`; the same operation with another
/// control or selection is an `IdempotencyConflict`.
pub async fn panel_action_receipt(
    store: &StoreHandle,
    request: &PanelActionReceipt,
) -> Result<Option<PlayerActionAnswer>, ActionError> {
    let mut source = JsonMap::new();
    source.insert("kind".into(), "panel".into());
    source.insert("surface_id".into(), request.surface_id.as_str().into());
    source.insert("action_id".into(), request.panel_action_id.as_str().into());
    let origin = sylvia_domain::player_actions::player_control_origin(
        &Json::Object(source),
        request.expected_revision,
        &request.selection,
        request.session_id.as_deref(),
    )?;
    let _operation = store.operation()?;
    let request = request.clone();
    store.call(move |store| Ok(receipt_on(store, &request, &origin))).await?.map_err(ActionError::from)
}

fn receipt_on(
    store: &AuthorityStore,
    request: &PanelActionReceipt,
    origin: &JsonMap,
) -> Result<Option<PlayerActionAnswer>, Failure> {
    let campaign_id = request.campaign_id.as_str();
    // Refused for a campaign that is missing, before the session is checked.
    store.campaign_now(campaign_id)?;
    if let Some(session_id) = &request.session_id {
        if super::content_reads::active_dm_session(store, session_id)?.campaign_id() != Some(campaign_id) {
            return Err(rejected("Player action belongs to another campaign"));
        }
    }
    let conflict =
        || DomainError::authority("IdempotencyConflict", "Player action identity payload does not match");
    if let Some(existing) = store.action_hit(campaign_id, &request.operation_id)? {
        let stored = saved_origin(store, campaign_id, &request.operation_id)?;
        if !crate::player_actions::player_action_request_matches(stored.as_ref(), origin) {
            return Err(conflict().into());
        }
        return Ok(Some(PlayerActionAnswer::Receipt(existing.receipt)));
    }
    if let Some(pending) = store.pending_mechanics_action(campaign_id)? {
        if pending.action_id == request.operation_id {
            if !crate::player_actions::player_action_request_matches(
                pending.player_action_origin.as_ref(),
                origin,
            ) {
                return Err(conflict().into());
            }
            return Ok(Some(PlayerActionAnswer::AwaitingChoice(awaiting_receipt(&pending))));
        }
    }
    Ok(None)
}

/// A refusal's reason is its message; a type, value or key error gives "Choose the required
/// action selections"; anything else propagates.
pub(super) fn availability_reason(failure: Failure) -> Result<String, Failure> {
    const SELECTIONS: &str = "Choose the required action selections";
    match failure {
        Failure::Domain(error) => match &error {
            DomainError::Rejected { error_type, message, .. }
                if matches!(*error_type, "CommandRejected" | "MechanicsRejected") =>
            {
                Ok(message.clone())
            }
            DomainError::Value(_)
            | DomainError::Type(_)
            | DomainError::Diagnosed { .. }
            | DomainError::Issues { .. } => Ok(SELECTIONS.to_owned()),
            DomainError::Uncaught { error_type, .. }
                if matches!(*error_type, "KeyError" | "JSONDecodeError" | "UnicodeDecodeError") =>
            {
                Ok(SELECTIONS.to_owned())
            }
            _ => Err(Failure::Domain(error)),
        },
        Failure::Store(StoreError::Coded(coded))
            if coded
                .error_type
                .is_none_or(|kind| matches!(kind, "CommandRejected" | "MechanicsRejected")) =>
        {
            Ok(coded.message)
        }
        Failure::Store(StoreError::Coded(coded))
            if matches!(coded.error_type, Some("ValueError" | "TypeError" | "KeyError")) =>
        {
            Ok(SELECTIONS.to_owned())
        }
        other => Err(other),
    }
}

/// The owner's one decision on a resolved control: whether it can be done now with the inputs
/// given, and its cost. The availability check runs it on the player's whole selection; the
/// options projection runs it on each option before the player picks, with the inputs still to
/// pick in `open`. Measured facts are measured only on a whole selection; on an option they are
/// open too.
pub(super) fn decide_resolved(
    control: ResolvedControl,
    moment: &Moment<'_>,
    open: &BTreeSet<String>,
) -> Result<Vec<Cost>, Failure> {
    let (control, open, seen) = admitted(control, moment, open)?;
    decide_player_action(&control.tool, &control.parameters, seen, &open)
}

/// What a decision is made on, once the control's inputs fit its tool and its creature is the
/// player's: the control with its measured facts, what stays open, and the campaign as it stands.
fn admitted<'m>(
    control: ResolvedControl,
    moment: &'m Moment<'_>,
    open: &BTreeSet<String>,
) -> Result<(ResolvedControl, BTreeSet<String>, &'m Seen), Failure> {
    let campaign = moment.campaign;
    let seen = moment.seen.as_ref().map_err(|reason| -> Failure { rejected(*reason) })?;
    let mut open = open.clone();
    let control = if open.is_empty() {
        with_measured_facts(control, campaign)?
    } else {
        open.extend(open_facts(&control));
        control
    };
    if !control.tool.player_controls.available {
        return Err(rejected("This Ruleset's player controls are unavailable"));
    }
    let mut schema = control.tool.input_schema.clone();
    if let Some(Json::Array(required)) = schema.get_mut("required") {
        required.retain(|name| name.as_str().is_none_or(|name| !open.contains(name)));
    }
    sylvia_domain::schema_admission::validate_parameters(&control.parameters, &schema)?;
    let participant_ids: Vec<&str> = campaign.participants.iter().map(|item| item.participant_id()).collect();
    sylvia_domain::schema_admission::validate_references(&control.parameters, &schema, &participant_ids)?;
    crate::player_actions::validate_player_control(
        moment.scope.as_ref(),
        &control.parameters,
        control.actor_parameter.as_deref(),
    )?;
    Ok((control, open, seen))
}

/// [`decide_resolved`] with the steps the player has already queued ahead of it.
pub(super) fn decide_after_queue(
    control: &ResolvedControl,
    moment: &Moment<'_>,
    open: &BTreeSet<String>,
) -> Result<Vec<Cost>, Failure> {
    let Some(queue) = &moment.queued else { return decide_resolved(control.clone(), moment, open) };
    queue.before_the_end::<Failure>()?;
    let mut open = open.clone();
    if queue.acts_before(&as_queued(control)) {
        open.extend(open_facts(control));
    }
    let (control, open, seen) = admitted(control.clone(), moment, &open)?;
    queue.decide(&as_queued(&control), seen, &open)
}

/// [`decide_after_queue`]'s answer for `control` behind the panel steps `before` it, or `None` while no
/// control can be used, whichever it is.
pub(super) fn check_behind(
    store: &AuthorityStore,
    state: CampaignState,
    control: &ResolvedControl,
    before: &[Json],
) -> Result<Option<Result<(), Failure>>, Failure> {
    let snapshot = control_snapshot(store, state, &Json::Null)?;
    let moment = Moment::of(store, &snapshot.state, false)?.after(store, &snapshot, before)?;
    if moment.closed().is_some() {
        return Ok(None);
    }
    Ok(Some(decide_after_queue(control, &moment, &BTreeSet::new()).map(drop)))
}

fn as_queued(control: &ResolvedControl) -> queued_steps::Resolved<'_> {
    queued_steps::Resolved {
        tool: &control.tool,
        parameters: &control.parameters,
        actor_parameter: control.actor_parameter.as_deref(),
        label: &control.label,
    }
}

/// The queue's panel steps, resolved as the run will resolve them and run in turn on a copy of what
/// the player knows. A step that doesn't resolve now does nothing here; the run says why.
fn queued(
    store: &AuthorityStore,
    snapshot: &CampaignSnapshot,
    now: &Seen,
    steps: &[Json],
) -> Result<Queued, Failure> {
    let mut queue = Queued::empty(now, store.package_catalog_basis(&snapshot.state.campaign_id)?);
    let mut campaign = snapshot.state.clone();
    let surfaces = player_surfaces(store, &snapshot.state.campaign_id)?;
    for step in steps {
        let (source, selection) = (&step["source"], &step["selection"]);
        if source["kind"] != "panel" {
            continue;
        }
        let bound = bind_panel_control(store, snapshot, source, selection, true);
        let Some((control, _)) = bound.ok().filter(|(control, now)| *now || queue.offers(&control.tool))
        else {
            queue.add_unknown();
            continue;
        };
        let switches = surfaces
            .iter()
            .find(|surface| surface.get("id") == Some(panel_of(source)))
            .is_some_and(|surface| queued_steps::switches(surface.get("source"), &source["action_id"]));
        let ran = if switches || control.tool.execute.ends_turn() {
            None
        } else {
            campaign.state.clone_from(&queue.after().state);
            ran_on_copy(store, &mut campaign, &control, &queue)?
        };
        queue.add(&as_queued(&control), switches, &open_facts(&control), ran);
    }
    Ok(queue)
}

/// The records `control` leaves once it has run behind `queue`, whose records `campaign` holds; `None` when
/// that can't be known before it runs, or when the next decision is then someone else's. A move
/// someone may react to is taken past them as bodies in the way and no more, so no answer behind it
/// tells the player who may.
fn ran_on_copy(
    store: &AuthorityStore,
    campaign: &mut sylvia_domain::authority::CampaignState,
    control: &ResolvedControl,
    queue: &Queued,
) -> Result<Option<Seen>, Failure> {
    let seen = queue.after();
    let Ok(control) = with_measured_facts(control.clone(), campaign) else { return Ok(None) };
    if !open_facts(&control).is_empty() {
        return Ok(None);
    }
    let step = as_queued(&control);
    let turn = player_control_scope(store, campaign)?;
    let mut stays_the_players = |after: &Seen| -> Result<bool, Failure> {
        campaign.state.clone_from(&after.state);
        Ok(player_control_scope(store, campaign)? == turn
            && !super::content_reads::waits_for_a_decision(store, queue.basis(), after)?)
    };
    let Some(after) = step.ran(seen) else { return Ok(None) };
    if stays_the_players(&after)? {
        return Ok(Some(after));
    }
    let Some(mover) = step.actor().filter(|_| step.moves()) else { return Ok(None) };
    let mut alone = seen.clone();
    let names = player_known::bodies_only(&mut alone.state, &mover);
    let Some(mut after) = step.ran(&alone) else { return Ok(None) };
    if !stays_the_players(&after)? {
        return Ok(None);
    }
    player_known::name_bodies(&mut after.state, &names);
    Ok(Some(after))
}

/// The facts the engine measures for a control's tool that aren't measured yet.
fn open_facts(control: &ResolvedControl) -> BTreeSet<String> {
    fact_inputs(&control.tool).filter(|name| !control.parameters.contains_key(name)).collect()
}

/// The inputs a tool's schema says the engine measures (`x-sylvia-gm-fact`).
fn fact_inputs(tool: &super::content_reads::CatalogTool) -> impl Iterator<Item = String> + '_ {
    tool.input_schema
        .get("properties")
        .and_then(Json::as_object)
        .into_iter()
        .flatten()
        .filter(|(_, property)| property.get("x-sylvia-gm-fact").is_some())
        .map(|(name, _)| name.clone())
}

/// A cost as data and in the player's words.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ShownCost {
    pub text: String,
    pub spends: Vec<Cost>,
}

impl ShownCost {
    /// `None` when the tool declares no cost.
    pub(super) fn of(spends: Vec<Cost>) -> Option<Self> {
        let text = sylvia_engine::exec::spending::cost_text(&spends);
        (!spends.is_empty()).then_some(Self { text, spends })
    }
}

/// One request's control checks: the presentation it shows and its cost, or the failure that
/// becomes its reason.
fn check_one(
    store: &AuthorityStore,
    snapshot: &CampaignSnapshot,
    moment: &Moment<'_>,
    expected_revision: i64,
    request: &JsonMap,
) -> Result<(JsonMap, Vec<Cost>), Failure> {
    let (source, selection) = (&request["source"], &request["selection"]);
    sylvia_domain::player_actions::player_control_origin(source, expected_revision, selection, None)?;
    let kind = sylvia_domain::json_read::member(source, "kind")?;
    let control = if kind == &Json::from("panel") {
        let (control, callable) = bind_panel_control(store, snapshot, source, selection, true)?;
        if !callable && !moment.offers_after_the_queue(&control.tool) {
            return Err(not_callable_reason(store, &snapshot.state, &control, &BTreeSet::new())?);
        }
        control
    } else {
        resolve_card_control(store, snapshot, source, selection)?
    };
    // A preview shows the player's own selection, never a measured value (see `prepare`).
    let shown_parameters = control.parameters.clone();
    let tool = control.tool.clone();
    let cost = decide_after_queue(&control, moment, &BTreeSet::new())?;
    let presentation = player_action_preview(store, &tool, &shown_parameters, snapshot, source, selection)?
        .unwrap_or_default();
    Ok((presentation, cost))
}

/// A list of at most 256 `{"source", "selection"}` objects, or a refusal.
pub(super) fn control_requests(given: &Json) -> Result<Vec<Json>, ActionError> {
    let request = |item: &Json| {
        item.as_object()
            .is_some_and(|map| map.len() == 2 && map.contains_key("source") && map.contains_key("selection"))
    };
    match given {
        Json::Array(items) if items.len() <= 256 && items.iter().all(request) => Ok(items.clone()),
        _ => Err(rejected("Player control check requests are invalid")),
    }
}

/// Each control's checks, without reserving actions, rolling dice or changing state. `requests` is
/// the value given; anything but a list of at most 256 `{"source", "selection"}` objects is
/// refused. A busy campaign, a campaign not in play, no open TURN or a pending choice answers every
/// request with that reason. `queued` is what the player already queued ahead, in the same shape.
pub async fn player_action_availability(
    store: &StoreHandle,
    campaign_id: &str,
    expected_revision: i64,
    requests: &Json,
    queued: &Json,
) -> Result<JsonMap, ActionError> {
    let (requests, queued) = (control_requests(requests)?, control_requests(queued)?);
    let _operation = store.operation()?;
    let busy = store.lanes().work.count(campaign_id) != 0;
    let campaign_id = campaign_id.to_owned();
    store
        .call(move |store| {
            Ok(availability_on(store, &campaign_id, expected_revision, &requests, &queued, busy))
        })
        .await?
        .map_err(ActionError::from)
}

/// Why no control can be used now, whichever it is: the GM is responding, the game isn't in play
/// (no open turn), a mechanics choice waits, or the Ruleset's decision scope says the decision
/// isn't the player's now (another creature's turn).
fn base_reason(
    store: &AuthorityStore,
    state: &sylvia_domain::authority::CampaignState,
    players_decision: bool,
    busy: bool,
) -> Result<Option<&'static str>, Failure> {
    Ok(if busy {
        Some("Sylvia is responding")
    } else if state.writer != WriterRole::Dm
        || state.lifecycle != sylvia_domain::authority::LifecycleState::Active
        || store.current_open_turn(&state.campaign_id)?.is_none()
    {
        Some("Gameplay is unavailable in this session")
    } else if store.pending_mechanics_action(&state.campaign_id)?.is_some() {
        Some("Resolve the pending mechanics choice first")
    } else if !players_decision {
        Some("Waiting for the Game Master")
    } else {
        None
    })
}

/// What every decision of one read is made with: the campaign, the Ruleset's decision scope, and
/// the player's view of the campaign, or why no control can be used now.
pub(super) struct Moment<'a> {
    pub(super) campaign: &'a sylvia_domain::authority::CampaignState,
    scope: Option<JsonMap>,
    seen: Result<Seen, &'static str>,
    /// The steps queued ahead of what is decided.
    queued: Option<Queued>,
}

impl<'a> Moment<'a> {
    pub(super) fn of(
        store: &AuthorityStore,
        campaign: &'a sylvia_domain::authority::CampaignState,
        busy: bool,
    ) -> Result<Self, Failure> {
        let scope = player_control_scope(store, campaign)?;
        let players_decision =
            scope.as_ref().is_none_or(|scope| scope.get("available") == Some(&Json::Bool(true)));
        let seen = match base_reason(store, campaign, players_decision, busy)? {
            Some(reason) => Err(reason),
            None => Ok(seen_of(campaign, true)?),
        };
        Ok(Self { campaign, scope, seen, queued: None })
    }

    /// The same moment with `steps` (`{"source", "selection"}` each) queued ahead.
    pub(super) fn after(
        mut self,
        store: &AuthorityStore,
        snapshot: &CampaignSnapshot,
        steps: &[Json],
    ) -> Result<Self, Failure> {
        if let (Ok(now), false) = (&self.seen, steps.is_empty()) {
            self.queued = Some(queued(store, snapshot, now, steps)?);
        }
        Ok(self)
    }

    /// Whether an answer has counted every step queued ahead of it, what each spends and gives.
    pub(super) fn counts_the_queue(&self) -> bool {
        self.queued.as_ref().is_none_or(Queued::counted)
    }

    /// Whether the steps queued ahead leave the game where the Ruleset has `tool` to use.
    pub(super) fn offers_after_the_queue(&self, tool: &super::content_reads::CatalogTool) -> bool {
        self.queued.as_ref().is_some_and(|queue| queue.offers(tool))
    }

    /// Why no control can be used now, if none can.
    pub(super) fn closed(&self) -> Option<&'static str> {
        self.seen.as_ref().err().copied()
    }

    /// What a character's turn gives it and what is left, before any queued step; the same while no
    /// control can be used.
    pub(super) fn turn_counts(
        &self,
        checker: &PlayerActionChecker,
        character: &str,
    ) -> Result<Vec<TurnCount>, Failure> {
        Ok(match &self.seen {
            Ok(seen) => checker.turn_counts(character, seen),
            Err(_) => checker.turn_counts(character, &seen_of(self.campaign, true)?),
        })
    }

    /// The scope's actor identities.
    pub(super) fn actors(&self) -> Vec<String> {
        self.scope
            .as_ref()
            .and_then(|scope| scope.get("actors")?.as_array())
            .into_iter()
            .flatten()
            .filter_map(|actor| actor.get("id").map(sylvia_domain::json_read::python_text))
            .collect()
    }
}

fn availability_on(
    store: &AuthorityStore,
    campaign_id: &str,
    expected_revision: i64,
    requests: &[Json],
    queued: &[Json],
    busy: bool,
) -> Result<JsonMap, Failure> {
    let action_ids: Vec<String> = requests
        .iter()
        .filter_map(|request| {
            let source = &request["source"];
            if control_kind(source) == Some(ControlKind::Panel) {
                return None;
            }
            source.get("action_id")?.as_str().map(str::to_owned)
        })
        .collect();
    let query = sylvia_store::snapshots::DisplayQuery {
        action_ids,
        ..sylvia_store::snapshots::DisplayQuery::default()
    };
    let display = store.display_snapshot(campaign_id, &query)?;
    if display.state.revision != expected_revision {
        return Err(DomainError::authority(
            "StaleRevision",
            "Player control checks expected an obsolete campaign revision",
        )
        .into());
    }
    // The resolvers read the state and the requested actions, which the display snapshot holds.
    let snapshot = CampaignSnapshot {
        state: display.state,
        actions: display.actions,
        events: display.events,
        mutations: Vec::new(),
        consequences: Vec::new(),
        turns: display.turns,
        continuity: display.continuity,
    };
    let moment = Moment::of(store, &snapshot.state, busy)?.after(store, &snapshot, queued)?;
    let mut results = Vec::new();
    for request in requests {
        let mut reason = moment.closed().map(str::to_owned);
        let mut presentation = JsonMap::new();
        let mut cost = Vec::new();
        let mut opens = false;
        if reason.is_none() {
            match check_one(
                store,
                &snapshot,
                &moment,
                expected_revision,
                request.as_object().expect("validated"),
            ) {
                Ok((shown, paid)) => (presentation, cost) = (shown, paid),
                Err(failure) => {
                    opens = answered_by_choices(&failure);
                    reason = Some(availability_reason(failure)?);
                }
            }
        }
        let mut result = JsonMap::new();
        result.insert("available".into(), reason.is_none().into());
        result.insert("reason".into(), reason.map_or(Json::Null, Json::from));
        // Only a refusal that names the card has one to open.
        if opens {
            result.insert("opens".into(), OPENS.into());
        }
        // Only a tool that declares a cost has one to show; a package without `spends` answers
        // as it always did.
        if let Some(cost) = ShownCost::of(cost) {
            result.insert("cost".into(), json!(cost));
        }
        // A key already present takes the presentation's value in place.
        for (key, value) in presentation {
            result.insert(key, value);
        }
        results.push(Json::Object(result));
    }
    let mut payload = JsonMap::new();
    payload.insert("campaign_id".into(), campaign_id.into());
    payload.insert("revision".into(), snapshot.state.revision.into());
    payload.insert("results".into(), Json::Array(results));
    Ok(owned_payload(&Json::Object(payload))?)
}
