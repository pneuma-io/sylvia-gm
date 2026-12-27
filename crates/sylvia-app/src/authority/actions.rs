//! Executing one Game Master tool action, the application half.
//!
//! A mechanic commits, fails, is refused by its Ruleset, or asks for a choice, which
//! [`resolve_mechanics_choice`] answers; its state and participant mutations are checked and
//! committed; a Campaign File update's continuity commands and a player action's origin commit
//! with it (`campaign_file` and `direct_actions`).
//!
//! Errors keep their classes for the MCP surface: what the action and its mechanic raise come
//! back as [`ActionError::Domain`], unchanged (a `MechanicsRejected` keeps its details, a
//! `RulesetPreconditionRejected` its safe reason), and what the store raises as
//! [`ActionError::Store`], whose coded refusals carry their class.

use crate::common::rejected_with;
use crate::package_mechanic::{ControlNames, RunNotes};
use crate::ruleset_check::panel_characters::{CHARACTER_ROOTS, CHOICE_ROOTS};
use sylvia_base::{CodedError, Json, JsonMap};
use sylvia_domain::authority::{
    canonical_payload_is_safe, mechanic_outcome_is_safe, validate_authority_identity, ActionCommand,
    ActionReceipt, ActionStatus, AwaitingChoiceReceipt, CampaignRecord, CampaignState, LifecycleState,
    MechanicContext, MechanicOutcome, MechanicsChoiceAnswer, MechanicsChoiceResolution, PackageLock,
    PackageLockEntry, Participant, PendingMechanicsAction, PlayerProjection, PlayerProjectionKind,
    ResolveMechanicsChoiceCommand, TurnStatus,
};
use sylvia_domain::json_read::same_value;
use sylvia_domain::DomainError;
use sylvia_store::actions::ChoiceEnd;
use sylvia_store::mechanics_choices::awaiting_receipt;
use sylvia_store::{AuthorityStore, StoreError, StoreHandle};

pub mod set_aside;

/// What an action answers: a receipt, or a choice it awaits.
#[derive(Debug, Clone, PartialEq)]
pub enum ActionExecution {
    Receipt(ActionReceipt),
    AwaitingChoice(AwaitingChoiceReceipt),
}

/// Why an action failed: the domain's own error unchanged, or a store failure.
#[derive(Debug)]
pub enum ActionError {
    /// What the action and its mechanic raise, in their class.
    Domain(DomainError),
    /// What the store raises; its coded refusals carry their class.
    Store(StoreError),
}

impl From<DomainError> for ActionError {
    fn from(error: DomainError) -> Self {
        Self::Domain(error)
    }
}

impl From<StoreError> for ActionError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl ActionError {
    /// The owner's reply for this error: its code, message and class. An unexpected failure is the
    /// owner's `internal_error`.
    pub fn into_coded(self) -> CodedError {
        match self {
            Self::Domain(error) => error.rejection().unwrap_or_else(|| {
                CodedError::new("internal_error", error.message()).with_error_type(error.python_class())
            }),
            Self::Store(error) => {
                error.rejection().unwrap_or_else(|| CodedError::new("internal_error", error.to_string()))
            }
        }
    }
}

fn refused<E: From<DomainError>>(error_type: &'static str, code: &str, message: &str) -> E {
    DomainError::Rejected {
        error_type,
        code: code.to_owned(),
        message: message.to_owned(),
        diagnostics: Vec::new(),
        mechanics: None,
    }
    .into()
}

fn locked_package(package_id: &str, lock: &PackageLock) -> Result<PackageLockEntry, DomainError> {
    lock.entries().iter().find(|entry| entry.package_id() == package_id).cloned().ok_or_else(|| {
        rejected_with::<DomainError>("Package tool is inactive or unavailable", "tool_unavailable")
    })
}

fn semantic_hash(command: &ActionCommand, parameters: &JsonMap, package: &PackageLockEntry) -> String {
    let mut payload = JsonMap::new();
    payload.insert("campaign_id".into(), command.campaign_id.as_str().into());
    payload.insert("action_id".into(), command.action_id.as_str().into());
    payload.insert("writer".into(), command.writer.as_str().into());
    payload.insert("expected_revision".into(), command.expected_revision.into());
    payload.insert("turn_id".into(), command.turn_id.as_str().into());
    payload.insert("package_id".into(), command.package_id.as_str().into());
    payload.insert("package_version".into(), package.version().into());
    payload.insert("package_sha256".into(), package.sha256().into());
    payload.insert("tool_name".into(), command.tool_name.as_str().into());
    payload.insert("parameters".into(), Json::Object(parameters.clone()));
    let encoded = sylvia_base::json::dumps(&Json::Object(payload), sylvia_base::json::Dump::CANONICAL);
    sylvia_base::hash::sha256_hex(encoded.as_bytes())
}

/// Whether the request is the one behind a saved action. An action that asked the player something
/// first is saved at the revision it was carried out on, which is later than the request's when notes
/// were saved in between; `request_at` is the request's hash at a given revision.
fn repeats(
    existing: &sylvia_store::actions::IdempotencyHit,
    hash: &str,
    requested: i64,
    request_at: &impl Fn(i64) -> String,
) -> bool {
    let carried_out = existing.receipt.resulting_revision - 1;
    existing.payload_hash == hash
        || (existing.asked_first
            && requested < carried_out
            && existing.payload_hash == request_at(carried_out))
}

fn admit(
    command: &ActionCommand,
    campaign: &CampaignRecord,
    turn_status: TurnStatus,
) -> Result<(), DomainError> {
    if campaign.lifecycle != LifecycleState::Active {
        return Err(rejected_with("Campaign lifecycle blocks mutation", "lifecycle_inactive"));
    }
    if campaign.writer != command.writer {
        return Err(refused("WrongWriter", "wrong_writer", "Command writer is not authoritative"));
    }
    if campaign.revision != command.expected_revision {
        return Err(refused("StaleRevision", "stale_revision", "Expected campaign revision is stale"));
    }
    if turn_status != TurnStatus::Open {
        return Err(rejected_with("TURN does not admit actions", "command_rejected"));
    }
    Ok(())
}

pub(super) fn participant_context(participant: &Participant) -> Json {
    let fields = participant.fields();
    let text = |value: &Option<String>| value.as_deref().map_or(Json::Null, Json::from);
    let mut payload = JsonMap::new();
    payload.insert("participant_id".into(), fields.participant_id.as_str().into());
    payload.insert("kind".into(), fields.kind.as_str().into());
    payload.insert("package_id".into(), fields.package_id.as_str().into());
    payload.insert("package_version".into(), fields.package_version.as_str().into());
    payload.insert("package_sha256".into(), text(&fields.package_sha256));
    payload.insert("schema_id".into(), text(&fields.schema_id));
    payload.insert("schema_sha256".into(), text(&fields.schema_sha256));
    payload.insert("validation_status".into(), fields.validation_status.as_str().into());
    payload.insert("adaptation_id".into(), text(&fields.adaptation_id));
    payload.insert("data".into(), Json::Object(fields.data.clone()));
    Json::Object(payload)
}

/// The names a control's own declarations read for a character, as the ruleset check reads them
/// (`rules_controls`): its participant record and its entity, and for a choice the campaign's
/// state and fight. `definitions` comes from the Ruleset itself, and `value` is a listed value.
pub(super) fn character_names(
    campaign: &CampaignState,
    package_id: &str,
    character: Option<&str>,
) -> ControlNames {
    let root = |key: &str| campaign.state.get(&format!("{package_id}.{key}")).cloned().unwrap_or(Json::Null);
    let [record, entity] = CHARACTER_ROOTS;
    let [state, combat, _, _] = CHOICE_ROOTS;
    let mut names = ControlNames::from([state, combat].map(|key| (key, root(key))));
    if let Some(character) = character {
        let participant = campaign.participants.iter().find(|item| item.participant_id() == character);
        names.insert(record, &participant.map_or(Json::Null, participant_context));
        names.insert(entity, root("entities").get(character).unwrap_or(&Json::Null));
    }
    names
}

/// The checks on a typed outcome: identities of the state mutations, participant mutations and
/// consequence kinds, and no authority-owned provenance. Each failure is the defect path's
/// message.
fn owned_outcome(outcome: &MechanicOutcome) -> Result<(), String> {
    for mutation in &outcome.mutations {
        validate_authority_identity(&mutation.namespace, "Mechanic mutation namespace", false)
            .map_err(|error| error.message().to_owned())?;
        validate_authority_identity(&mutation.key, "Mechanic mutation key", false)
            .map_err(|error| error.message().to_owned())?;
    }
    for mutation in &outcome.participant_mutations {
        validate_authority_identity(&mutation.participant_id, "Participant mutation identity", false)
            .map_err(|error| error.message().to_owned())?;
    }
    for consequence in &outcome.consequences {
        match consequence.get("kind") {
            None | Some(Json::Null) => {}
            Some(Json::String(kind))
                if kind == sylvia_domain::player_actions::PLAYER_ACTION_ORIGIN
                    || kind == "participant_updated" =>
            {
                return Err("Mechanic cannot declare authority-owned provenance".into());
            }
            Some(Json::String(kind)) => {
                validate_authority_identity(kind, "Mechanic consequence kind", false)
                    .map_err(|error| error.message().to_owned())?;
            }
            Some(_) => return Err("Mechanic consequence kind must be text".into()),
        }
    }
    Ok(())
}

fn safe_tool_failure_outcome() -> MechanicOutcome {
    let mut result = JsonMap::new();
    result.insert("status".into(), "failed".into());
    result.insert("code".into(), "tool_execution_failed".into());
    result.insert(
        "reason".into(),
        "The Ruleset could not complete this operation. Check its declared inputs; if they are valid, report a \
         Ruleset defect."
            .into(),
    );
    MechanicOutcome {
        result,
        mutations: Vec::new(),
        consequences: Vec::new(),
        choice: None,
        participant_mutations: Vec::new(),
    }
}

/// Why an action that declares `failed_values: refuse` was refused, for the player and the Game
/// Master; one that carries out the player's choices has words of its own. A kept diagnostic names the value.
const NOTHING_CHANGED: &str = "This rule couldn't be worked out, so nothing has changed.";

fn clipped(text: &str) -> String {
    text.chars().take(2000).collect()
}

/// One Game Master tool action through the campaign's work and owner lane. `owner_id` is this
/// owner's own identity, which the command must name.
pub async fn execute_action(
    store: &StoreHandle,
    owner_id: &str,
    command: &ActionCommand,
) -> Result<ActionExecution, ActionError> {
    let _operation = store.operation()?;
    let _work = super::common::campaign_work(store, &command.campaign_id).await?;
    execute_action_in_work(store, owner_id, command, &ExecuteOptions::default()).await
}

/// What only the owner's own operations pass to an action.
#[derive(Debug, Clone, Default)]
pub(crate) struct ExecuteOptions {
    /// The Campaign File notes a character update commits with it.
    pub(crate) campaign_file_commands: Vec<sylvia_domain::authority::CampaignContinuityCommand>,
    /// The action is a Campaign File update's bookkeeping.
    pub(crate) campaign_file_update: bool,
    /// The player control this action came from, kept with a choice it reserves and committed as the
    /// outcome's origin marker.
    pub(crate) player_action_origin: Option<JsonMap>,
}

/// The campaign's owner lane, reentrant on one task: an action sequence's execution already holds
/// the lane when it runs a step's direct action (`sylvia_store::reentry`), and then the lane is
/// not taken again.
async fn owner_lane(store: &StoreHandle, campaign_id: &str) -> Option<sylvia_store::lanes::LaneGuard> {
    if sylvia_store::reentry::holds_lane(campaign_id) {
        return None;
    }
    Some(store.lanes().owner.acquire(campaign_id).await)
}

/// An action, for a caller already holding the campaign's work (`execute_action`,
/// `update_campaign_file`).
pub(crate) async fn execute_action_in_work(
    store: &StoreHandle,
    owner_id: &str,
    command: &ActionCommand,
    options: &ExecuteOptions,
) -> Result<ActionExecution, ActionError> {
    // The identities, each a valid authority identity.
    let identities = [
        (&command.campaign_id, "Campaign identity"),
        (&command.action_id, "Action identity"),
        (&command.idempotency_key, "Idempotency identity"),
        (&command.owner_id, "Application owner identity"),
        (&command.turn_id, "TURN identity"),
        (&command.package_id, "Package identity"),
        (&command.tool_name, "Tool name"),
    ];
    let invalid = || {
        rejected_with::<DomainError>("Command authority identity is invalid", "invalid_authority_identity")
    };
    for (value, label) in identities {
        validate_authority_identity(value, label, false).map_err(|_| invalid())?;
    }
    if let Some(session) = &command.initiating_session_id {
        validate_authority_identity(session, "Initiating agent session identity", false)
            .map_err(|_| invalid())?;
    }
    let parameters = command.parameters.clone();
    if !canonical_payload_is_safe(&Json::Object(parameters.clone())) {
        return Err(rejected_with(
            "Tool parameters contain a reserved canonical channel",
            "unsafe_canonical_payload",
        ));
    }
    let _lane = owner_lane(store, &command.campaign_id).await;
    if command.owner_id != owner_id {
        return Err(refused(
            "WrongOwner",
            "wrong_owner",
            "Command owner does not hold this application authority",
        ));
    }
    let owned = command.clone();
    let basis = {
        let (campaign_id, turn_id) = (owned.campaign_id.clone(), owned.turn_id.clone());
        store.call(move |store| store.action_basis(&campaign_id, &turn_id)).await?
    };
    let package = locked_package(&command.package_id, &basis.package_lock)?;
    let hash = semantic_hash(command, &parameters, &package);
    // The replays and the pending choice, in order.
    let replay = {
        let (command, hash, package) = (owned.clone(), hash.clone(), package.clone());
        let request = command.clone();
        let request_at = move |revision: i64| {
            let command = ActionCommand { expected_revision: revision, ..request.clone() };
            semantic_hash(&command, &command.parameters, &package)
        };
        store
            .call(move |store| -> sylvia_store::StoreResult<Option<Result<ActionExecution, &'static str>>> {
                if let Some(existing) =
                    store.idempotency_hit(&command.campaign_id, &command.idempotency_key)?
                {
                    if !repeats(&existing, &hash, command.expected_revision, &request_at) {
                        return Ok(Some(Err("Idempotency key payload does not match")));
                    }
                    return Ok(Some(Ok(ActionExecution::Receipt(existing.receipt))));
                }
                if let Some((alias_hash, pending)) =
                    store.pending_mechanics_hit(&command.campaign_id, &command.idempotency_key)?
                {
                    if alias_hash != hash {
                        return Ok(Some(Err("Idempotency key payload does not match")));
                    }
                    return Ok(Some(Ok(ActionExecution::AwaitingChoice(awaiting_receipt(&pending)))));
                }
                if let Some(pending) = store.pending_mechanics_action(&command.campaign_id)? {
                    if pending.action_id == command.action_id && pending.payload_hash == hash {
                        return Ok(Some(Ok(ActionExecution::AwaitingChoice(awaiting_receipt(&pending)))));
                    }
                    return Err(StoreError::from(DomainError::Rejected {
                        error_type: "CommandRejected",
                        code: "mechanics_choice_pending".into(),
                        message: "Campaign is awaiting a mechanics choice".into(),
                        diagnostics: Vec::new(),
                        mechanics: None,
                    }));
                }
                if let Some(existing) = store.action_hit(&command.campaign_id, &command.action_id)? {
                    if !repeats(&existing, &hash, command.expected_revision, &request_at) {
                        return Ok(Some(Err("Action identity payload does not match")));
                    }
                    return store
                        .bind_transport_alias(
                            &command.campaign_id,
                            &command.action_id,
                            &command.idempotency_key,
                            &existing.payload_hash,
                        )
                        .map(|receipt| Some(Ok(ActionExecution::Receipt(receipt))));
                }
                Ok(None)
            })
            .await?
    };
    match replay {
        Some(Ok(execution)) => return Ok(execution),
        Some(Err(message)) => return Err(refused("IdempotencyConflict", "idempotency_conflict", message)),
        None => {}
    }
    // A campaign whose Ruleset queues starting choices admits only their event first.
    if let Some(boundary) =
        super::turn_reads::campaign_preparation_boundary(store, &command.campaign_id).await?
    {
        if let Some(preparation) = &boundary.preparation {
            let text = |key: &str| preparation.get(key).cloned().unwrap_or(Json::Null);
            let actor_parameter = sylvia_domain::json_read::python_text(&text("actor_parameter"));
            let actor = parameters.get(&actor_parameter).and_then(Json::as_str);
            // Each character's events are in order; whose come first is the player's to say.
            let normal_event = same_value(&Json::from(command.package_id.as_str()), &text("package_id"))
                && same_value(&Json::from(command.tool_name.as_str()), &text("intent"))
                && boundary.eligible_actors.iter().any(|waiting| Some(&*waiting.actor_id) == actor);
            // A Campaign File review that changes nothing is not play.
            let unchanged_review = options.campaign_file_update && options.campaign_file_commands.is_empty();
            if !normal_event && !unchanged_review {
                return Err(rejected_with(
                    "Complete the queued starting character choices before play.",
                    "campaign_preparation_pending",
                ));
            }
        }
    }
    admit(command, &basis.campaign, basis.turn_status)?;
    let decided = {
        let (command, hash, package, basis, parameters) =
            (owned.clone(), hash.clone(), package.clone(), basis, parameters);
        let (handle, origin) = (store.clone(), options.player_action_origin.clone());
        store
            .call(move |store| {
                Ok(execute_on(
                    store,
                    handle.narration(),
                    &command,
                    &hash,
                    &package,
                    &basis,
                    parameters,
                    origin.as_ref(),
                ))
            })
            .await?
    };
    let commit = match decided {
        Ok(Decided::Awaiting(receipt)) => return Ok(ActionExecution::AwaitingChoice(receipt)),
        Ok(Decided::Commit(commit)) => commit,
        Err(ExecuteFailure::Domain(error)) => return Err(error.into()),
        Err(ExecuteFailure::Store(error)) => return Err(error.into()),
    };
    let mut commit = commit;
    commit.campaign_file_commands.clone_from(&options.campaign_file_commands);
    let receipt = store.call(move |store| store.commit_action(&commit)).await?;
    Ok(ActionExecution::Receipt(receipt))
}

/// The work a resolution holds: a player action's direct work, or ordinary campaign work.
enum Work {
    #[expect(dead_code, reason = "held for its drop")]
    Direct(sylvia_store::work::DirectActionGuard),
    #[expect(dead_code, reason = "held for its drop")]
    Campaign(sylvia_store::work::CampaignWorkGuard),
}

/// What running the mechanic decided: a choice to await, or the commit to make.
enum Decided {
    Awaiting(AwaitingChoiceReceipt),
    Commit(Box<sylvia_store::actions::CommitAction>),
}

/// A failure inside the store call that runs the mechanic.
enum ExecuteFailure {
    Domain(DomainError),
    Store(StoreError),
}

impl From<StoreError> for ExecuteFailure {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<DomainError> for ExecuteFailure {
    fn from(error: DomainError) -> Self {
        Self::Domain(error)
    }
}

/// The package's built tool, if its capability is the package's and its declaration admits this
/// campaign now.
fn admitted_tool(
    store: &AuthorityStore,
    command: &ActionCommand,
    package: &PackageLockEntry,
    basis: &sylvia_store::action_execution::ActionBasis,
) -> Result<super::content_reads::CatalogTool, ExecuteFailure> {
    let unavailable = || rejected_with("Package tool is inactive or unavailable", "tool_unavailable");
    let declaration = store.declared_package_tool(
        package.package_id(),
        package.version(),
        package.sha256(),
        &command.tool_name,
    )?;
    let tool = match &declaration {
        Some(declaration) => super::content_reads::package_tool(store, package, declaration)?,
        None => None,
    };
    let (Some(tool), Some(declaration)) = (tool, declaration) else { return Err(unavailable()) };
    let capabilities: Vec<String> = package.capabilities().to_vec();
    if !capabilities.contains(&tool.capability)
        || !crate::package_library::declaration_admitted(
            &declaration,
            &basis.state,
            basis.turn_status.as_str(),
            basis.campaign.writer.as_str(),
            &capabilities,
        )
    {
        return Err(unavailable());
    }
    Ok(tool)
}

/// The facts the Ruleset measures, filled before the inputs are checked, and the facts
/// it measured. A measuring refusal is the action's; any other measuring failure leaves the
/// parameters as sent, for the input checks to judge.
fn measured_inputs(
    tool: &super::content_reads::CatalogTool,
    command: &ActionCommand,
    basis: &sylvia_store::action_execution::ActionBasis,
    parameters: &JsonMap,
) -> Result<(JsonMap, Vec<Json>), ExecuteFailure> {
    let participants: JsonMap = basis
        .participants
        .iter()
        .map(|participant| (participant.fields().participant_id.clone(), participant_context(participant)))
        .collect();
    let measuring = MechanicContext {
        campaign_id: command.campaign_id.clone(),
        campaign_revision: basis.campaign.revision,
        turn_id: command.turn_id.clone(),
        action_id: command.action_id.clone(),
        state: basis.state.clone(),
        parameters: parameters.clone(),
        participants,
        choice_resolution: None,
        by_player: false,
    };
    match crate::action_guarantees::measure_facts(&tool.execute, &tool.input_schema, &measuring) {
        Ok(measured) => Ok(measured),
        Err(crate::package_mechanic::MechanicFailure::Rejected(error)) => Err(error.into()),
        Err(_) => Ok((parameters.clone(), Vec::new())),
    }
}

/// The admission, the parameter checks, the mechanic and its outcome checks, on the store thread,
/// with the tool's pending projection held for the run.
#[expect(
    clippy::too_many_arguments,
    reason = "takes each input separately; not yet grouped into a parameter struct"
)]
fn execute_on(
    store: &AuthorityStore,
    narration: &sylvia_store::narration::NarrationState,
    command: &ActionCommand,
    hash: &str,
    package: &PackageLockEntry,
    basis: &sylvia_store::action_execution::ActionBasis,
    parameters: JsonMap,
    player_action_origin: Option<&JsonMap>,
) -> Result<Decided, ExecuteFailure> {
    let tool = admitted_tool(store, command, package, basis)?;
    // The saved action keeps the parameters its caller sent: its payload hash, the idempotency
    // record and the `tool_call` event cover them, and the startup check recomputes the hash from
    // them. The checks and the mechanic run on the measured ones (`derived_facts` in the result).
    let declared = parameters;
    let (parameters, derived_facts) = measured_inputs(&tool, command, basis, &declared)?;
    // A refusal after measuring says what was measured, so the GM can see the value that decided
    // it ("measured 30 ft; you gave 5").
    let measured = |error: DomainError| ExecuteFailure::from(error.with_derived_facts(&derived_facts));
    sylvia_domain::schema_admission::validate_parameters(&parameters, &tool.input_schema)
        .map_err(measured)?;
    let participant_ids: Vec<&str> =
        basis.participants.iter().map(|participant| participant.fields().participant_id.as_str()).collect();
    sylvia_domain::schema_admission::validate_references(&parameters, &tool.input_schema, &participant_ids)
        .map_err(measured)?;
    let participants: JsonMap = basis
        .participants
        .iter()
        .map(|participant| (participant.fields().participant_id.clone(), participant_context(participant)))
        .collect();
    let context = MechanicContext {
        campaign_id: command.campaign_id.clone(),
        campaign_revision: basis.campaign.revision,
        turn_id: command.turn_id.clone(),
        action_id: command.action_id.clone(),
        state: basis.state.clone(),
        parameters: parameters.clone(),
        participants,
        choice_resolution: None,
        by_player: player_action_origin.is_some(),
    };
    let key = (command.campaign_id.clone(), command.action_id.clone());
    let mut pending_payload = JsonMap::new();
    pending_payload.insert("package_id".into(), command.package_id.as_str().into());
    pending_payload.insert("package_version".into(), package.version().into());
    pending_payload.insert("package_sha256".into(), package.sha256().into());
    pending_payload.insert("tool_name".into(), command.tool_name.as_str().into());
    pending_payload.insert("parameters".into(), Json::Object(parameters.clone()));
    let projection = PlayerProjection {
        kind: PlayerProjectionKind::PendingTool,
        sequence: None,
        text: None,
        safe_payload: pending_payload,
        collapsed_by_default: true,
        provisional: true,
        action_id: Some(command.action_id.clone()),
        attempt_id: None,
    };
    narration.with(|inner| {
        inner.pending_tools.retain(|(known, _)| *known != key);
        inner.pending_tools.push((key.clone(), projection));
    });
    let mut notes = RunNotes::default();
    let outcome = run_mechanic(store, narration, command, package, &tool, &context, &mut notes);
    narration.with(|inner| inner.pending_tools.retain(|(known, _)| *known != key));
    let (mut outcome, status) = outcome.map_err(|failure| match failure {
        ExecuteFailure::Domain(error) => measured(error),
        other => other,
    })?;
    if !derived_facts.is_empty() && status == ActionStatus::Committed {
        outcome.result.insert("derived_facts".into(), Json::Array(derived_facts));
    }
    if let Some(choice) = &outcome.choice {
        let pending =
            store.reserve_mechanics_choice(&sylvia_store::mechanics_choices::ChoiceReservation {
                campaign_id: &command.campaign_id,
                action_id: &command.action_id,
                idempotency_key: &command.idempotency_key,
                payload_hash: hash,
                expected_revision: command.expected_revision,
                writer: command.writer,
                turn_id: &command.turn_id,
                package_id: &command.package_id,
                package_version: package.version(),
                package_sha256: package.sha256(),
                tool_name: &command.tool_name,
                parameters: &declared,
                initiating_session_id: command.initiating_session_id.as_deref(),
                choice,
                player_action_origin,
                after_roll: !notes.rolled.is_empty(),
            })?;
        return Ok(Decided::Awaiting(awaiting_receipt(&pending)));
    }
    Ok(Decided::Commit(Box::new(sylvia_store::actions::CommitAction {
        campaign_id: command.campaign_id.clone(),
        action_id: command.action_id.clone(),
        idempotency_key: command.idempotency_key.clone(),
        payload_hash: hash.to_owned(),
        expected_revision: command.expected_revision,
        writer: command.writer,
        turn_id: command.turn_id.clone(),
        package_id: command.package_id.clone(),
        package_version: package.version().to_owned(),
        package_sha256: package.sha256().to_owned(),
        tool_name: command.tool_name.clone(),
        parameters: declared,
        // The origin marker, on the safe failure too.
        outcome: crate::player_actions::retain_player_action_origin(outcome, player_action_origin),
        status,
        choice_resolution: None,
        campaign_file_commands: Vec::new(),
    })))
}

/// A failure the call's own inputs or the campaign's saved state caused, as the refusal the GM can
/// act on instead of a Ruleset defect: a state the Ruleset reads that this campaign never saved; a
/// spatial query refusing a value at `$.<input>`, an input the call gave, or at a path inside the
/// one input that holds it; or a saved mapping that lacks the key an input named. Anything else,
/// or a reason that isn't model-safe, stays a defect.
fn input_refusal(message: &str, cause: Option<&str>, command: &ActionCommand) -> Option<DomainError> {
    let parameters = &command.parameters;
    let quoted = |text: &str, after: &str| -> Option<String> {
        let rest = &text[text.find(after)? + after.len()..];
        Some(rest[..rest.find('\'')?].to_owned())
    };
    let reason = if let Some(path) = quoted(message, "Runtime state-bound parameter '") {
        format!("This campaign has no saved {path}, which this action needs.")
    } else {
        let cause = cause?;
        let innermost = cause.rsplit("failed: ").next().unwrap_or(cause).trim_end_matches(['"', ')']);
        if let Some(at) = innermost.rfind(" at $.") {
            let path: String = innermost[at + 6..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '[' | ']'))
                .collect();
            let problem = innermost[..at].trim_end_matches('.');
            let input: String = path.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            if parameters.contains_key(&input) {
                format!("Input '{input}' is refused: {problem}.")
            } else {
                let (input, place) = holder(command, &path)?;
                format!("Input '{input}' is refused at {place}: {problem}.")
            }
        } else {
            let key = quoted(innermost, "Mapping key '")?;
            let field = quoted(innermost, "for field '")?;
            let input = parameters.iter().find(|(_, value)| value.as_str() == Some(key.as_str()))?.0;
            format!("Input '{input}' names '{key}', which {field} doesn't have.")
        }
    };
    DomainError::ruleset_precondition_rejected(&reason, &[]).ok()
}

/// The one input holding a value at `path` (`map.id`, `entities[0].position`), itself or as an item
/// of a list, as the input's name and the full path: a spatial query reports a path inside the
/// scene it was given, and a scene comes from an input such as `combat_scenes`. `None` when no
/// input, or more than one, holds the path.
fn holder(command: &ActionCommand, path: &str) -> Option<(String, String)> {
    let at = |mut value: &Json| -> Option<()> {
        for segment in path.split('.') {
            let (key, index) = match segment.split_once('[') {
                Some((key, rest)) => (key, Some(rest.trim_end_matches(']').parse::<usize>().ok()?)),
                None => (segment, None),
            };
            value = value.get(key)?;
            if let Some(index) = index {
                value = value.get(index)?;
            }
        }
        Some(())
    };
    let mut found = Vec::new();
    for (name, value) in &command.parameters {
        if at(value).is_some() {
            found.push((name.clone(), format!("{name}.{path}")));
        }
        for (index, item) in value.as_array().into_iter().flatten().enumerate() {
            if at(item).is_some() {
                found.push((name.clone(), format!("{name}[{index}].{path}")));
            }
        }
    }
    match found.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    }
}

/// Keeps the private record of a run that failed in the rules themselves: a diagnostic for each value they
/// couldn't work out, or the failure in the admin audit. A refusal is no mistake.
fn keep_mistake(
    narration: &sylvia_store::narration::NarrationState,
    package_id: &str,
    tool_name: &str,
    failure: crate::package_mechanic::MechanicFailure,
) -> sylvia_store::StoreResult<()> {
    use crate::package_mechanic::{not_worked_out, MechanicFailure};
    match failure {
        MechanicFailure::NotWorkedOut(values) => {
            for failed in values {
                narration.record_mechanics_diagnostic(not_worked_out(failed, true));
            }
            Ok(())
        }
        MechanicFailure::Failed { message, cause, .. } => {
            let mut audit = JsonMap::new();
            audit.insert("kind".into(), "ruleset_execution_defect".into());
            audit.insert("package_id".into(), package_id.into());
            audit.insert("tool_name".into(), tool_name.into());
            audit.insert("error".into(), clipped(&message).into());
            audit.insert("cause".into(), cause.map_or(Json::Null, |cause| clipped(&cause).into()));
            narration.record_admin_full_audit(Json::Object(audit))
        }
        MechanicFailure::Rejected(_) => Ok(()),
    }
}

/// The mechanic run: a `RulesetPreconditionRejected` is raised, and so is a refusal for a value that
/// couldn't be worked out, with a kept diagnostic for each; any other failure, an unsafe
/// outcome or one that writes outside the package's state is a Ruleset defect, recorded in the
/// admin audit, and commits the safe failure outcome. One that ran out on its way leaves a kept
/// diagnostic, whatever comes of it.
fn run_mechanic(
    store: &AuthorityStore,
    narration: &sylvia_store::narration::NarrationState,
    command: &ActionCommand,
    package: &PackageLockEntry,
    tool: &super::content_reads::CatalogTool,
    context: &MechanicContext,
    notes: &mut RunNotes,
) -> Result<(MechanicOutcome, ActionStatus), ExecuteFailure> {
    use crate::package_mechanic::MechanicFailure;
    let defect =
        |error: String, cause: Option<String>| -> Result<(MechanicOutcome, ActionStatus), ExecuteFailure> {
            let mistake = MechanicFailure::package_runtime(&error, cause);
            keep_mistake(narration, &command.package_id, &command.tool_name, mistake)?;
            Ok((safe_tool_failure_outcome(), ActionStatus::Failed))
        };
    let ran = tool.execute.execute_noting(context, notes);
    notes.keep_ran_out(narration, &command.package_id, &command.tool_name);
    let outcome = match ran {
        Ok(outcome) => outcome,
        Err(MechanicFailure::Rejected(error)) => return Err(error.into()),
        Err(MechanicFailure::NotWorkedOut(failed)) => {
            let mistake = MechanicFailure::NotWorkedOut(failed);
            keep_mistake(narration, &command.package_id, &command.tool_name, mistake)?;
            let reason = tool.execute.mistaken().unwrap_or(NOTHING_CHANGED);
            return Err(DomainError::ruleset_precondition_rejected(reason, &[])?.into());
        }
        Err(MechanicFailure::Failed { message, cause, .. }) => {
            if let Some(refusal) = input_refusal(&message, cause.as_deref(), command) {
                return Err(refusal.into());
            }
            return defect(message, cause);
        }
    };
    if let Err(message) = owned_outcome(&outcome) {
        return defect(message, None);
    }
    if !mechanic_outcome_is_safe(&outcome) {
        return defect("Mechanic outcome is not canonical-safe".into(), None);
    }
    match store.mechanic_mutations_are_owned(
        &command.campaign_id,
        &command.package_id,
        package.version(),
        package.sha256(),
        &outcome,
    ) {
        Ok(true) => Ok((outcome, ActionStatus::Committed)),
        Ok(false) => defect("Mechanic outcome violates state ownership".into(), None),
        // A store failure here is a defect too, with its text.
        Err(error) => defect(error.to_string(), None),
    }
}

/// One answer to the campaign's pending mechanics choice. The action resumes with the answer; it
/// either asks its next choice (saved with the answer) or commits with every answer it took. A
/// choice a player action is waiting on runs under the direct-action work, refused while other
/// campaign work runs, and commits with the player action's origin.
pub async fn resolve_mechanics_choice(
    store: &StoreHandle,
    owner_id: &str,
    command: &ResolveMechanicsChoiceCommand,
) -> Result<ActionExecution, ActionError> {
    let _operation = store.operation()?;
    let _work = choice_work(store, &command.campaign_id).await?;
    let invalid =
        || rejected_with("Mechanics choice authority identity is invalid", "invalid_authority_identity");
    if !(0..64).contains(&command.choice_sequence) {
        return Err(invalid());
    }
    let identities = [
        (&command.campaign_id, "Campaign identity"),
        (&command.action_id, "Action identity"),
        (&command.resolution_id, "Mechanics choice resolution identity"),
        (&command.owner_id, "Application owner identity"),
        (&command.choice_id, "Mechanics choice identity"),
        (&command.option_id, "Mechanics choice option identity"),
    ];
    for (value, label) in identities {
        validate_authority_identity(value, label, false).map_err(|_| invalid())?;
    }
    if let Some(session) = &command.session_id {
        validate_authority_identity(session, "Agent session identity", false).map_err(|_| invalid())?;
    }
    let _lane = owner_lane(store, &command.campaign_id).await;
    if command.owner_id != owner_id {
        return Err(refused(
            "WrongOwner",
            "wrong_owner",
            "Command owner does not hold this application authority",
        ));
    }
    let owned = command.clone();
    let replay = store
        .call(move |store| {
            store.mechanics_choice_resolution_receipt(&sylvia_store::mechanics_choices::ResolutionIdentity {
                campaign_id: &owned.campaign_id,
                resolution_id: &owned.resolution_id,
                action_id: &owned.action_id,
                choice_id: &owned.choice_id,
                option_id: &owned.option_id,
                session_id: owned.session_id.as_deref(),
                choice_sequence: owned.choice_sequence,
            })
        })
        .await?;
    match replay {
        Some(sylvia_store::mechanics_choices::ResolutionReplay::Receipt(receipt)) => {
            super::direct_actions::append_references(store, command.session_id.as_deref(), &receipt).await?;
            return Ok(ActionExecution::Receipt(receipt));
        }
        Some(sylvia_store::mechanics_choices::ResolutionReplay::AwaitingChoice(receipt)) => {
            return Ok(ActionExecution::AwaitingChoice(receipt))
        }
        None => {}
    }
    let campaign_id = command.campaign_id.clone();
    let pending = store.call(move |store| store.pending_mechanics_action(&campaign_id)).await?;
    let Some(pending) = pending.filter(|pending| pending.action_id == command.action_id) else {
        return Err(rejected_with(
            "Mechanics choice reservation is unavailable",
            "mechanics_choice_unavailable",
        ));
    };
    if pending.basis_revision != command.expected_revision
        || pending.prior_answers.len() as i64 != command.choice_sequence
        || pending.choice.choice_id != command.choice_id
        || !pending.choice.options.iter().any(|option| option.option_id == command.option_id)
        || pending.initiating_session_id != command.session_id
    {
        return Err(refused(
            "IdempotencyConflict",
            "idempotency_conflict",
            "Mechanics choice resolution does not match its reservation",
        ));
    }
    let basis = {
        let (campaign_id, turn_id) = (pending.campaign_id.clone(), pending.turn_id.clone());
        store.call(move |store| store.action_basis(&campaign_id, &turn_id)).await?
    };
    let fits = {
        let (pending, revision) = (pending.clone(), basis.campaign.revision);
        store.call(move |store| store.question_still_fits(&pending, revision)).await?
    };
    let package = locked_package(&pending.package_id, &basis.package_lock)?;
    if !fits
        || package.version() != pending.package_version
        || package.sha256() != pending.package_sha256
        || basis.campaign.writer != pending.writer
    {
        return Err(refused("StaleRevision", "stale_revision", QUESTION_OUT_OF_DATE));
    }
    let synthetic = continued(&pending, &command.owner_id, basis.campaign.revision);
    admit(&synthetic, &basis.campaign, basis.turn_status)?;
    let resolution = MechanicsChoiceResolution {
        choice_id: command.choice_id.clone(),
        option_id: command.option_id.clone(),
        expected_request: pending.choice.clone(),
        prior_answers: pending.prior_answers.clone(),
    };
    let decided = {
        let (pending, command, basis, package, resolution) =
            (pending.clone(), command.clone(), basis, package.clone(), resolution.clone());
        let (synthetic, handle) = (synthetic.clone(), store.clone());
        store
            .call(move |store| {
                let mut notes = RunNotes::default();
                let decided = resolve_on(
                    store, &pending, &command, &synthetic, &basis, &package, resolution, None, &mut notes,
                );
                notes.keep_ran_out(handle.narration(), &pending.package_id, &pending.tool_name);
                if let Some(mistake) = notes.mistake {
                    keep_mistake(handle.narration(), &pending.package_id, &pending.tool_name, mistake)?;
                }
                Ok(decided)
            })
            .await?
    };
    match decided {
        Ok(Decided::Awaiting(receipt)) => Ok(ActionExecution::AwaitingChoice(receipt)),
        Ok(Decided::Commit(commit)) => {
            let receipt = store.call(move |store| store.commit_action(&commit)).await?;
            // The resumed mechanic's call and result join the story of the session that asked, as a
            // direct action's do: a turn that stopped for the choice has already ended.
            super::direct_actions::append_references(store, command.session_id.as_deref(), &receipt).await?;
            Ok(ActionExecution::Receipt(receipt))
        }
        Err(ExecuteFailure::Domain(error)) => Err(error.into()),
        Err(ExecuteFailure::Store(error)) => Err(error.into()),
    }
}

/// The campaign work ending a question runs under: a player action's question is refused while
/// other campaign work runs.
async fn choice_work(store: &StoreHandle, campaign_id: &str) -> Result<Work, ActionError> {
    let campaign = campaign_id.to_owned();
    let pending = store.call(move |store| store.pending_mechanics_action(&campaign)).await?;
    if pending.is_none_or(|pending| pending.player_action_origin.is_none()) {
        return Ok(Work::Campaign(super::common::campaign_work(store, campaign_id).await?));
    }
    let direct = store
        .lanes()
        .work
        .begin_direct_action(campaign_id, || {
            let campaign_id = campaign_id.to_owned();
            async move { store.call(move |store| store.campaign_lifecycle(&campaign_id)).await }
        })
        .await?;
    Ok(Work::Direct(direct))
}

/// The pending action, as its command goes on once its question ends, at the campaign's revision
/// now. Notes may have been saved since it asked.
fn continued(pending: &PendingMechanicsAction, owner_id: &str, revision: i64) -> ActionCommand {
    ActionCommand {
        campaign_id: pending.campaign_id.clone(),
        action_id: pending.action_id.clone(),
        idempotency_key: "pending-choice-resolution".into(),
        owner_id: owner_id.to_owned(),
        writer: pending.writer,
        expected_revision: revision,
        turn_id: pending.turn_id.clone(),
        package_id: pending.package_id.clone(),
        tool_name: pending.tool_name.clone(),
        parameters: pending.parameters.clone(),
        initiating_session_id: pending.initiating_session_id.clone(),
    }
}

/// What the player reads after "Your choice was not applied: " when no rule gave a reason.
const CHOICE_NOT_CARRIED_OUT: &str =
    "Sylvia could not carry it out, so nothing changed and the choice is still open";

/// The same, once something other than a note was saved since the question was asked.
const QUESTION_OUT_OF_DATE: &str =
    "The game has changed since this question was asked, so no answer fits it any \
     more. Set the question aside to go on";

/// The same, when the rules come to a different question than the one on the card.
const QUESTION_CHANGED: &str =
    "The rules no longer ask this question the same way, so no answer fits it any more. \
     Nothing changed. Set the question aside to go on";

/// The pending action's tool and what it runs on, with `resolution` as the answers it gets.
struct Resumed {
    tool: super::content_reads::CatalogTool,
    context: MechanicContext,
    derived_facts: Vec<Json>,
}

fn resumed_on(
    store: &AuthorityStore,
    pending: &PendingMechanicsAction,
    synthetic: &ActionCommand,
    basis: &sylvia_store::action_execution::ActionBasis,
    package: &PackageLockEntry,
    resolution: Option<MechanicsChoiceResolution>,
) -> Result<Resumed, ExecuteFailure> {
    let tool = admitted_tool(store, synthetic, package, basis)?;
    // The reservation keeps the parameters as sent; no game state has changed since it was made, so
    // measuring again gives the facts the action began with.
    let (parameters, derived_facts) = measured_inputs(&tool, synthetic, basis, &pending.parameters)?;
    let measured = |error: DomainError| ExecuteFailure::from(error.with_derived_facts(&derived_facts));
    sylvia_domain::schema_admission::validate_parameters(&parameters, &tool.input_schema)
        .map_err(measured)?;
    let participant_ids: Vec<&str> =
        basis.participants.iter().map(|participant| participant.fields().participant_id.as_str()).collect();
    sylvia_domain::schema_admission::validate_references(&parameters, &tool.input_schema, &participant_ids)
        .map_err(measured)?;
    let context = MechanicContext {
        campaign_id: pending.campaign_id.clone(),
        campaign_revision: basis.campaign.revision,
        turn_id: pending.turn_id.clone(),
        action_id: pending.action_id.clone(),
        state: basis.state.clone(),
        parameters,
        participants: basis
            .participants
            .iter()
            .map(|participant| {
                (participant.fields().participant_id.clone(), participant_context(participant))
            })
            .collect(),
        choice_resolution: resolution,
        by_player: pending.player_action_origin.is_some(),
    };
    Ok(Resumed { tool, context, derived_facts })
}

/// Every answer the action has had, and none to its open question: carried out with these, it stops
/// at that question again.
fn earlier_answers(pending: &PendingMechanicsAction) -> Option<MechanicsChoiceResolution> {
    pending.prior_answers.split_last().map(|(last, before)| MechanicsChoiceResolution {
        choice_id: last.request.choice_id.clone(),
        option_id: last.option_id.clone(),
        expected_request: last.request.clone(),
        prior_answers: before.to_vec(),
    })
}

/// The resumed mechanic on the store thread: any failure leaves the reservation in place.
/// `set_aside` is the saved record of an offer the player set aside, whose own "no" is then the
/// option in `command`.
#[expect(clippy::too_many_arguments, reason = "the pending action and what its owner read for it")]
fn resolve_on(
    store: &AuthorityStore,
    pending: &PendingMechanicsAction,
    command: &ResolveMechanicsChoiceCommand,
    synthetic: &ActionCommand,
    basis: &sylvia_store::action_execution::ActionBasis,
    package: &PackageLockEntry,
    resolution: MechanicsChoiceResolution,
    set_aside: Option<JsonMap>,
    notes: &mut RunNotes,
) -> Result<Decided, ExecuteFailure> {
    Ok(match answered_on(store, pending, command, synthetic, basis, package, resolution, set_aside, notes)? {
        Answered::Asks { answer, next, after_roll } => {
            Decided::Awaiting(store.advance_mechanics_choice(pending, &answer, &next, after_roll)?)
        }
        Answered::Settles(commit) => Decided::Commit(commit),
    })
}

/// What an answer leads to, with nothing saved yet.
enum Answered {
    /// The action's next question. `after_roll`: it has rolled dice by then.
    Asks {
        answer: Box<MechanicsChoiceAnswer>,
        next: Box<sylvia_domain::authority::MechanicsChoiceRequest>,
        after_roll: bool,
    },
    Settles(Box<sylvia_store::actions::CommitAction>),
}

/// [`resolve_on`]'s answer carried out in memory; its arguments are the same.
#[expect(clippy::too_many_arguments, reason = "the pending action and what its owner read for it")]
fn answered_on(
    store: &AuthorityStore,
    pending: &PendingMechanicsAction,
    command: &ResolveMechanicsChoiceCommand,
    synthetic: &ActionCommand,
    basis: &sylvia_store::action_execution::ActionBasis,
    package: &PackageLockEntry,
    resolution: MechanicsChoiceResolution,
    set_aside: Option<JsonMap>,
    notes: &mut RunNotes,
) -> Result<Answered, ExecuteFailure> {
    let Resumed { tool, context, derived_facts } =
        resumed_on(store, pending, synthetic, basis, package, Some(resolution.clone()))?;
    use crate::package_mechanic::MechanicFailure;
    let refused_as =
        |reason: &str| ExecuteFailure::Domain(rejected_with(reason, "mechanics_choice_resolution_failed"));
    let failed = || refused_as(CHOICE_NOT_CARRIED_OUT);
    let mut outcome = match tool.execute.execute_noting(&context, notes) {
        Ok(outcome) => outcome,
        // The Ruleset's own reason, where it gave one; the page ends the sentence.
        Err(MechanicFailure::Rejected(error)) => {
            let reason = error.mechanics().and_then(|details| details.refusal_reasons.first());
            return Err(reason.map_or_else(failed, |reason| refused_as(reason.trim_end_matches('.'))));
        }
        Err(failure @ (MechanicFailure::NotWorkedOut(_) | MechanicFailure::Failed { .. })) => {
            notes.mistake = Some(failure);
            let before = MechanicContext { choice_resolution: earlier_answers(pending), ..context };
            let asked_again = tool.execute.dice_before(&before, &pending.choice).is_some();
            return Err(if asked_again { failed() } else { refused_as(QUESTION_CHANGED) });
        }
    };
    if owned_outcome(&outcome).is_err() || !mechanic_outcome_is_safe(&outcome) {
        return Err(failed());
    }
    match store.mechanic_mutations_are_owned(
        &pending.campaign_id,
        &pending.package_id,
        &pending.package_version,
        &pending.package_sha256,
        &outcome,
    ) {
        Ok(true) => {}
        Ok(false) | Err(_) => return Err(failed()),
    }
    if let Some(next) = outcome.choice.take() {
        let answer = MechanicsChoiceAnswer {
            resolution_id: command.resolution_id.clone(),
            request: pending.choice.clone(),
            option_id: command.option_id.clone(),
            session_id: command.session_id.clone(),
            set_aside: set_aside.is_some(),
        };
        return Ok(Answered::Asks {
            answer: Box::new(answer),
            next: Box::new(next),
            after_roll: !notes.rolled.is_empty(),
        });
    }
    // The pending choice's own origin, or the answer's.
    let origin = match &pending.player_action_origin {
        Some(origin) => Some(origin.clone()),
        None if set_aside.is_none() || answers_preparation(store, pending)? => {
            answer_origin(pending, command)?
        }
        None => None,
    };
    let mut outcome = crate::player_actions::retain_player_action_origin(outcome, origin.as_ref());
    if !derived_facts.is_empty() {
        outcome.result.insert("derived_facts".into(), Json::Array(derived_facts));
    }
    Ok(Answered::Settles(Box::new(sylvia_store::actions::CommitAction {
        campaign_id: pending.campaign_id.clone(),
        action_id: pending.action_id.clone(),
        idempotency_key: "pending-choice-resolution".into(),
        payload_hash: pending.payload_hash.clone(),
        expected_revision: synthetic.expected_revision,
        writer: pending.writer,
        turn_id: pending.turn_id.clone(),
        package_id: pending.package_id.clone(),
        package_version: pending.package_version.clone(),
        package_sha256: pending.package_sha256.clone(),
        tool_name: pending.tool_name.clone(),
        parameters: pending.parameters.clone(),
        outcome,
        status: ActionStatus::Committed,
        choice_resolution: Some(sylvia_store::actions::ChoiceCommit {
            resolution_id: command.resolution_id.clone(),
            end: match set_aside {
                None => ChoiceEnd::Answered(resolution),
                Some(record) => ChoiceEnd::Declined { resolution, record },
            },
            session_id: command.session_id.clone(),
        }),
        campaign_file_commands: Vec::new(),
    })))
}

/// Whether the open question is the one a fight's preparation asks.
fn answers_preparation(
    store: &AuthorityStore,
    pending: &PendingMechanicsAction,
) -> Result<bool, ExecuteFailure> {
    let boundary = super::turn_reads::preparation_boundary_on(store, &pending.campaign_id)?;
    let Some(preparation) = boundary.and_then(|boundary| boundary.preparation) else { return Ok(false) };
    let names =
        |key: &str, value: &str| same_value(&Json::from(value), preparation.get(key).unwrap_or(&Json::Null));
    Ok(names("package_id", &pending.package_id) && names("intent", &pending.tool_name))
}

/// The answer to a question from the Game Master's action is the player's event, and Sylvia replies
/// to it by herself: the reply that asked ended at the question, so whatever else the player had
/// asked for in the same message still waits. An answer given outside a session has nobody to
/// reply to.
fn answer_origin(
    pending: &PendingMechanicsAction,
    command: &ResolveMechanicsChoiceCommand,
) -> Result<Option<JsonMap>, ExecuteFailure> {
    if command.session_id.is_none() {
        return Ok(None);
    }
    let mut source = JsonMap::new();
    source.insert("kind".into(), "mechanics_choice".into());
    source.insert("action_id".into(), pending.action_id.as_str().into());
    source.insert("choice_id".into(), command.choice_id.as_str().into());
    source.insert("choice_sequence".into(), command.choice_sequence.into());
    source.insert("option_id".into(), command.option_id.as_str().into());
    source.insert("resolution_id".into(), command.resolution_id.as_str().into());
    let mut origin = sylvia_domain::player_actions::player_control_origin(
        &Json::Object(source),
        pending.basis_revision,
        &Json::Null,
        command.session_id.as_deref(),
    )?;
    let mut policy = JsonMap::new();
    policy.insert("confirmation".into(), "required".into());
    policy.insert("response".into(), "automatic".into());
    origin.insert("policy".into(), Json::Object(policy));
    // The reply reads what was asked and what the player said to it, in the card's own words.
    if let Some(answer) = pending.choice.options.iter().find(|option| option.option_id == command.option_id) {
        origin.insert("question".into(), pending.choice.prompt.as_str().into());
        origin.insert("answer".into(), answer.label.as_str().into());
    }
    Ok(Some(origin))
}
